//! Gross valuation of recorded loot, ported from `loot_insights` and
//! `silver_loot`. Unpriced items stay `null`; no quote means no value.

use crate::market::canonical_item;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// A `loot` row in the order the shipped SQL selects it.
#[derive(Debug, Clone, PartialEq)]
pub struct LootRow {
    pub id: i64,
    pub recorded_at: String,
    pub item: String,
    pub quantity: i64,
    pub source: String,
    pub session: String,
    pub kind: String,
}

impl LootRow {
    pub fn from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            recorded_at: row.get(1)?,
            item: row.get(2)?,
            quantity: row.get(3)?,
            source: row.get(4)?,
            session: row.get(5)?,
            kind: row.get(6)?,
        })
    }
}

pub type Quotes = BTreeMap<String, Value>;

/// Keep whole silver amounts as integers, as Python's integer arithmetic does.
fn json_number(value: f64) -> Value {
    if value.is_finite() && value.fract() == 0.0 && value.abs() <= i64::MAX as f64 {
        json!(value as i64)
    } else {
        json!(value)
    }
}

fn quote_number(quote: &Value, field: &str) -> Option<f64> {
    quote
        .get(field)
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite())
}

/// `loot_insights.summarize(rows, prices, seconds)`.
pub fn summarize(rows: &[LootRow], prices: &Quotes, seconds: Option<f64>) -> Value {
    let mut prices = prices.clone();
    for quote in prices.clone().values() {
        if let Some(name) = quote.get("market_name").and_then(Value::as_str) {
            prices
                .entry(name.to_owned())
                .or_insert_with(|| quote.clone());
        }
    }
    let mut grouped: BTreeMap<String, (i64, i64, i64)> = BTreeMap::new();
    for row in rows {
        let canonical = canonical_item(&row.item);
        let item = prices
            .get(&canonical)
            .and_then(|quote| quote.get("market_name"))
            .and_then(Value::as_str)
            .unwrap_or(&canonical)
            .to_owned();
        let entry = grouped.entry(item).or_insert((0, 0, 0));
        entry.0 += row.quantity;
        if row.kind == "Rare drop" || row.kind == "Rare craft" {
            entry.1 += row.quantity;
        }
        if row.kind == "Crafted" || row.kind == "Rare craft" {
            entry.2 += row.quantity;
        }
    }
    let mut items = Vec::new();
    for (item, (quantity, rare, crafted)) in grouped {
        let quote = prices.get(&item);
        let unit_price = quote.and_then(|quote| quote_number(quote, "unit_price"));
        let unit_price_json = quote
            .and_then(|quote| quote.get("unit_price"))
            .cloned()
            .unwrap_or(Value::Null);
        let value = unit_price.map(|price| price * quantity as f64);
        let mut entry = Map::new();
        entry.insert("item".to_owned(), json!(item));
        entry.insert("quantity".to_owned(), json!(quantity));
        entry.insert("rare".to_owned(), json!(rare));
        entry.insert("crafted".to_owned(), json!(crafted));
        entry.insert("unit_price".to_owned(), unit_price_json);
        entry.insert(
            "source".to_owned(),
            json!(
                quote
                    .and_then(|quote| quote.get("source"))
                    .and_then(Value::as_str)
                    .unwrap_or("Unpriced")
            ),
        );
        entry.insert(
            "value".to_owned(),
            value.map(json_number).unwrap_or(Value::Null),
        );
        items.push(Value::Object(entry));
    }
    items.sort_by(|left, right| {
        let key = |value: &Value| {
            (
                -value.get("value").and_then(Value::as_f64).unwrap_or(0.0),
                value
                    .get("item")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_lowercase(),
            )
        };
        key(left)
            .partial_cmp(&key(right))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let value: f64 = items
        .iter()
        .filter_map(|entry| entry.get("value").and_then(Value::as_f64))
        .sum();
    let quantity: i64 = items
        .iter()
        .filter_map(|entry| entry.get("quantity").and_then(Value::as_i64))
        .sum();
    let priced = items
        .iter()
        .filter(|entry| !entry.get("unit_price").is_some_and(Value::is_null))
        .count();
    let crafted: i64 = items
        .iter()
        .filter_map(|entry| entry.get("crafted").and_then(Value::as_i64))
        .sum();
    let rare: i64 = items
        .iter()
        .filter_map(|entry| entry.get("rare").and_then(Value::as_i64))
        .sum();
    let valid_time = seconds.is_some_and(|seconds| seconds >= 60.0);
    json!({
        "items": items,
        "quantity": quantity,
        "events": rows.len(),
        "value": if priced > 0 { json_number(value) } else { Value::Null },
        "unpriced": items.len().saturating_sub(priced),
        "priced_types": priced,
        "total_types": items.len(),
        "silver_hour": if valid_time && priced > 0 { Some(value * 3600.0 / seconds.unwrap_or(1.0)) } else { None },
        "units_hour": if valid_time { Some(quantity as f64 * 3600.0 / seconds.unwrap_or(1.0)) } else { None },
        "crafted": crafted,
        "rare": rare,
        "seconds": seconds,
        "warming_up": seconds.is_some_and(|seconds| seconds < 60.0),
    })
}

/// `silver_loot.silver_snapshot(rows, prices)`.
pub fn silver_snapshot(rows: &[LootRow], prices: &Quotes) -> Value {
    let result = summarize(rows, prices, None);
    let mut items = Vec::new();
    for entry in result["items"].as_array().into_iter().flatten() {
        let mut item = entry.as_object().cloned().unwrap_or_default();
        let name = item
            .get("item")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let folded = name.to_lowercase();
        item.insert(
            "group".to_owned(),
            json!(if ["elixir", "draught", "perfume"]
                .iter()
                .any(|word| folded.contains(word))
            {
                "Elixirs"
            } else {
                "Extras / other loot"
            }),
        );
        let quote = prices.get(&name);
        item.insert(
            "price_updated_at".to_owned(),
            json!(
                quote
                    .and_then(|q| q.get("updated_at"))
                    .cloned()
                    .unwrap_or(Value::Null)
            ),
        );
        item.insert(
            "market_id".to_owned(),
            json!(
                quote
                    .and_then(|q| q.get("item_id"))
                    .cloned()
                    .unwrap_or(Value::Null)
            ),
        );
        item.insert(
            "market_region".to_owned(),
            json!(
                quote
                    .and_then(|q| q.get("region"))
                    .cloned()
                    .unwrap_or(Value::Null)
            ),
        );
        item.insert(
            "price_basis".to_owned(),
            json!(
                quote
                    .and_then(|q| q.get("price_basis"))
                    .and_then(Value::as_str)
                    .unwrap_or("market")
            ),
        );
        item.insert(
            "source_url".to_owned(),
            json!(
                quote
                    .and_then(|q| q.get("source_url"))
                    .cloned()
                    .unwrap_or(Value::Null)
            ),
        );
        items.push(Value::Object(item));
    }
    let sum = |field: &str| -> i64 {
        items
            .iter()
            .filter_map(|item| item.get(field).and_then(Value::as_i64))
            .sum()
    };
    let elixir_units: i64 = items
        .iter()
        .filter(|item| item.get("group") == Some(&json!("Elixirs")))
        .filter_map(|item| item.get("quantity").and_then(Value::as_i64))
        .sum();
    json!({
        "items": items,
        "market_silver": result["value"].clone(),
        "units": result["quantity"].clone(),
        "events": result["events"].clone(),
        "elixir_units": elixir_units,
        "extra_units": sum("quantity") - elixir_units,
        "rare_units": result["rare"].clone(),
        "unpriced_types": result["unpriced"].clone(),
        "priced_types": result["priced_types"].clone(),
        "item_types": result["total_types"].clone(),
    })
}
