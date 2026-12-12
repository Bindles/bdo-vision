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

/// One retrospective heat sample. Counts are recorded big-drop events, never
/// item units. `recent` counts events inside the last 15 observed minutes.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct HeatSample {
    pub seconds: f64,
    pub baseline: Option<Baseline>,
    pub count: i64,
    pub recent: i64,
}

/// Retrospective pace and cluster rating. It never claims a change in future
/// drop odds and takes only the counts the caller already measured.
pub(crate) fn heat(sample: HeatSample) -> Value {
    let HeatSample {
        seconds,
        baseline,
        count,
        recent,
    } = sample;
    let count = count.max(0);
    let recent = recent.max(0);
    let mut ratio = None;
    let mut basis = "Recorded-drop momentum".to_owned();
    let mut score = 0;
    let mut title = "READY FOR A SPARK";
    let mut note = "Every accepted big drop gets a place in your journal.".to_owned();

    if seconds >= 300.0
        && let Some(baseline) = baseline
        && baseline.runs >= 3
        && baseline.seconds >= 7_200.0
        && baseline.hits >= 5
    {
        let expected = baseline.hits as f64 * seconds / baseline.seconds;
        let pace = count as f64 / expected;
        ratio = Some(pace);
        basis = format!(
            "Your history · {} completed runs · {} big-drop events",
            baseline.runs, baseline.hits
        );
        score = round_half_even(20.0 * pace).min(100.0) as i64;
        title = if pace >= 5.0 {
            "INFERNO"
        } else if pace >= 3.0 {
            "ON FIRE"
        } else if pace >= 2.0 {
            "HOT"
        } else if count != 0 {
            "WARMING UP"
        } else {
            "READY FOR A SPARK"
        };
        note =
            format!("{pace:.1}× your recorded big-drop pace at this spot. Capture gaps excluded.");
    } else if count != 0 {
        score = if recent == 0 {
            20
        } else {
            (30 + 25 * (recent - 1)).min(100)
        };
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

/// One accepted row with its classification and quote, computed once.
struct QualifiedRow<'a> {
    row: &'a JournalRow,
    item: Value,
    quote: Option<&'a Value>,
}

struct JournalData {
    value: Value,
    counts: BTreeMap<String, Count>,
}

fn qualified_rows<'a>(
    rows: &'a [JournalRow],
    quotes: &'a BTreeMap<String, Value>,
) -> Vec<QualifiedRow<'a>> {
    rows.iter()
        .filter_map(|row| {
            let special = by_name().get(&key(&row.item)).map(|index| &CATALOG[*index]);
            let quote = quote_for(&row.item, special, quotes);
            classify(&row.item, &row.kind, quote).map(|item| QualifiedRow { row, item, quote })
        })
        .collect()
}

