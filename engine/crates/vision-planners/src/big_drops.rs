//! Big Drops journal rules, ported from `desktop/big_drops.py`.
//!
//! These are pure rules: no SQL, no capture, no network and no writes. A quote
//! that is missing, empty or not a finite number leaves the row unpriced.
//! Historical timing is only what the caller supplies; this module never
//! invents an observed time.

use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;
use unicode_casefold::UnicodeCaseFold;

pub const KABUA_SOURCE: &str =
    "https://www.naeu.playblackdesert.com/en-US/News/Detail?countryType=en-us&groupContentNo=6254";
pub const TREASURE_SOURCE: &str =
    "https://blackdesert.pearlabyss.com/Asia/en-US/Game/Wiki?_masterWikiNo=109";
pub const MARKET_SOURCE: &str = "https://na-trade.naeu.playblackdesert.com/";

const UNKNOWN_DETAIL: &str =
    "A high-value individual item, identified through your existing market quote.";
const FULL_MATERIAL: &str = "Full infinite-potion material; distinct from smaller pity materials.";
const ANCIENT_MATERIAL: &str =
    "Ancient full infinite-potion material; distinct from smaller pity materials.";
const FOOTNOTE: &str = "A celebration of recorded luck. Your next-drop chance is unchanged.";
const BASIS: &str = "Accepted recorded loot only. Personal pace is not a global drop probability. Historical timing is unknown unless captured by Big Drops.";

/// One immutable rare-drop catalog row.
#[derive(Debug, Clone, Copy)]
pub struct BigDropEntry {
    pub item: &'static str,
    pub category: &'static str,
    pub detail: &'static str,
    pub spots: &'static [&'static str],
    pub source: &'static str,
}

/// The shipped catalog, in source order.
pub static CATALOG: &[BigDropEntry] = &[
    BigDropEntry {
        item: "Kabua's Artifact",
        category: "Jackpot",
        detail: "Full artifact, not Kabua's Fragment. A tradable equipment drop; 100 fragments are an alternative crafting ingredient.",
        spots: &["darkseeker", "yzrahid"],
        source: KABUA_SOURCE,
    },
    BigDropEntry {
        item: "Archaeologist's Map Piece",
        category: "Treasure",
        detail: "A component for the Archaeologist's Map. Text alone does not identify which map-piece variant dropped.",
        spots: &["roadsulfurmine", "pilakujail"],
        source: TREASURE_SOURCE,
    },
    BigDropEntry {
        item: "Lafi Bedmountain's Upgraded Compass Parts",
        category: "Treasure",
        detail: "Compass component family. Identical text can represent different pieces; this tracker does not label it as the Elten piece.",
        spots: &["hystriaruins", "aakmantemple"],
        source: TREASURE_SOURCE,
    },
    BigDropEntry {
        item: "Upgraded Compass Parts",
        category: "Treasure",
        detail: "Compass component family; exact piece variant is unknown from text alone.",
        spots: &["hystriaruins", "aakmantemple"],
        source: TREASURE_SOURCE,
    },
    BigDropEntry {
        item: "Lafi Bedmountain's Upgraded Telescope Parts",
        category: "Treasure",
        detail: "Telescope component family. A collection milestone; the exact variant is not inferred from text.",
        spots: &["darkseeker", "tungradruins", "cityofthedead"],
        source: TREASURE_SOURCE,
    },
    BigDropEntry {
        item: "Rich Merchant's Ring Piece",
        category: "Treasure",
        detail: "A component for a long-term treasure. The piece variant cannot be determined from this item name alone.",
        spots: &[],
        source: TREASURE_SOURCE,
    },
    BigDropEntry {
        item: "Sherekhan's Panacea",
        category: "Treasure",
        detail: FULL_MATERIAL,
        spots: &[],
        source: TREASURE_SOURCE,
    },
    BigDropEntry {
        item: "Ancient Sherekhan's Panacea",
        category: "Treasure",
        detail: ANCIENT_MATERIAL,
        spots: &[],
        source: TREASURE_SOURCE,
    },
    BigDropEntry {
        item: "Ron's Tintinnabulum",
        category: "Treasure",
        detail: FULL_MATERIAL,
        spots: &[],
        source: TREASURE_SOURCE,
    },
    BigDropEntry {
        item: "Ancient Ron's Tintinnabulum",
        category: "Treasure",
        detail: ANCIENT_MATERIAL,
        spots: &[],
        source: TREASURE_SOURCE,
    },
    BigDropEntry {
        item: "Ash Halfmoon Kagtunak",
        category: "Treasure",
        detail: FULL_MATERIAL,
        spots: &[],
        source: TREASURE_SOURCE,
    },
    BigDropEntry {
        item: "Ancient Ash Halfmoon Kagtunak",
        category: "Treasure",
        detail: ANCIENT_MATERIAL,
        spots: &[],
        source: TREASURE_SOURCE,
    },
    BigDropEntry {
        item: "Valtarra's Clairvoyance",
        category: "Treasure",
        detail: FULL_MATERIAL,
        spots: &[],
        source: TREASURE_SOURCE,
    },
    BigDropEntry {
        item: "Ancient Valtarra's Clairvoyance",
        category: "Treasure",
        detail: ANCIENT_MATERIAL,
        spots: &[],
        source: TREASURE_SOURCE,
    },
    BigDropEntry {
        item: "Markthanan's Gland",
        category: "Treasure",
        detail: FULL_MATERIAL,
        spots: &[],
        source: TREASURE_SOURCE,
    },
    BigDropEntry {
        item: "Ancient Markthanan's Gland",
        category: "Treasure",
        detail: ANCIENT_MATERIAL,
        spots: &[],
        source: TREASURE_SOURCE,
    },
    BigDropEntry {
        item: "Narc's Crimson Tear",
        category: "Treasure",
        detail: FULL_MATERIAL,
        spots: &[],
        source: TREASURE_SOURCE,
    },
    BigDropEntry {
        item: "Ancient Narc's Crimson Tear",
        category: "Treasure",
        detail: ANCIENT_MATERIAL,
        spots: &[],
        source: TREASURE_SOURCE,
    },
];

