//! Fairy Codex observation rules, ported from `desktop/assets/fairy-vision.js`
//! and the compact desk in `desktop/fairy_desktop.py`.
//!
//! These functions are pure: they never open SQLite, write storage or touch the
//! Fairy vault. A row that cannot be matched exactly stays unmatched; a missing
//! quantity or timing value is dropped, never invented.

use crate::{Error, Result};
use serde_json::Value;
use unicode_normalization::UnicodeNormalization;

/// The desk shows at most this many loot rows.
pub const MAX_MATCHES: usize = 80;

/// The compact desk lists at most this many recorded treasure finds.
pub const MAX_RECORDED: usize = 10;

/// JavaScript `String.length` bound used by the adapter for history and run ids.
pub const MAX_ID_LENGTH: usize = 80;

/// One accepted loot row after name matching.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchRow {
    pub item: String,
    pub quantity: i64,
    /// Treasure names whose exact part list contains this item, first seen first.
    pub matches: Vec<String>,
}

/// A receipt the adapter may offer to the Fairy journal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipt {
    pub key: String,
    pub text: String,
}

/// One recognized treasure-family item in recorded loot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreasureFind {
    pub item: String,
    pub quantity: i64,
}

/// `nameKey` from `fairy-vision.js`: NFKC, lowercase, straight quotes, collapsed
/// whitespace. Only the two curly single quotes are rewritten, exactly as the
/// browser adapter does.
pub fn name_key(value: &str) -> String {
    let normalized = value.nfkc().collect::<String>().to_lowercase();
    normalized
        .replace(['\u{2019}', '\u{2018}'], "'")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// `matchRows`: exact part-name matching over the treasure catalog.
///
/// Catalog entries use `{name, parts:[{name}, …]}` in the browser test and
/// `[id, name, …]` tuples in `fairy-catalog.json`. Both shapes are accepted.
/// Only a string item with a safe positive integer quantity is kept. Matches
/// are deduplicated, sorted by match count then quantity, and capped at
/// [`MAX_MATCHES`]. An unknown item keeps an empty match list.
pub fn match_rows(items: &[Value], catalog: &[Value]) -> Vec<MatchRow> {
    let mut names: Vec<(String, Vec<String>)> = Vec::new();
    for treasure in catalog {
        let Some(treasure_name) = treasure.get("name").and_then(Value::as_str) else {
            continue;
        };
        let Some(parts) = treasure.get("parts").and_then(Value::as_array) else {
            continue;
        };
        for part in parts {
            let name = part
                .get("name")
                .and_then(Value::as_str)
                .or_else(|| part.get(1).and_then(Value::as_str))
                .unwrap_or_default();
            let key = name_key(name);
            match names.iter_mut().find(|(seen, _)| *seen == key) {
                Some((_, values)) => values.push(treasure_name.to_owned()),
                None => names.push((key, vec![treasure_name.to_owned()])),
            }
        }
    }

    let mut rows = Vec::new();
    for row in items {
        let Some(item) = row.get("item").and_then(Value::as_str) else {
            continue;
        };
        let Some(quantity) = safe_positive_integer(row.get("quantity")) else {
            continue;
        };
        let key = name_key(item);
        let mut matches: Vec<String> = Vec::new();
        if let Some((_, values)) = names.iter().find(|(seen, _)| *seen == key) {
            for value in values {
                if !matches.contains(value) {
                    matches.push(value.clone());
                }
            }
        }
        rows.push(MatchRow {
            item: item.to_owned(),
            quantity,
            matches,
        });
    }

    // Stable, like JavaScript's Array#sort: equal keys keep catalog/loot order.
    rows.sort_by(|left, right| {
        right
            .matches
            .len()
            .cmp(&left.matches.len())
            .then_with(|| right.quantity.cmp(&left.quantity))
    });
    rows.truncate(MAX_MATCHES);
    rows
}

/// `sessionReceipt`: validate a completed run and build the exact receipt text.
///
/// `history_id` and the session id must be non-empty and at most 80 UTF-16 code
/// units, matching JavaScript `String.length`. A missing, zero or false
/// `ended_at` is rejected, as is a missing or negative `observed_seconds`.
/// `value: null` (or missing) reads `unpriced`; a present value must be finite.
pub fn session_receipt(history_id: &str, session: &Value) -> Result<Receipt> {
    if history_id.is_empty() || history_id.encode_utf16().count() > MAX_ID_LENGTH {
        return Err(Error::invalid("Select a completed run"));
    }
    let Some(session) = session.as_object() else {
        return Err(Error::invalid("Select a completed run"));
    };
    let Some(id) = session.get("id").and_then(Value::as_str) else {
        return Err(Error::invalid("Select a completed run"));
    };
    if id.is_empty() || id.encode_utf16().count() > MAX_ID_LENGTH {
        return Err(Error::invalid("Select a completed run"));
    }
    if !truthy(session.get("ended_at")) {
        return Err(Error::invalid("Select a completed run"));
    }
    let Some(observed) = session.get("observed_seconds").and_then(Value::as_f64) else {
        return Err(Error::invalid("Invalid observed time"));
    };
    if !observed.is_finite() || observed < 0.0 {
        return Err(Error::invalid("Invalid observed time"));
    }
    let excluded = session
        .get("excluded_seconds")
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite())
        .unwrap_or(0.0);
    let value = match session.get("value") {
        None | Some(Value::Null) => None,
        Some(value) => {
            let Some(value) = value.as_f64().filter(|value| value.is_finite()) else {
                return Err(Error::invalid("Invalid session value"));
            };
            Some(value)
        }
    };
    let units = match session.get("units") {
        None | Some(Value::Null) => 0.0,
        Some(value) => {
            let Some(value) = value.as_f64().filter(|value| value.is_finite()) else {
                return Err(Error::invalid("Invalid recorded units"));
            };
            value
        }
    };

    let silver = match value {
        None => "unpriced".to_owned(),
        Some(value) => format!(
            "{} gross silver{}",
            grouped_number(value),
            if truthy(session.get("unpriced")) {
                " (partial)"
            } else {
                ""
            }
        ),
    };
    let spot = ["spot", "label"]
        .iter()
        .filter_map(|key| session.get(*key).and_then(Value::as_str))
        .find(|value| !value.is_empty())
        .map(|value| value.chars().take(100).collect::<String>())
        .unwrap_or_else(|| "Unspecified spot".to_owned());

    Ok(Receipt {
        key: format!("{history_id}:{id}"),
        text: format!(
            "Vision completed run: {spot} | observed {}s | excluded {}s | {silver} | recorded {} units | kills unknown; inventory ownership unchanged.",
            rounded_seconds(observed),
            rounded_seconds(excluded),
            grouped_number(units)
        ),
    })
}