fn journal_from_qualified(qualified: &[QualifiedRow<'_>]) -> JournalData {
    let mut counts: BTreeMap<String, Count> = BTreeMap::new();
    for qualified in qualified {
        let row = qualified.row;
        let count = counts.entry(key(&row.item)).or_insert_with(|| Count {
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

    let mut entries = Vec::with_capacity(qualified.len());
    for qualified in qualified {
        let row = qualified.row;
        let count = counts
            .get(&key(&row.item))
            .expect("every qualified row has a count");
        let unit_price = qualified
            .quote
            .and_then(|quote| quote.get("unit_price"))
            .cloned()
            .unwrap_or(Value::Null);
        let value = unit_price
            .as_f64()
            .filter(|price| price.is_finite())
            .map(|price| number(price * row.quantity as f64))
            .unwrap_or(Value::Null);
        entries.push(json!({
            "id": row.id,
            "at": row.at,
            "item": row.item,
            "quantity": row.quantity,
            "category": qualified.item["category"],
            "detail": qualified.item["detail"],
            "source": qualified.item["source"],
            "session_id": row.session_id.as_deref().filter(|id| !id.is_empty()),
            "observed_seconds": row.observed_seconds,
            "unit_price": unit_price,
            "value": value,
            "price_source": qualified
                .quote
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
    JournalData {
        value: json!({
            "entries": entries,
            "latest": latest,
            "totals": totals,
            "lifetime_units": lifetime_units,
            "lifetime_events": lifetime_events,
            "basis": BASIS,
        }),
        counts,
    }
}

/// Build the accepted-drop journal. `rows` should be every accepted row the
/// caller wants in the lifetime totals; entries stay in the supplied order.
pub fn journal(rows: &[JournalRow], quotes: &BTreeMap<String, Value>) -> Value {
    journal_from_qualified(&qualified_rows(rows, quotes)).value
}

/// One recorded insight session. `spot` is `grind_details.spot` when that
/// table exists, otherwise the session label. `active_seconds` is the saved
/// observed time; a native reader never invents time while the app is closed.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionRow {
    pub id: String,
    pub active_seconds: f64,
    pub created_at: f64,
    pub ended_at: Option<f64>,
    pub activity: String,
    pub label: String,
    pub spot: String,
}

const NO_GLOBAL_ODDS: &str =
    "Global odds not established here; no numerical rarity ranking is claimed.";
const TROPHY_BASIS: &str = "Drop journal · no measured grind session";
const TROPHY_NOTE: &str = "Start a grind session to measure your own pace and heat.";

fn trophy_heat() -> Value {
    json!({
        "title": "TROPHY SECURED",
        "score": 30,
        "ratio": Value::Null,
        "basis": TROPHY_BASIS,
        "note": TROPHY_NOTE,
        "on_fire": false,
        "message": "A big moment. Yours to keep.",
        "footnote": FOOTNOTE,
    })
}

fn is_grind(session: &SessionRow) -> bool {
    matches!(session.activity.as_str(), "Grinding" | "Treasure hunt")
}

fn is_placeholder(spot: &str) -> bool {
    matches!(
        spot,
        "" | "unnamedgrindspot" | "unspecifiedspot" | "untitledrun"
    )
}

/// Saved observed seconds divided by wall time. A completed session uses its
/// recorded end; an active one uses `now`. A gap lowers the share, so an old
/// persisted counter cannot qualify as a clean sample by itself.
fn coverage(session: &SessionRow, now: f64) -> f64 {
    let end = session.ended_at.unwrap_or(now);
    let elapsed = (end - session.created_at).max(1.0);
    (session.active_seconds / elapsed).clamp(0.0, 1.0)
}

fn completed_sample(session: &SessionRow, now: f64) -> bool {
    is_grind(session)
        && session.ended_at.is_some()
        && session.active_seconds >= 300.0
        && coverage(session, now) >= 0.8
        && !is_placeholder(&spot_key(&session.spot))
}

fn session_of<'a>(row: &'a JournalRow, memberships: &'a HashMap<i64, String>) -> Option<&'a str> {
    memberships
        .get(&row.id)
        .map(String::as_str)
        .or(row.session_id.as_deref())
}

fn rounded_hours(seconds: f64) -> f64 {
    let hundredths = (seconds / 3600.0 * 100.0).round_ties_even();
    hundredths / 100.0
}

/// The read-only Big Drops snapshot used by the native planner. `rows` should be
/// every accepted row, `sessions` newest first, and `memberships` map a loot ID
/// to its latest eligible insight session. `now` is used only to measure the
/// coverage of an active session; it never creates observed time.
///
/// The journal rules are unchanged. Heat needs a current recorded grind and its
/// prior same-spot samples; without them the page says `TROPHY SECURED` and
/// withholds pace. Comparisons use personal observed hours per recorded event,
/// never a global drop probability or a silver-value ranking.
pub fn snapshot(
    rows: &[JournalRow],
    sessions: &[SessionRow],
    memberships: &HashMap<i64, String>,
    quotes: &BTreeMap<String, Value>,
    now: f64,
) -> Value {
    let qualified = qualified_rows(rows, quotes);
    let JournalData {
        value: journal,
        counts: totals,
    } = journal_from_qualified(&qualified);
    let lifetime_units = totals.values().map(|total| total.quantity).sum::<i64>();
    let lifetime_events = totals.values().map(|total| total.events).sum::<i64>();

    // A row's session comes from the moment when present, otherwise from its
    // latest eligible insight membership. This never guesses a run.
    let mut counts_by_session: HashMap<&str, (i64, i64)> = HashMap::new();
    let mut item_hits: HashMap<String, HashMap<String, i64>> = HashMap::new();
    for qualified in &qualified {
        let row = qualified.row;
        let Some(session) = session_of(row, memberships) else {
            continue;
        };
        let count = counts_by_session.entry(session).or_insert((0, 0));
        count.0 += 1;
        count.1 += row.quantity;
        *item_hits
            .entry(key(&row.item))
            .or_default()
            .entry(session.to_owned())
            .or_insert(0) += 1;
    }

    let current = sessions
        .first()
        .filter(|session| is_grind(session) && !is_placeholder(&spot_key(&session.spot)));
    let current_counts = current
        .and_then(|session| counts_by_session.get(session.id.as_str()))
        .copied()
        .unwrap_or((0, 0));
    let current_seconds = current.map(|session| session.active_seconds).unwrap_or(0.0);
    let recent = current.map_or(0, |session| {
        qualified
            .iter()
            .filter(|qualified| session_of(qualified.row, memberships) == Some(session.id.as_str()))
            .filter(|qualified| {
                qualified
                    .row
                    .observed_seconds
                    .is_some_and(|seconds| (0.0..=900.0).contains(&(current_seconds - seconds)))
            })
            .count() as i64
    });

    let (baseline, baseline_json) = if let Some(current) = current {
        let spot = spot_key(&current.spot);
        let peers: Vec<&SessionRow> = sessions
            .iter()
            .filter(|session| session.id != current.id)
            .filter(|session| completed_sample(session, now))
            .filter(|session| spot_key(&session.spot) == spot)
            .filter(|session| {
                session
                    .ended_at
                    .is_some_and(|ended| ended <= current.created_at)
            })
            .collect();
        let seconds = peers
            .iter()
            .map(|session| session.active_seconds)
            .sum::<f64>();
        let hits = peers
            .iter()
            .map(|session| {
                counts_by_session
                    .get(session.id.as_str())
                    .map_or(0, |count| count.0)
            })
            .sum::<i64>();
        let baseline = Baseline {
            runs: peers.len() as i64,
            seconds,
            hits,
        };
        let json = json!({
            "runs": baseline.runs,
            "seconds": baseline.seconds,
            "hits": baseline.hits,
        });
        let qualified = (coverage(current, now) >= 0.8).then_some(baseline);
        (qualified, json)
    } else {
        (None, json!({"runs": 0, "seconds": 0.0, "hits": 0}))
    };

    let rating = if current.is_none() && !qualified.is_empty() {
        trophy_heat()
    } else {
        heat(HeatSample {
            seconds: current_seconds,
            baseline,
            count: current_counts.0,
            recent,
        })
    };

    // Completed, covered runs at a known spot. Future runs cannot become an
    // earlier comparison sample, and zero-drop runs stay in the denominator.
    let comparison_cutoff = current.map(|session| session.created_at);
    let runs: Vec<&SessionRow> = sessions
        .iter()
        .filter(|session| completed_sample(session, now))
        .filter(|session| {
            comparison_cutoff
                .is_none_or(|created| session.ended_at.is_some_and(|ended| ended <= created))
        })
        .collect();

    let mut comparisons = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut push_comparison = |item: Value, spots: &[&str]| {
        let item_name = item["item"].as_str().unwrap_or_default();
        let folded = key(item_name);
        if !seen.insert(folded.clone()) {
            return;
        }
        let own = totals.get(&folded);
        let hits = item_hits.get(&folded);
        let locations: std::collections::HashSet<String> = spots
            .iter()
            .map(|spot| spot_key(spot))
            .chain(runs.iter().filter_map(|session| {
                hits.filter(|hits| hits.get(&session.id).is_some_and(|hits| *hits > 0))
                    .map(|_| spot_key(&session.spot))
            }))
            .filter(|spot| !is_placeholder(spot))
            .collect();
        let samples: Vec<&SessionRow> = runs
            .iter()
            .copied()
            .filter(|session| locations.contains(&spot_key(&session.spot)))
            .collect();
        let observed = samples
            .iter()
            .map(|session| session.active_seconds)
            .sum::<f64>();
        let found = samples
            .iter()
            .map(|session| hits.map_or(0, |hits| hits.get(&session.id).copied().unwrap_or(0)))
            .sum::<i64>();
        let enough = samples.len() >= 3 && observed >= 7_200.0 && found >= 3;
        let pace = enough.then_some(observed / 3600.0 / found as f64);
        comparisons.push(json!({
            "item": item_name,
            "category": item["category"],
            "detail": item["detail"],
            "spots": item["spots"],
            "source": item["source"],
            "global_odds": Value::Null,
            "lifetime_units": own.map_or(0, |own| own.quantity),
            "events": own.map_or(0, |own| own.events),
            "first_at": own.map(|own| own.first_at.clone()),
            "personal_hours_per_event": pace,
            "sample_runs": samples.len(),
            "sample_hours": rounded_hours(observed),
            "sample_events": found,
            "comparison": NO_GLOBAL_ODDS,
        }));
    };

    for entry in CATALOG {
        push_comparison(entry_json(entry), entry.spots);
    }
    for qualified in &qualified {
        if by_name().contains_key(&key(&qualified.row.item)) {
            continue;
        }
        // The row is already classified with its cached quote. No price is
        // invented for a row that has no quote.
        push_comparison(qualified.item.clone(), &[]);
    }

    json!({
        "entries": journal["entries"],
        "latest": journal["latest"],
        "totals": journal["totals"],
        "heat": rating,
        "baseline": baseline_json,
        "session_id": current.map(|session| session.id.as_str()),
        "observed_seconds": current_seconds,
        "current_events": current_counts.0,
        "current_units": current_counts.1,
        "lifetime_units": lifetime_units,
        "lifetime_events": lifetime_events,
        "comparisons": comparisons,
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
        let view = heat(HeatSample {
            seconds: 600.0,
            baseline: Some(baseline),
            count: 4,
            recent: 1,
        });
        assert_eq!(view["title"], json!("INFERNO"));
        assert_eq!(view["ratio"].as_f64(), Some(12.0));
        assert!(view["basis"].as_str().unwrap().contains("Your history"));
        assert!(view["message"].as_str().unwrap().contains("You're on fire"));

        let burst = heat(HeatSample {
            seconds: 100.0,
            count: 3,
            recent: 3,
            ..HeatSample::default()
        });
        assert_eq!(burst["title"], json!("ON FIRE"));
        assert!(burst["ratio"].is_null());
        assert_eq!(burst["basis"], json!("Recorded-drop momentum"));

        let cooled = heat(HeatSample {
            seconds: 2_000.0,
            count: 3,
            ..HeatSample::default()
        });
        assert_eq!(cooled["title"], json!("SPARK"));
        assert_eq!(cooled["score"], json!(20));
        assert_eq!(cooled["on_fire"], json!(false));
    }

    #[test]
    fn heat_titles_cover_every_documented_threshold() {
        let baseline = Baseline {
            runs: 3,
            seconds: 7_200.0,
            hits: 5,
        };
        for (seconds, count, ratio, title, score) in [
            (576.0, 2, 5.0, "INFERNO", 100),
            (480.0, 1, 3.0, "ON FIRE", 60),
            (720.0, 1, 2.0, "HOT", 40),
            (960.0, 1, 1.5, "WARMING UP", 30),
            (600.0, 0, 0.0, "READY FOR A SPARK", 0),
        ] {
            let view = heat(HeatSample {
                seconds,
                baseline: Some(baseline),
                count,
                recent: 0,
            });
            assert_eq!(view["ratio"].as_f64(), Some(ratio), "ratio at {seconds}s");
            assert_eq!(view["title"], json!(title), "title at {seconds}s");
            assert_eq!(view["score"], json!(score), "score at {seconds}s");
        }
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
            let view = heat(HeatSample {
                seconds: 600.0,
                baseline: Some(baseline),
                count: 1,
                recent: 1,
            });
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
    fn snapshot_rates_heat_and_personal_pace_from_measured_runs() {
        let now = 19_600.0;
        let sessions = [
            SessionRow {
                id: "current".to_owned(),
                active_seconds: 600.0,
                created_at: 19_000.0,
                ended_at: None,
                activity: "Grinding".to_owned(),
                label: "Yzrahid".to_owned(),
                spot: "Yzrahid Highlands".to_owned(),
            },
            SessionRow {
                id: "prior-1".to_owned(),
                active_seconds: 3_600.0,
                created_at: 1_000.0,
                ended_at: Some(4_600.0),
                activity: "Grinding".to_owned(),
                label: "Yzrahid".to_owned(),
                spot: "Yzrahid Highlands".to_owned(),
            },
            SessionRow {
                id: "prior-2".to_owned(),
                active_seconds: 3_600.0,
                created_at: 5_000.0,
                ended_at: Some(8_600.0),
                activity: "Grinding".to_owned(),
                label: "Yzrahid".to_owned(),
                spot: "Yzrahid Highlands".to_owned(),
            },
            SessionRow {
                id: "prior-3".to_owned(),
                active_seconds: 3_600.0,
                created_at: 9_000.0,
                ended_at: Some(12_600.0),
                activity: "Grinding".to_owned(),
                label: "Yzrahid".to_owned(),
                spot: "Yzrahid Highlands".to_owned(),
            },
        ];
        let mut rows = Vec::new();
        let mut memberships = HashMap::new();
        let mut next_id = 1_i64;
        for session in &sessions {
            let hits = match session.id.as_str() {
                "prior-1" | "prior-2" => 2,
                "prior-3" => 1,
                _ => 2,
            };
            for _ in 0..hits {
                let id = next_id;
                next_id += 1;
                rows.push(JournalRow {
                    id,
                    at: format!("2026-12-09T10:{:02}:00Z", id),
                    item: "Kabua's Artifact".to_owned(),
                    quantity: 1,
                    kind: "Drop".to_owned(),
                    session_id: None,
                    observed_seconds: (session.id == "current").then_some(500.0),
                });
                memberships.insert(id, session.id.clone());
            }
        }
        let view = snapshot(&rows, &sessions, &memberships, &quotes(), now);
        assert_eq!(view["heat"]["title"], json!("INFERNO"));
        assert_eq!(view["heat"]["score"], json!(100));
        assert_eq!(view["baseline"]["runs"], json!(3));
        assert_eq!(view["baseline"]["hits"], json!(5));
        assert_eq!(view["session_id"], json!("current"));
        assert_eq!(view["current_events"], json!(2));
        let kabua = view["comparisons"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["item"] == json!("Kabua's Artifact"))
            .unwrap();
        assert!(kabua["global_odds"].is_null());
        assert!((kabua["personal_hours_per_event"].as_f64().unwrap() - 0.6).abs() < 1e-9);
        assert_eq!(kabua["sample_runs"], json!(3));
        assert_eq!(kabua["sample_hours"], json!(3.0));
        assert_eq!(kabua["sample_events"], json!(5));
    }

    #[test]
    fn snapshot_keeps_unmeasured_trophies_and_unknown_pace_honest() {
        let rows = [JournalRow {
            id: 1,
            at: "2026-12-09T10:00:00Z".to_owned(),
            item: "Archaeologist's Map Piece".to_owned(),
            quantity: 1,
            kind: "Drop".to_owned(),
            session_id: None,
            observed_seconds: None,
        }];
        let view = snapshot(&rows, &[], &HashMap::new(), &BTreeMap::new(), 20.0);
        assert_eq!(view["heat"]["title"], json!("TROPHY SECURED"));
        assert_eq!(view["heat"]["score"], json!(30));
        assert_eq!(view["lifetime_units"], json!(1));
        assert!(view["session_id"].is_null());
        let map_piece = view["comparisons"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["item"] == json!("Archaeologist's Map Piece"))
            .unwrap();
        assert!(map_piece["personal_hours_per_event"].is_null());
        assert_eq!(map_piece["sample_runs"], json!(0));
    }

    #[test]
    fn a_sparse_or_short_run_never_becomes_a_pace_sample() {
        let sessions = [SessionRow {
            id: "short".to_owned(),
            active_seconds: 120.0,
            created_at: 1_000.0,
            ended_at: Some(1_120.0),
            activity: "Grinding".to_owned(),
            label: "Yzrahid".to_owned(),
            spot: "Yzrahid Highlands".to_owned(),
        }];
        let rows = [JournalRow {
            id: 1,
            at: "2026-12-09T10:00:00Z".to_owned(),
            item: "Kabua's Artifact".to_owned(),
            quantity: 1,
            kind: "Drop".to_owned(),
            session_id: Some("short".to_owned()),
            observed_seconds: Some(60.0),
        }];
        let mut memberships = HashMap::new();
        memberships.insert(1, "short".to_owned());
        let view = snapshot(&rows, &sessions, &memberships, &quotes(), 2_000.0);
        let kabua = view["comparisons"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["item"] == json!("Kabua's Artifact"))
            .unwrap();
        assert!(kabua["personal_hours_per_event"].is_null());
        assert_eq!(view["heat"]["title"], json!("SPARK"));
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
        let view = heat(HeatSample {
            seconds: 12_800.0,
            baseline: Some(baseline),
            count: 1,
            recent: 0,
        });
        assert_eq!(view["score"], json!(2));
        assert_eq!(view["ratio"], json!(0.125));
    }
}