pub fn catalog() -> &'static [BigDropEntry] {
    CATALOG
}

/// Exact case-folded lookup. The first catalog row wins, like the Python dict.
fn by_name() -> &'static HashMap<String, usize> {
    static INDEX: OnceLock<HashMap<String, usize>> = OnceLock::new();
    INDEX.get_or_init(|| {
        let mut index = HashMap::new();
        for (row, entry) in CATALOG.iter().enumerate() {
            index.entry(key(entry.item)).or_insert(row);
        }
        index
    })
}

/// Every catalog name plus its curly-apostrophe display variant, in source
/// order and without duplicates.
pub fn item_names() -> &'static [String] {
    static NAMES: OnceLock<Vec<String>> = OnceLock::new();
    NAMES.get_or_init(|| {
        let mut names = Vec::new();
        for entry in CATALOG {
            for name in [entry.item.to_owned(), entry.item.replace('\'', "\u{2019}")] {
                if !names.contains(&name) {
                    names.push(name);
                }
            }
        }
        names
    })
}

/// Python `key`: curly apostrophe to straight, casefold, collapse whitespace.
pub fn key(name: &str) -> String {
    let replaced = name.replace('\u{2019}', "'");
    let folded: String = replaced.case_fold().collect();
    folded.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Python `spot_key`: fold, keep ASCII lowercase letters and digits, then apply
/// the shipped aliases.
pub fn spot_key(name: &str) -> String {
    let folded: String = name.case_fold().collect();
    let value: String = folded
        .chars()
        .filter(|character| character.is_ascii_lowercase() || character.is_ascii_digit())
        .collect();
    match value.as_str() {
        "darkseekersretreat" | "darkseekerretreat" | "dsr" | "darkseekers" => "darkseeker",
        "yzrahidhighlands" | "yzrahid" => "yzrahid",
        other => other,
    }
    .to_owned()
}

fn entry_json(entry: &BigDropEntry) -> Value {
    json!({
        "item": entry.item,
        "category": entry.category,
        "detail": entry.detail,
        "spots": entry.spots,
        "source": entry.source,
        "global_odds": null,
    })
}

fn quote_object(quote: Option<&Value>) -> Option<&Map<String, Value>> {
    quote
        .and_then(Value::as_object)
        .filter(|map| !map.is_empty())
}

/// `classify(name, kind, quote)`. Crafted rows never qualify, and a price at or
/// below one billion silver is not a big drop. A catalog treasure keeps its
/// meaning even when no quote exists.
pub fn classify(name: &str, kind: &str, quote: Option<&Value>) -> Option<Value> {
    if kind == "Crafted" || kind == "Rare craft" {
        return None;
    }
    let special = by_name().get(&key(name)).map(|row| &CATALOG[*row]);
    let price = quote_object(quote)
        .and_then(|quote| quote.get("unit_price"))
        .and_then(Value::as_f64)
        .filter(|price| price.is_finite());
    let valid = price.is_some_and(|price| price > 1_000_000_000.0);
    if special.is_none() && !valid {
        return None;
    }
    let mut result = match special {
        Some(entry) => entry_json(entry),
        None => json!({
            "item": name,
            "category": "Big Drop",
            "detail": UNKNOWN_DETAIL,
            "spots": [],
            "source": MARKET_SOURCE,
            "global_odds": null,
        }),
    };
    let category = if valid && price.is_some_and(|price| price > 10_000_000_000.0) {
        "Huge Drop"
    } else if valid {
        "Big Drop"
    } else if special.is_some_and(|entry| entry.category == "Treasure") {
        "Treasure"
    } else {
        "Spotlight"
    };
    result["category"] = json!(category);
    result["treasure"] = json!(special.is_some_and(|entry| entry.category == "Treasure"));
    Some(result)
}

/// A completed-run baseline. The caller supplies only measured runs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Baseline {
    pub runs: i64,
    pub seconds: f64,
    pub hits: i64,
}