/// Recorded treasure-family finds from grouped loot rows.
///
/// `rows` are `(item, quantity)` pairs, already grouped like the desk's
/// `SELECT item,SUM(quantity) … GROUP BY item`. Catalog entries are the Big
/// Drops catalog (`{item, category}` or `{name, category}`); only
/// `category == "Treasure"` entries count. Rows stay in the supplied order,
/// duplicate exact item strings merge, non-positive quantities are dropped and
/// the result is capped at [`MAX_RECORDED`]. Nothing is written.
pub fn recorded_treasure(rows: &[(String, i64)], catalog: &[Value]) -> Vec<TreasureFind> {
    let treasures = catalog
        .iter()
        .filter(|entry| entry.get("category").and_then(Value::as_str) == Some("Treasure"))
        .filter_map(|entry| {
            entry
                .get("item")
                .and_then(Value::as_str)
                .or_else(|| entry.get("name").and_then(Value::as_str))
        })
        .map(name_key)
        .collect::<Vec<_>>();

    let mut finds: Vec<TreasureFind> = Vec::new();
    for (item, quantity) in rows {
        if *quantity <= 0 {
            continue;
        }
        let key = name_key(item);
        if !treasures.contains(&key) {
            continue;
        }
        match finds.iter_mut().find(|find| find.item == *item) {
            Some(find) => find.quantity = find.quantity.saturating_add(*quantity),
            None => finds.push(TreasureFind {
                item: item.clone(),
                quantity: *quantity,
            }),
        }
    }
    finds.truncate(MAX_RECORDED);
    finds
}

/// JavaScript `Number.isSafeInteger(value) && value > 0`.
fn safe_positive_integer(value: Option<&Value>) -> Option<i64> {
    let number = value?.as_f64()?;
    (number.is_finite()
        && number.fract() == 0.0
        && (1.0..=9_007_199_254_740_991.0).contains(&number))
    .then_some(number as i64)
}

/// JavaScript truthiness for the fields the adapter checks with `!value`.
fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(value)) => *value,
        Some(Value::Number(value)) => value.as_f64().is_some_and(|value| value != 0.0),
        Some(Value::String(value)) => !value.is_empty(),
        // Arrays and objects are truthy in JavaScript, including empty ones.
        Some(Value::Array(_)) | Some(Value::Object(_)) => true,
    }
}

/// `Math.round(value)` as the text the receipt uses; `-0` prints as `0`.
fn rounded_seconds(value: f64) -> String {
    let rounded = value.round();
    format!("{}", if rounded == 0.0 { 0.0 } else { rounded })
}

/// Whole numbers get thousands separators like `toLocaleString()`; a
/// fractional value keeps its exact digits and is never rounded.
fn grouped_number(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() <= i64::MAX as f64 {
        grouped_integer(value as i64)
    } else {
        value.to_string()
    }
}

fn grouped_integer(value: i64) -> String {
    let negative = value < 0;
    let digits = value.unsigned_abs().to_string();
    let mut output = String::with_capacity(digits.len() + digits.len() / 3 + 1);
    if negative {
        output.push('-');
    }
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            output.push(',');
        }
        output.push(digit);
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn catalog() -> Vec<Value> {
        vec![json!({
            "name": "HP Potion",
            "parts": [{"name": "Ash Halfmoon Kagtunak"}]
        })]
    }

    #[test]
    fn exact_matches_quantities_and_unknown_pieces() {
        let items = vec![
            json!({"item": "Ash Halfmoon Kagtunak", "quantity": 1}),
            json!({"item": "Ancient Kagtunak fragment", "quantity": 10}),
            json!({"item": "bad", "quantity": -1}),
        ];
        let rows = match_rows(&items, &catalog());
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].matches, vec!["HP Potion"]);
        assert!(rows[1].matches.is_empty());
    }

    #[test]
    fn name_key_normalizes_case_quotes_and_space() {
        assert_eq!(
            name_key(" Ron\u{2019}s  Tintinnabulum "),
            "ron's tintinnabulum"
        );
        assert_eq!(name_key("\u{ff32}\u{ff4f}\u{ff4e}"), "ron");
        assert_eq!(name_key("Tungrad\u{00a0}\u{00a0}Ruins"), "tungrad ruins");
    }

    #[test]
    fn rows_cap_at_eighty_and_keep_empty_matches() {
        let items = (0..100)
            .map(|index| json!({"item": format!("i{index}"), "quantity": 1}))
            .collect::<Vec<_>>();
        assert_eq!(match_rows(&items, &catalog()).len(), MAX_MATCHES);
        let rows = match_rows(
            &[json!({"item": "<img onerror=alert(1)>", "quantity": 1})],
            &catalog(),
        );
        assert!(rows[0].matches.is_empty());
    }

    #[test]
    fn only_safe_positive_integer_quantities_are_kept() {
        let items = vec![
            json!({"item": "A", "quantity": 5.0}),
            json!({"item": "B", "quantity": 9_007_199_254_740_992_i64}),
            json!({"item": "C", "quantity": 0}),
            json!({"item": "D", "quantity": -3}),
            json!({"item": "E", "quantity": "5"}),
            json!({"item": 7, "quantity": 1}),
        ];
        let rows = match_rows(&items, &catalog());
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].item, "A");
        assert_eq!(rows[0].quantity, 5);
    }

    #[test]
    fn matches_are_deduplicated_and_sorted_by_count_then_quantity() {
        let catalog = vec![
            json!({"name": "First", "parts": [{"name": "Shared"}, {"name": "Shared"}]}),
            json!({"name": "Second", "parts": [{"name": "Shared"}]}),
            json!({"name": "Third", "parts": [{"name": "Other"}]}),
        ];
        let items = vec![
            json!({"item": "Other", "quantity": 100}),
            json!({"item": "Shared", "quantity": 1}),
        ];
        let rows = match_rows(&items, &catalog);
        assert_eq!(rows[0].item, "Shared");
        assert_eq!(rows[0].matches, vec!["First", "Second"]);
        assert_eq!(rows[1].item, "Other");
    }

    #[test]
    fn tuple_parts_from_the_real_catalog_are_accepted() {
        let catalog = vec![json!({
            "name": "Upgraded Telescope",
            "parts": [["tp1", "Telescope Part I", "Tungrad Ruins", "rare", "drop"]]
        })];
        let rows = match_rows(
            &[json!({"item": "telescope part i", "quantity": 2})],
            &catalog,
        );
        assert_eq!(rows[0].matches, vec!["Upgraded Telescope"]);
    }

    fn session() -> Value {
        json!({
            "id": "run1",
            "ended_at": 1000,
            "observed_seconds": 90,
            "excluded_seconds": 30,
            "units": 20,
            "value": null,
            "spot": "Test"
        })
    }

    #[test]
    fn receipt_marks_unknown_value_and_keeps_a_stable_key() {
        let receipt = session_receipt("history1", &session()).unwrap();
        assert!(receipt.text.contains("unpriced"));
        assert!(receipt.text.contains("kills unknown"));
        assert_eq!(receipt.key, "history1:run1");
        assert_eq!(
            receipt.key,
            session_receipt("history1", &session()).unwrap().key
        );
        assert_ne!(
            receipt.key,
            session_receipt("history2", &session()).unwrap().key
        );
    }

    #[test]
    fn receipt_formats_values_and_rejects_incomplete_runs() {
        let session = json!({
            "id": "run1",
            "ended_at": 1000,
            "observed_seconds": 90,
            "excluded_seconds": 30,
            "units": 20,
            "value": 1234,
            "unpriced": true,
            "spot": "Test"
        });
        let receipt = session_receipt("history1", &session).unwrap();
        assert_eq!(
            receipt.text,
            "Vision completed run: Test | observed 90s | excluded 30s | 1,234 gross silver (partial) | recorded 20 units | kills unknown; inventory ownership unchanged."
        );

        let mut invalid = session.clone();
        invalid["ended_at"] = Value::Null;
        assert!(session_receipt("history1", &invalid).is_err());
        let mut invalid = session.clone();
        invalid["observed_seconds"] = json!(-1);
        assert!(session_receipt("history1", &invalid).is_err());
        let mut invalid = session.clone();
        invalid["id"] = json!("");
        assert!(session_receipt("history1", &invalid).is_err());
        assert!(session_receipt("", &session).is_err());
    }

    #[test]
    fn receipt_falls_back_to_label_and_finishes_defaults() {
        let session = json!({
            "id": "run1",
            "ended_at": 1,
            "observed_seconds": 1.5,
            "value": 0,
            "label": "Fallback",
        });
        let receipt = session_receipt("history1", &session).unwrap();
        assert!(receipt.text.contains("Vision completed run: Fallback"));
        assert!(receipt.text.contains("observed 2s"));
        assert!(receipt.text.contains("excluded 0s"));
        assert!(receipt.text.contains("0 gross silver"));
        assert!(receipt.text.contains("recorded 0 units"));
    }

    #[test]
    fn recorded_treasure_filters_preserves_order_and_caps() {
        let catalog = vec![
            json!({"item": "Archaeologist's Map Piece", "category": "Treasure"}),
            json!({"item": "Kabua's Artifact", "category": "Jackpot"}),
        ];
        let rows = vec![
            ("Archaeologist\u{2019}s Map Piece".to_owned(), 2),
            ("archaeologist's map piece".to_owned(), 3),
            ("Archaeologist\u{2019}s Map Piece".to_owned(), 4),
            ("Kabua's Artifact".to_owned(), 1),
            ("Unknown".to_owned(), 9),
        ];
        let finds = recorded_treasure(&rows, &catalog);
        assert_eq!(finds.len(), 2);
        assert_eq!(finds[0].quantity, 6);
        assert_eq!(finds[1].quantity, 3);
        assert_eq!(finds[0].item, "Archaeologist\u{2019}s Map Piece");

        let catalog = (0..12)
            .map(|index| json!({"item": format!("Treasure {index}"), "category": "Treasure"}))
            .collect::<Vec<_>>();
        let rows = (0..12)
            .map(|index| (format!("Treasure {index}"), index + 1))
            .collect::<Vec<_>>();
        let finds = recorded_treasure(&rows, &catalog);
        assert_eq!(finds.len(), MAX_RECORDED);
        assert_eq!(finds[0].item, "Treasure 0");
        assert_eq!(finds[0].quantity, 1);
        assert_eq!(finds[MAX_RECORDED - 1].item, "Treasure 9");
    }
}