/// Round half to even, like Python's `round` with no digits.
fn round_half_even(value: f64) -> f64 {
    value.round_ties_even()
}

/// Retrospective pace and cluster rating. It never claims a change in future
/// drop odds. `events` are objects with an optional numeric `observed_seconds`.
pub fn heat(
    events: &[Value],
    seconds: f64,
    baseline: Option<Baseline>,
    available: bool,
    ended: bool,
    count: Option<i64>,
    recent: Option<i64>,
) -> Value {
    let observed: Vec<f64> = events
        .iter()
        .filter_map(|event| event.get("observed_seconds").and_then(Value::as_f64))
        .collect();
    let count = count.unwrap_or(observed.len() as i64);
    let mut ratio = None;
    let mut basis = "Recorded-drop momentum".to_owned();
    let mut score: i64 = 0;
    let mut title = "READY FOR A SPARK";
    let mut note = "Every accepted big drop gets a place in your journal.".to_owned();

    let usable = baseline.is_some_and(|baseline| {
        baseline.runs >= 3 && baseline.seconds >= 7200.0 && baseline.hits >= 5
    }) && seconds >= 300.0;
    if usable && let Some(baseline) = baseline {
        let expected = baseline.hits as f64 * seconds / baseline.seconds;
        ratio = (expected != 0.0).then_some(count as f64 / expected);
        basis = format!(
            "Your history · {} completed runs · {} big-drop events",
            baseline.runs, baseline.hits
        );
        score = ratio
            .map(|ratio| round_half_even(20.0 * ratio).min(100.0) as i64)
            .unwrap_or(0);
        title = match ratio {
            Some(ratio) if ratio >= 5.0 => "INFERNO",
            Some(ratio) if ratio >= 3.0 => "ON FIRE",
            Some(ratio) if ratio >= 2.0 => "HOT",
            _ if count != 0 => "WARMING UP",
            _ => "READY FOR A SPARK",
        };
        note = ratio.map_or_else(
            || "Every accepted big drop gets a place in your journal.".to_owned(),
            |ratio| {
                format!(
                    "{ratio:.1}× your recorded big-drop pace at this spot. Capture gaps excluded."
                )
            },
        );
    } else if count != 0 {
        let recent = recent.unwrap_or_else(|| {
            observed
                .iter()
                .filter(|&&event| (0.0..=900.0).contains(&(seconds - event)))
                .count() as i64
        });
        score = (30 + 25 * (recent - 1).max(0)).min(100);
        title = if recent >= 3 {
            "ON FIRE"
        } else if recent >= 2 {
            "HOT"
        } else {
            "SPARK"
        };
        note = if recent >= 3 {
            "Three big-drop events inside 15 observed minutes."
        } else if recent >= 2 {
            "Two big-drop events inside 15 observed minutes."
        } else {
            "A big moment. Keep building your personal rarity history."
        }
        .to_owned();
        if recent == 0 {
            title = "SPARK";
            score = 20;
        }
    }
    if !available && !ended {
        note.push_str(" Capture paused; this is the last measured heat.");
    }
    let on_fire = title == "ON FIRE" || title == "INFERNO";
    json!({
        "title": title,
        "score": score,
        "ratio": ratio,
        "basis": basis,
        "note": note,
        "on_fire": on_fire,
        "message": if on_fire {
            "You're on fire. Strike while the iron is hot!"
        } else if count != 0 {
            "A run worth remembering."
        } else {
            "Your next chapter starts with a drop."
        },
        "footnote": FOOTNOTE,
    })
}

/// One accepted loot row. `at` is the recorded timestamp string; the caller
/// supplies `observed_seconds` only when Big Drops actually captured a moment.
#[derive(Debug, Clone)]
pub struct JournalRow {
    pub id: i64,
    pub at: String,
    pub item: String,
    pub quantity: i64,
    pub kind: String,
    pub session_id: Option<String>,
    pub observed_seconds: Option<f64>,
}

fn number(value: f64) -> Value {
    if value.is_finite() && value.fract() == 0.0 && value.abs() <= i64::MAX as f64 {
        json!(value as i64)
    } else {
        json!(value)
    }
}

fn quote_for<'a>(
    name: &str,
    special: Option<&BigDropEntry>,
    quotes: &'a BTreeMap<String, Value>,
) -> Option<&'a Value> {
    if let Some(quote) = quotes.get(name)
        && quote.as_object().is_some_and(|map| !map.is_empty())
    {
        return Some(quote);
    }
    let entry = special?;
    quotes
        .get(entry.item)
        .filter(|quote| quote.as_object().is_some_and(|map| !map.is_empty()))
}

#[derive(Debug, Clone)]
struct Count {
    item: String,
    quantity: i64,
    events: i64,
    first_at: String,
    last_at: String,
}

/// Build the accepted-drop journal. `rows` should be every accepted row the
/// caller wants in the lifetime totals; entries stay in the supplied order.
pub fn journal(rows: &[JournalRow], quotes: &BTreeMap<String, Value>) -> Value {
    let mut counts: BTreeMap<String, Count> = BTreeMap::new();
    for row in rows {
        let folded = key(&row.item);
        let special = by_name().get(&folded).map(|row| &CATALOG[*row]);
        if classify(&row.item, &row.kind, quote_for(&row.item, special, quotes)).is_none() {
            continue;
        }
        let count = counts.entry(folded).or_insert_with(|| Count {
            item: row.item.clone(),
            quantity: 0,
            events: 0,
            first_at: row.at.clone(),
            last_at: row.at.clone(),
        });
        count.quantity += row.quantity;
        count.events += 1;
        if row.at < count.first_at {
            count.first_at = row.at.clone();
        }
        if row.at > count.last_at {
            count.last_at = row.at.clone();
        }
    }

    let mut entries = Vec::new();
    for row in rows {
        let folded = key(&row.item);
        let special = by_name().get(&folded).map(|row| &CATALOG[*row]);
        let quote = quote_for(&row.item, special, quotes);
        let Some(item) = classify(&row.item, &row.kind, quote) else {
            continue;
        };
        let unit_price = quote
            .and_then(|quote| quote.get("unit_price"))
            .cloned()
            .unwrap_or(Value::Null);
        let value = unit_price
            .as_f64()
            .filter(|price| price.is_finite())
            .map(|price| number(price * row.quantity as f64))
            .unwrap_or(Value::Null);
        let count = counts.get(&folded).cloned().unwrap_or(Count {
            item: row.item.clone(),
            quantity: 0,
            events: 0,
            first_at: row.at.clone(),
            last_at: row.at.clone(),
        });
        entries.push(json!({
            "id": row.id,
            "at": row.at,
            "item": row.item,
            "quantity": row.quantity,
            "category": item["category"],
            "detail": item["detail"],
            "source": item["source"],
            "session_id": row.session_id.as_deref().filter(|id| !id.is_empty()),
            "observed_seconds": row.observed_seconds,
            "unit_price": unit_price,
            "value": value,
            "price_source": quote
                .and_then(|quote| quote.get("source"))
                .cloned()
                .unwrap_or_else(|| json!("Unpriced")),
            "lifetime_units": count.quantity,
            "first_at": count.first_at,
        }));
    }

    let totals: Vec<Value> = counts
        .values()
        .map(|count| {
            json!({
                "item": count.item,
                "quantity": count.quantity,
                "events": count.events,
                "first_at": count.first_at,
                "last_at": count.last_at,
            })
        })
        .collect();
    let lifetime_units = counts.values().map(|count| count.quantity).sum::<i64>();
    let lifetime_events = counts.values().map(|count| count.events).sum::<i64>();
    let latest = entries
        .iter()
        .max_by_key(|entry| entry.get("id").and_then(Value::as_i64).unwrap_or(i64::MIN))
        .cloned()
        .unwrap_or(Value::Null);
    json!({
        "entries": entries,
        "latest": latest,
        "totals": totals,
        "lifetime_units": lifetime_units,
        "lifetime_events": lifetime_events,
        "basis": BASIS,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quote(price: f64) -> Value {
        json!({"unit_price": price, "source": "Central Market (NA)"})
    }

    fn quotes() -> BTreeMap<String, Value> {
        BTreeMap::from([
            ("Kabua's Artifact".to_owned(), quote(9_350_000_000.0)),
            ("Expensive".to_owned(), quote(12_000_000_000.0)),
        ])
    }

    #[test]
    fn catalog_keeps_exact_names_and_curly_variants() {
        assert_eq!(catalog().len(), 18);
        assert!(
            item_names()
                .iter()
                .any(|name| name == "Ron\u{2019}s Tintinnabulum")
        );
        assert!(
            item_names()
                .iter()
                .any(|name| name == "Ron's Tintinnabulum")
        );
        assert_eq!(key("Ron\u{2019}s  Tintinnabulum"), "ron's tintinnabulum");
        assert_eq!(spot_key("Yzrahid Highlands"), "yzrahid");
        assert_eq!(spot_key("DSR"), "darkseeker");
        assert_eq!(spot_key("Dark Seekers Retreat"), "darkseeker");
        assert_eq!(spot_key("Unnamed Grind Spot"), "unnamedgrindspot");
    }

    #[test]
    fn market_thresholds_are_strict_and_treasures_override() {
        let ordinary = json!({"unit_price": 1_000_000_000.0});
        assert!(classify("Ordinary", "Drop", Some(&ordinary)).is_none());
        let valuable = json!({"unit_price": 1_000_000_001.0});
        assert_eq!(
            classify("Valuable", "Drop", Some(&valuable)).unwrap()["category"],
            json!("Big Drop")
        );
        let huge_edge = json!({"unit_price": 10_000_000_000.0});
        assert_eq!(
            classify("Valuable", "Drop", Some(&huge_edge)).unwrap()["category"],
            json!("Big Drop")
        );
        let huge = json!({"unit_price": 10_000_000_001.0});
        assert_eq!(
            classify("Valuable", "Drop", Some(&huge)).unwrap()["category"],
            json!("Huge Drop")
        );
        assert_eq!(
            classify("Archaeologist's Map Piece", "Drop", None).unwrap()["category"],
            json!("Treasure")
        );
        assert!(classify("Kabua's Fragment", "Drop", None).is_none());
        assert!(classify("Blood Wolf Oath", "Drop", None).is_none());
        assert!(classify("Valuable", "Crafted", Some(&huge)).is_none());
        assert!(classify("Valuable", "Rare craft", Some(&huge)).is_none());
        let boolean = json!({"unit_price": true});
        assert!(classify("Odd", "Drop", Some(&boolean)).is_none());
        let negative = json!({"unit_price": -1.0});
        assert!(classify("Odd", "Drop", Some(&negative)).is_none());
    }

    #[test]
    fn personal_average_and_burst_heat_have_separate_honest_bases() {
        let baseline = Baseline {
            runs: 3,
            seconds: 10_800.0,
            hits: 6,
        };
        let view = heat(&[], 600.0, Some(baseline), true, false, Some(4), Some(1));
        assert_eq!(view["title"], json!("INFERNO"));
        assert_eq!(view["ratio"].as_f64(), Some(12.0));
        assert!(view["basis"].as_str().unwrap().contains("Your history"));
        assert!(view["message"].as_str().unwrap().contains("You're on fire"));

        let burst_events = [
            json!({"observed_seconds": 10}),
            json!({"observed_seconds": 30}),
            json!({"observed_seconds": 50}),
        ];
        let burst = heat(&burst_events, 100.0, None, true, false, None, None);
        assert_eq!(burst["title"], json!("ON FIRE"));
        assert!(burst["ratio"].is_null());
        assert_eq!(burst["basis"], json!("Recorded-drop momentum"));

        let cooled = heat(&burst_events, 2_000.0, None, true, false, None, None);
        assert_eq!(cooled["on_fire"], json!(false));

        let paused = heat(&[], 600.0, Some(baseline), false, false, Some(4), None);
        assert!(paused["note"].as_str().unwrap().contains("last measured"));
        let ended = heat(&[], 600.0, Some(baseline), false, true, Some(4), None);
        assert!(!ended["note"].as_str().unwrap().contains("last measured"));
    }

    #[test]
    fn insufficient_history_never_becomes_a_global_probability() {
        for baseline in [
            Baseline {
                runs: 2,
                seconds: 10_000.0,
                hits: 20,
            },
            Baseline {
                runs: 3,
                seconds: 1_000.0,
                hits: 20,
            },
            Baseline {
                runs: 3,
                seconds: 10_000.0,
                hits: 2,
            },
        ] {
            let view = heat(&[], 600.0, Some(baseline), true, false, Some(1), Some(1));
            assert!(view["ratio"].is_null());
            assert_eq!(view["on_fire"], json!(false));
        }
    }

    #[test]
    fn unknown_items_without_a_quote_stay_unknown() {
        assert!(classify("Unknown Drop", "Drop", None).is_none());
        let empty = json!({});
        assert!(classify("Unknown Drop", "Drop", Some(&empty)).is_none());
        assert!(classify("Kabua's Artifact", "Drop", None).is_some());

        let rows = [
            JournalRow {
                id: 1,
                at: "2026-12-09T10:00:00Z".to_owned(),
                item: "Unknown Drop".to_owned(),
                quantity: 1,
                kind: "Drop".to_owned(),
                session_id: None,
                observed_seconds: Some(60.0),
            },
            JournalRow {
                id: 2,
                at: "2026-12-09T10:01:00Z".to_owned(),
                item: "Cheap Stone".to_owned(),
                quantity: 100_000,
                kind: "Drop".to_owned(),
                session_id: None,
                observed_seconds: None,
            },
        ];
        let view = journal(&rows, &quotes());
        assert_eq!(view["entries"], json!([]));
        assert_eq!(view["lifetime_events"], json!(0));
    }

    #[test]
    fn journal_keeps_observed_time_and_exact_lifetime_totals() {
        let rows = [
            JournalRow {
                id: 3,
                at: "2026-12-09T10:02:00Z".to_owned(),
                item: "Kabua\u{2019}s Artifact".to_owned(),
                quantity: 1,
                kind: "Drop".to_owned(),
                session_id: Some("run-1".to_owned()),
                observed_seconds: Some(100.0),
            },
            JournalRow {
                id: 2,
                at: "2026-12-09T10:01:00Z".to_owned(),
                item: "Expensive".to_owned(),
                quantity: 2,
                kind: "Drop".to_owned(),
                session_id: None,
                observed_seconds: None,
            },
            JournalRow {
                id: 1,
                at: "2026-12-09T10:00:00Z".to_owned(),
                item: "Archaeologist's Map Piece".to_owned(),
                quantity: 1,
                kind: "Drop".to_owned(),
                session_id: None,
                observed_seconds: None,
            },
        ];
        let view = journal(&rows, &quotes());
        let entries = view["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0]["observed_seconds"].as_f64(), Some(100.0));
        assert_eq!(entries[0]["session_id"], json!("run-1"));
        assert_eq!(entries[0]["value"], json!(9_350_000_000_i64));
        assert_eq!(entries[0]["lifetime_units"], json!(1));
        assert_eq!(entries[0]["first_at"], json!("2026-12-09T10:02:00Z"));
        assert_eq!(entries[1]["value"], json!(24_000_000_000_i64));
        assert!(entries[1]["observed_seconds"].is_null());
        assert_eq!(entries[2]["category"], json!("Treasure"));
        assert!(entries[2]["unit_price"].is_null());
        assert!(entries[2]["value"].is_null());
        assert_eq!(entries[2]["price_source"], json!("Unpriced"));
        assert_eq!(view["latest"]["id"], json!(3));
        assert_eq!(view["lifetime_units"], json!(4));
        assert_eq!(view["lifetime_events"], json!(3));
        let totals = view["totals"].as_array().unwrap();
        let map_piece = totals
            .iter()
            .find(|row| row["item"] == json!("Archaeologist's Map Piece"))
            .unwrap();
        assert_eq!(map_piece["first_at"], json!("2026-12-09T10:00:00Z"));
        assert_eq!(map_piece["last_at"], json!("2026-12-09T10:00:00Z"));
    }

    #[test]
    fn journal_latest_is_the_highest_id_not_the_first_row() {
        let rows = [
            JournalRow {
                id: 1,
                at: "2026-12-09T10:00:00Z".to_owned(),
                item: "Expensive".to_owned(),
                quantity: 1,
                kind: "Drop".to_owned(),
                session_id: None,
                observed_seconds: None,
            },
            JournalRow {
                id: 2,
                at: "2026-12-09T10:01:00Z".to_owned(),
                item: "Expensive".to_owned(),
                quantity: 1,
                kind: "Drop".to_owned(),
                session_id: None,
                observed_seconds: None,
            },
        ];
        let view = journal(&rows, &quotes());
        assert_eq!(view["latest"]["id"], json!(2));
        assert_eq!(view["entries"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn heat_rounds_half_to_even_like_python() {
        let baseline = Baseline {
            runs: 3,
            seconds: 8000.0,
            hits: 5,
        };
        // 20 * (1 / 8) = 2.5; Python round(2.5) is 2, not 3.
        let view = heat(&[], 12_800.0, Some(baseline), true, false, Some(1), Some(0));
        assert_eq!(view["score"], json!(2));
        assert_eq!(view["ratio"], json!(0.125));
    }
}
