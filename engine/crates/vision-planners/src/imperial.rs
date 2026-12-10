//! Imperial box comparison rules, ported from `desktop/imperial_planner.py`.
//!
//! Every value comes from the bundled recipe catalog, the bundled craft spec
//! and exact-ID quotes. There is no network, OCR, timer or ledger write. A
//! missing quote stays `null`; it never becomes a zero-cost input.

use crate::Error;
use crate::Result;
use crate::assets;
use serde_json::{Map, Value, json};
use std::cmp::Ordering;
use std::collections::HashMap;

/// Inputs for [`imperial_ranks`]. The optional `catalog` and `spec` exist so a
/// regression can pin a smaller fixture; production always uses the bundled
/// assets.
#[derive(Debug, Clone, Copy)]
pub struct ImperialOptions<'a> {
    pub boxes: i64,
    pub mastery: Option<&'a Value>,
    pub guru_only: bool,
    pub catalog: Option<&'a [Value]>,
    pub spec: Option<&'a Value>,
}

impl<'a> Default for ImperialOptions<'a> {
    fn default() -> Self {
        Self {
            boxes: 1,
            mastery: None,
            guru_only: false,
            catalog: None,
            spec: None,
        }
    }
}

/// Python's `finite`: a JSON number, never a boolean, and never NaN/inf.
fn finite(value: Option<&Value>) -> Option<f64> {
    value
        .filter(|value| !value.is_boolean())
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite())
}

/// `bracket(spec, kind, mastery)`.
///
/// The highest threshold at or below the mastery level wins; if every
/// threshold is above it, the first row is the fallback. An empty table has no
/// bracket.
pub fn bracket<'a>(spec: &'a Value, kind: &str, mastery: f64) -> Option<&'a Value> {
    let rows = spec
        .get("mastery")
        .and_then(|mastery| mastery.get(kind))
        .and_then(Value::as_array)?;
    rows.iter()
        .rev()
        .find(|row| {
            row.get("masteryLevel")
                .and_then(Value::as_f64)
                .is_some_and(|level| level <= mastery)
        })
        .or_else(|| rows.first())
}

/// Python's `(quote, price)` pair. The quote is accepted only when its price is
/// a finite positive number and it is not an NPC-vendor quote. A `price` key
/// that is present but null does not fall back to `unit_price`, matching
/// `dict.get("price", …)`.
fn quote(quotes: &Map<String, Value>, ident: i64) -> (Option<&Map<String, Value>>, Option<f64>) {
    let Some(Value::Object(quote)) = quotes.get(&ident.to_string()) else {
        return (None, None);
    };
    let price_value = match quote.get("price") {
        Some(value) => Some(value),
        None => quote.get("unit_price"),
    };
    let price = finite(price_value);
    let valid = price.is_some_and(|price| price > 0.0)
        && quote.get("price_basis").and_then(Value::as_str) != Some("npc_vendor");
    (valid.then_some(quote), price)
}

#[derive(Debug, Clone)]
enum Basis {
    Npc,
    Market(Value),
    Unpriced,
}

impl Basis {
    fn value(&self) -> Value {
        match self {
            Self::Npc => json!("NPC purchase"),
            Self::Market(source) => source.clone(),
            Self::Unpriced => json!("Unpriced"),
        }
    }

    fn is_npc(&self) -> bool {
        matches!(self, Self::Npc)
    }
}

/// `input_price(ident, quantity, stock_only)`.
fn input_price(
    spec: &Value,
    quotes: &Map<String, Value>,
    ident: i64,
    quantity: f64,
    stock_only: bool,
) -> (Option<f64>, Basis, Option<Value>) {
    let (valid, market) = quote(quotes, ident);
    let meta = spec
        .get("items")
        .and_then(|items| items.get(ident.to_string()));
    let npc = finite(meta.and_then(|item| item.get("npcBuy")));
    let stock = valid.and_then(|quote| quote.get("stock").cloned());
    let market_known = valid.is_some()
        && (!stock_only || finite(stock.as_ref()).is_some_and(|stock| stock >= quantity));
    if npc.is_some_and(|npc| npc > 0.0)
        && (!market_known || npc.unwrap_or(0.0) < market.unwrap_or(f64::INFINITY))
    {
        return (npc, Basis::Npc, None);
    }
    if market_known {
        let source = valid
            .and_then(|quote| quote.get("source"))
            .cloned()
            .unwrap_or_else(|| json!("Central Market"));
        return (market, Basis::Market(source), stock);
    }
    (None, Basis::Unpriced, None)
}

fn base_row(
    box_recipe: &Value,
    mat: &Value,
    quantity: i64,
    boxes: i64,
    payout: f64,
    stock: Option<Value>,
) -> Map<String, Value> {
    let mut row = Map::new();
    row.insert(
        "boxId".to_owned(),
        json!(
            box_recipe
                .get("itemId")
                .and_then(Value::as_i64)
                .unwrap_or(0)
        ),
    );
    row.insert(
        "boxName".to_owned(),
        json!(box_recipe.get("name").and_then(Value::as_str).unwrap_or("")),
    );
    row.insert(
        "boxRecipeId".to_owned(),
        json!(box_recipe.get("id").and_then(Value::as_str).unwrap_or("")),
    );
    row.insert(
        "itemId".to_owned(),
        json!(mat.get("itemId").and_then(Value::as_i64).unwrap_or(0)),
    );
    row.insert(
        "name".to_owned(),
        json!(mat.get("name").and_then(Value::as_str).unwrap_or("")),
    );
    row.insert("quantity".to_owned(), json!(quantity));
    row.insert("boxes".to_owned(), json!(boxes));
    row.insert("payout".to_owned(), json!(payout));
    row.insert("stock".to_owned(), stock.unwrap_or(Value::Null));
    row
}

fn option_number(value: Option<f64>) -> Value {
    value.map_or(Value::Null, |value| json!(value))
}

fn row_cost(row: &Value) -> Option<f64> {
    finite(row.get("cost"))
}

fn map_cost(row: &Map<String, Value>) -> Option<f64> {
    finite(row.get("cost"))
}

fn row_name(row: &Value) -> &str {
    row.get("name").and_then(Value::as_str).unwrap_or("")
}

/// Python's `(cost is None, cost or inf, name)` key, including stable ties.
fn compare_rows(left: &Value, right: &Value) -> Ordering {
    let order = match (row_cost(left), row_cost(right)) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(left), Some(right)) => left.partial_cmp(&right).unwrap_or(Ordering::Equal),
    };
    order.then_with(|| row_name(left).cmp(row_name(right)))
}

/// `imperial_ranks(quotes, boxes=…, mastery=…, guru_only=…)`.
///
/// Quotes are keyed by the exact item ID as a decimal string. Each kind gets
/// `buy`, `craft` and `craftInStock` arrays, sorted by known cost then material
/// name; unknown costs sort last. Payouts use the mastery bracket's
/// `imperialBonus`. A row with no complete material price keeps `cost`,
/// `perBox` and `profit` as `null`.
pub fn imperial_ranks(quotes: &Map<String, Value>, options: ImperialOptions<'_>) -> Result<Value> {
    if !(1..=10_000).contains(&options.boxes) {
        return Err(Error::invalid("Choose 1–10,000 boxes"));
    }
    let fallback_catalog: &[Value] = assets::recipes()
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let catalog = options.catalog.unwrap_or(fallback_catalog);
    let spec = match options.spec {
        Some(spec) => spec,
        None => assets::crafting(),
    };
    let mastery = match options.mastery {
        None | Some(Value::Null) => None,
        Some(Value::Object(mastery)) => Some(mastery),
        Some(_) => return Err(Error::invalid("Mastery must be 0–3,000")),
    };

    let mut by_output: HashMap<i64, Vec<&Value>> = HashMap::new();
    for recipe in catalog {
        let Some(kind) = recipe.get("type").and_then(Value::as_str) else {
            continue;
        };
        if kind != "cooking" && kind != "alchemy" {
            continue;
        }
        if let Some(item_id) = recipe.get("itemId").and_then(Value::as_i64) {
            by_output.entry(item_id).or_default().push(recipe);
        }
        if let Some(rare_id) = recipe
            .get("rare")
            .and_then(|rare| rare.get("itemId"))
            .and_then(Value::as_i64)
        {
            by_output.entry(rare_id).or_default().push(recipe);
        }
    }

    let mut result = Map::new();
    for kind in ["cooking", "alchemy"] {
        let level = match mastery.and_then(|mastery| mastery.get(kind)) {
            None => 0.0,
            Some(value) => {
                finite(Some(value)).ok_or_else(|| Error::invalid("Mastery must be 0–3,000"))?
            }
        };
        if !(0.0..=3000.0).contains(&level) {
            return Err(Error::invalid("Mastery must be 0–3,000"));
        }
        let bracket = bracket(spec, kind, level);
        let bonus = finite(bracket.and_then(|row| row.get("imperialBonus"))).unwrap_or(0.0);
        let max_proc_chance =
            finite(bracket.and_then(|row| row.get("maxProcChance"))).unwrap_or(0.0);
        let rare_additional_chance =
            finite(bracket.and_then(|row| row.get("rareAdditionalChance"))).unwrap_or(0.0);

        let mut buy = Vec::new();
        let mut craft = Vec::new();
        let mut stocked = Vec::new();
        let method = format!("imperial_{kind}");

        for box_recipe in catalog {
            if box_recipe.get("method").and_then(Value::as_str) != Some(method.as_str()) {
                continue;
            }
            let Some(box_id) = box_recipe.get("itemId").and_then(Value::as_i64) else {
                continue;
            };
            if options.guru_only && !matches!(box_id, 9856 | 9871) {
                continue;
            }
            let Some(mats) = box_recipe.get("mats").and_then(Value::as_array) else {
                continue;
            };
            if mats.len() != 1 {
                continue;
            }
            let base = finite(
                spec.get("items")
                    .and_then(|items| items.get(box_id.to_string()))
                    .and_then(|item| item.get("imperialBase")),
            )
            .filter(|base| *base != 0.0);
            let Some(base) = base else {
                continue;
            };

            let mat = &mats[0];
            let mat_id = mat.get("itemId").and_then(Value::as_i64).unwrap_or(0);
            let per_box = finite(mat.get("qty")).unwrap_or(0.0);
            let min_proc = finite(box_recipe.get("minProc"))
                .filter(|proc| *proc != 0.0)
                .unwrap_or(1.0);
            let quantity = (per_box * options.boxes as f64 / min_proc).ceil() as i64;
            let (valid_box_quote, unit) = quote(quotes, mat_id);
            let stock = valid_box_quote.and_then(|quote| quote.get("stock").cloned());
            let cost = valid_box_quote
                .is_some()
                .then(|| unit.unwrap_or(0.0) * quantity as f64);
            let payout = base * (2.5 + bonus) * options.boxes as f64;
            let row = base_row(
                box_recipe,
                mat,
                quantity,
                options.boxes,
                payout,
                stock.clone(),
            );

            let mut buy_row = row.clone();
            buy_row.insert("cost".to_owned(), option_number(cost));
            buy_row.insert(
                "perBox".to_owned(),
                option_number(cost.map(|cost| cost / options.boxes as f64)),
            );
            buy_row.insert(
                "profit".to_owned(),
                option_number(cost.map(|cost| payout - cost)),
            );
            buy_row.insert(
                "inStock".to_owned(),
                json!(
                    cost.is_some()
                        && finite(stock.as_ref()).is_some_and(|stock| stock >= quantity as f64)
                ),
            );
            buy.push(Value::Object(buy_row));

            let mut best: Option<Map<String, Value>> = None;
            let mut best_stock: Option<Map<String, Value>> = None;
            if let Some(sources) = by_output.get(&mat_id) {
                for source in sources {
                    let low = finite(source.get("minProc")).unwrap_or(1.0);
                    let high = finite(source.get("maxProc")).unwrap_or(1.0);
                    let normal = (low + high) / 2.0 + (high - (low + high) / 2.0) * max_proc_chance;
                    let rare_yield = source
                        .get("rare")
                        .and_then(Value::as_object)
                        .map(|rare| {
                            let rare_min = finite(rare.get("minProc")).unwrap_or(0.0);
                            let rare_max = finite(rare.get("maxProc")).unwrap_or(0.0);
                            let average = (rare_min + rare_max) / 2.0;
                            if kind == "cooking" {
                                (average + (rare_max - average) * max_proc_chance)
                                    * (0.2 + rare_additional_chance)
                            } else {
                                average * 0.2
                            }
                        })
                        .unwrap_or(0.0);
                    let source_item = source.get("itemId").and_then(Value::as_i64);
                    let produced = if source_item == Some(mat_id) {
                        normal
                    } else {
                        rare_yield
                    };
                    if produced == 0.0 {
                        continue;
                    }
                    let runs = (quantity as f64 / produced).ceil() as i64;
                    let Some(slots) = source.get("mats").and_then(Value::as_array) else {
                        continue;
                    };

                    for stock_only in [false, true] {
                        let mut resolved: Vec<(i64, f64)> = Vec::new();
                        let mut choices = Map::new();
                        for (index, slot) in slots.iter().enumerate() {
                            let group = slot.get("groupId").and_then(|group| match group {
                                Value::String(text) if !text.is_empty() => Some(text.clone()),
                                Value::Number(number) if number.as_i64() != Some(0) => {
                                    Some(number.to_string())
                                }
                                _ => None,
                            });
                            let options_list: &[Value] = group
                                .as_ref()
                                .and_then(|group| {
                                    spec.get("groups").and_then(|groups| groups.get(group))
                                })
                                .and_then(Value::as_array)
                                .map(Vec::as_slice)
                                .unwrap_or(&[]);
                            let required = match slot.get("required") {
                                Some(value) => finite(Some(value)).unwrap_or(0.0),
                                None => finite(slot.get("qty")).unwrap_or(0.0),
                            };
                            let mut winner: Option<(f64, i64, i64)> = None;
                            for option in options_list {
                                let Some(value) =
                                    finite(option.get("value")).filter(|value| *value > 0.0)
                                else {
                                    continue;
                                };
                                let option_quantity = (required / value).ceil() as i64;
                                let option_id =
                                    option.get("itemId").and_then(Value::as_i64).unwrap_or(0);
                                let (price, _, _) = input_price(
                                    spec,
                                    quotes,
                                    option_id,
                                    (option_quantity * runs) as f64,
                                    stock_only,
                                );
                                let Some(price) = price else {
                                    continue;
                                };
                                let total = option_quantity as f64 * price;
                                if winner
                                    .as_ref()
                                    .is_none_or(|(best_total, _, _)| total < *best_total)
                                {
                                    winner = Some((total, option_id, option_quantity));
                                }
                            }
                            let (ident, quantity) = match winner {
                                Some((_, ident, quantity)) => (ident, quantity as f64),
                                None => (
                                    slot.get("itemId").and_then(Value::as_i64).unwrap_or(0),
                                    finite(slot.get("qty")).unwrap_or(0.0),
                                ),
                            };
                            if !options_list.is_empty() {
                                choices.insert(index.to_string(), json!(ident));
                            }
                            resolved.push((ident, quantity));
                        }

                        let mut needed_order = Vec::new();
                        let mut needed: HashMap<i64, f64> = HashMap::new();
                        for (ident, quantity) in resolved {
                            if !needed.contains_key(&ident) {
                                needed_order.push(ident);
                            }
                            *needed.entry(ident).or_insert(0.0) += quantity * runs as f64;
                        }

                        let mut ingredients = Vec::new();
                        let mut cost_total = 0.0;
                        let mut known = true;
                        let mut in_stock = true;
                        for ident in needed_order {
                            let quantity = needed[&ident];
                            let (price, basis, stock) =
                                input_price(spec, quotes, ident, quantity, stock_only);
                            if let Some(price) = price {
                                cost_total += quantity * price;
                            } else {
                                known = false;
                            }
                            let npc = finite(
                                spec.get("items")
                                    .and_then(|items| items.get(ident.to_string()))
                                    .and_then(|item| item.get("npcBuy")),
                            );
                            let npc_available =
                                basis.is_npc() && npc.is_some_and(|npc| npc > 0.0) && price == npc;
                            if !npc_available
                                && !finite(stock.as_ref()).is_some_and(|stock| stock >= quantity)
                            {
                                in_stock = false;
                            }
                            let name = spec
                                .get("items")
                                .and_then(|items| items.get(ident.to_string()))
                                .and_then(|item| item.get("name"))
                                .and_then(Value::as_str)
                                .ok_or_else(|| Error::invalid("Unknown craft item"))?;
                            ingredients.push(json!({
                                "itemId": ident,
                                "name": name,
                                "quantity": quantity,
                                "unit": option_number(price),
                                "basis": basis.value(),
                                "stock": stock.unwrap_or(Value::Null),
                            }));
                        }

                        let mut candidate = row.clone();
                        candidate.insert(
                            "cost".to_owned(),
                            option_number(known.then_some(cost_total)),
                        );
                        candidate.insert(
                            "perBox".to_owned(),
                            option_number(known.then(|| cost_total / options.boxes as f64)),
                        );
                        candidate.insert(
                            "profit".to_owned(),
                            option_number(known.then_some(payout - cost_total)),
                        );
                        candidate.insert(
                            "recipeId".to_owned(),
                            source.get("id").cloned().unwrap_or(Value::Null),
                        );
                        candidate.insert("runs".to_owned(), json!(runs));
                        candidate
                            .insert("expectedOutput".to_owned(), json!(runs as f64 * produced));
                        candidate.insert(
                            "surplus".to_owned(),
                            json!(runs as f64 * produced - quantity as f64),
                        );
                        candidate.insert("inStock".to_owned(), json!(known && in_stock));
                        candidate.insert("ingredients".to_owned(), Value::Array(ingredients));
                        candidate.insert("choices".to_owned(), Value::Object(choices));

                        if !stock_only {
                            let replace = match &best {
                                None => true,
                                Some(existing) => {
                                    let existing_cost = map_cost(existing);
                                    if !known {
                                        false
                                    } else if existing_cost.is_none() {
                                        true
                                    } else {
                                        cost_total < existing_cost.unwrap_or(f64::INFINITY)
                                    }
                                }
                            };
                            if replace {
                                best = Some(candidate.clone());
                            }
                        }
                        if known && in_stock {
                            let replace = match &best_stock {
                                None => true,
                                Some(existing) => {
                                    cost_total < map_cost(existing).unwrap_or(f64::INFINITY)
                                }
                            };
                            if replace {
                                best_stock = Some(candidate);
                            }
                        }
                    }
                }
            }

            let craft_row = best.unwrap_or_else(|| {
                let mut fallback = row.clone();
                fallback.insert("cost".to_owned(), Value::Null);
                fallback.insert("perBox".to_owned(), Value::Null);
                fallback.insert("profit".to_owned(), Value::Null);
                fallback
            });
            craft.push(Value::Object(craft_row));
            if let Some(stocked_row) = best_stock {
                stocked.push(Value::Object(stocked_row));
            }
        }

        buy.sort_by(compare_rows);
        craft.sort_by(compare_rows);
        stocked.sort_by(compare_rows);
        result.insert(
            kind.to_owned(),
            json!({"buy": buy, "craft": craft, "craftInStock": stocked}),
        );
    }
    Ok(Value::Object(result))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_quotes(spec: &Value, stock_mode: &str, rule: &Value) -> Map<String, Value> {
        let items = spec["items"].as_object().expect("craft items");
        let base = rule["price_base"].as_i64().expect("price base");
        let modulus = rule["price_mod"].as_i64().expect("price modulus");
        let mut quotes = Map::new();
        for key in items.keys() {
            let ident: i64 = key.parse().expect("numeric item id");
            let mut quote = Map::new();
            quote.insert("price".to_owned(), json!(base + ident % modulus));
            let stock = match stock_mode {
                "available" | "missing" => rule["stock"][stock_mode].clone(),
                "mixed" => {
                    let even = rule["stock"]["mixed"]["even"].as_i64().expect("even stock");
                    let odd = rule["stock"]["mixed"]["odd"].as_i64().expect("odd stock");
                    json!(if ident % 2 != 0 { odd } else { even })
                }
                other => panic!("unknown stock fixture {other}"),
            };
            if !stock.is_null() {
                quote.insert("stock".to_owned(), stock);
            }
            quotes.insert(key.clone(), Value::Object(quote));
        }
        quotes
    }

    fn assert_value_eq(expected: &Value, actual: &Value, context: &str) {
        match (expected, actual) {
            (Value::Number(left), Value::Number(right)) => {
                let (Some(left), Some(right)) = (left.as_f64(), right.as_f64()) else {
                    panic!("{context}: non-f64 JSON number");
                };
                let tolerance = 1e-9 * left.abs().max(right.abs()).max(1.0);
                assert!(
                    (left - right).abs() <= tolerance,
                    "{context}: {left} != {right}"
                );
            }
            _ => assert_eq!(expected, actual, "{context}"),
        }
    }

    fn feed_hash(hash: &mut u64, bytes: &[u8]) {
        for byte in bytes {
            *hash ^= u64::from(*byte);
            *hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }

    fn digest_value(hash: &mut u64, value: &Value) {
        match value {
            Value::Null => feed_hash(hash, b"n"),
            Value::Bool(value) => feed_hash(hash, if *value { b"b1" } else { b"b0" }),
            Value::String(value) => {
                feed_hash(hash, b"s");
                feed_hash(hash, &(value.len() as u32).to_be_bytes());
                feed_hash(hash, value.as_bytes());
            }
            Value::Number(value) => {
                let value = value.as_f64().expect("fixture number");
                feed_hash(hash, b"d");
                feed_hash(hash, &value.to_bits().to_be_bytes());
            }
            _ => panic!("unsupported fixture value"),
        }
    }

    fn rows_digest(rows: &[Value], fields: &[&str]) -> u64 {
        let mut hash = 0xcbf2_9ce4_8422_2325;
        for row in rows {
            for field in fields {
                digest_value(&mut hash, &row[*field]);
            }
        }
        hash
    }

    fn assert_sorted(rows: &[Value], context: &str) {
        for pair in rows.windows(2) {
            let left = &pair[0];
            let right = &pair[1];
            let left_name = left["name"].as_str().unwrap_or("");
            let right_name = right["name"].as_str().unwrap_or("");
            let ordered = match (left["cost"].as_f64(), right["cost"].as_f64()) {
                (Some(left_cost), Some(right_cost)) => {
                    left_cost < right_cost || (left_cost == right_cost && left_name <= right_name)
                }
                (Some(_), None) => true,
                (None, Some(_)) => false,
                (None, None) => left_name <= right_name,
            };
            assert!(ordered, "{context}: rows are not sorted");
        }
    }

    fn assert_row_math(rows: &[Value], boxes: i64, context: &str) {
        for (index, row) in rows.iter().enumerate() {
            let cost = row["cost"].as_f64();
            let per_box = row["perBox"].as_f64();
            let profit = row["profit"].as_f64();
            let payout = row["payout"].as_f64().expect("payout");
            match cost {
                Some(cost) => {
                    let per_box = per_box.expect("perBox with cost");
                    let profit = profit.expect("profit with cost");
                    let per_box_tolerance = 1e-9 * cost.abs().max(1.0);
                    assert!(
                        (per_box - cost / boxes as f64).abs() <= per_box_tolerance,
                        "{context}: row {index} perBox"
                    );
                    let profit_tolerance = 1e-9 * payout.abs().max(profit.abs()).max(1.0);
                    assert!(
                        (profit - (payout - cost)).abs() <= profit_tolerance,
                        "{context}: row {index} profit"
                    );
                }
                None => {
                    assert!(
                        per_box.is_none(),
                        "{context}: row {index} perBox without cost"
                    );
                    assert!(
                        profit.is_none(),
                        "{context}: row {index} profit without cost"
                    );
                }
            }
            if row["inStock"].as_bool() == Some(true) {
                assert!(
                    cost.is_some(),
                    "{context}: row {index} in stock without cost"
                );
            }
        }
    }

    /// The compact fixture stores the full count and an exact-f64 checksum of
    /// every row; the three sample rows only make a failure readable. Regenerate
    /// it from the repository root with `python engine/tools/imperial_golden.py`.
    #[test]
    fn golden_fixture_matches_the_python_planner() {
        let fixture: Value =
            serde_json::from_str(include_str!("../tests/fixtures/imperial-golden.json"))
                .expect("golden fixture");
        assert_eq!(fixture["schema"].as_u64(), Some(2), "fixture schema");
        let fields: Vec<&str> = fixture["fields"]
            .as_array()
            .expect("fields")
            .iter()
            .map(|field| field.as_str().expect("field name"))
            .collect();
        let spec = assets::crafting();
        assert_eq!(
            fixture["items"].as_u64().expect("fixture items") as usize,
            spec["items"].as_object().expect("craft items").len(),
            "fixture item count"
        );
        let rule = &fixture["quote_rule"];
        for case in fixture["cases"].as_array().expect("cases") {
            let stock = case["stock"].as_str().expect("stock");
            let quotes = fixture_quotes(spec, stock, rule);
            let boxes = case["boxes"].as_i64().expect("boxes");
            let options = ImperialOptions {
                boxes,
                mastery: Some(&case["mastery"]),
                guru_only: case["guru_only"].as_bool().expect("guru flag"),
                ..Default::default()
            };
            let actual = imperial_ranks(&quotes, options).expect("imperial ranks");
            for kind in ["cooking", "alchemy"] {
                for mode in ["buy", "craft", "craftInStock"] {
                    let expected = &case["result"][kind][mode];
                    let actual_rows = actual[kind][mode].as_array().expect("actual rows");
                    let expected_count = expected["count"].as_u64().expect("row count") as usize;
                    assert_eq!(
                        expected_count,
                        actual_rows.len(),
                        "{} {kind} {mode} row count",
                        case["name"]
                    );
                    assert_sorted(actual_rows, &format!("{} {kind} {mode}", case["name"]));
                    assert_row_math(
                        actual_rows,
                        boxes,
                        &format!("{} {kind} {mode}", case["name"]),
                    );
                    for sample in expected["samples"].as_array().expect("samples") {
                        let sample = sample.as_array().expect("sample");
                        let index = sample[0].as_u64().expect("sample index") as usize;
                        let values = sample[1].as_array().expect("sample values");
                        assert_eq!(
                            values.len(),
                            fields.len(),
                            "{} {kind} {mode} sample {index} field count",
                            case["name"]
                        );
                        let row = actual_rows.get(index).unwrap_or_else(|| {
                            panic!(
                                "{} {kind} {mode} sample index {index} is out of range",
                                case["name"]
                            )
                        });
                        for (field, value) in fields.iter().zip(values) {
                            assert_value_eq(
                                value,
                                &row[*field],
                                &format!(
                                    "{} {kind} {mode} sample {index} field {field}",
                                    case["name"]
                                ),
                            );
                        }
                    }
                    let expected_digest = expected["digest"].as_str().expect("digest");
                    let actual_digest = format!("{:016x}", rows_digest(actual_rows, &fields));
                    assert_eq!(
                        expected_digest, actual_digest,
                        "{} {kind} {mode} digest",
                        case["name"]
                    );
                }
            }
        }
    }

    fn error_for(quotes: &Map<String, Value>, options: ImperialOptions<'_>) -> String {
        imperial_ranks(quotes, options)
            .expect_err("invalid options")
            .to_string()
    }

    #[test]
    fn invalid_box_and_mastery_are_refused() {
        let quotes = Map::new();
        let message = |options| error_for(&quotes, options);
        assert!(
            message(ImperialOptions {
                boxes: 0,
                ..Default::default()
            })
            .contains("1–10,000")
        );
        assert!(
            message(ImperialOptions {
                boxes: 10_001,
                ..Default::default()
            })
            .contains("1–10,000")
        );
        let too_low = json!({"cooking": -1, "alchemy": 0});
        assert!(
            message(ImperialOptions {
                mastery: Some(&too_low),
                ..Default::default()
            })
            .contains("0–3,000")
        );
        let too_high = json!({"cooking": 0, "alchemy": 3001});
        assert!(
            message(ImperialOptions {
                mastery: Some(&too_high),
                ..Default::default()
            })
            .contains("0–3,000")
        );
        let boolean = json!({"cooking": true, "alchemy": 0});
        assert!(
            message(ImperialOptions {
                mastery: Some(&boolean),
                ..Default::default()
            })
            .contains("0–3,000")
        );
        let not_an_object = json!(1500);
        assert!(
            message(ImperialOptions {
                mastery: Some(&not_an_object),
                ..Default::default()
            })
            .contains("0–3,000")
        );
    }

    #[test]
    fn npc_vendor_and_null_prices_are_not_market_prices() {
        let mut quotes = Map::new();
        quotes.insert(
            "1".to_owned(),
            json!({"price": 500, "price_basis": "npc_vendor"}),
        );
        let (valid, price) = quote(&quotes, 1);
        assert!(valid.is_none());
        assert_eq!(price, Some(500.0));

        let mut null_price = Map::new();
        null_price.insert("1".to_owned(), json!({"price": null, "unit_price": 700}));
        let (valid, price) = quote(&null_price, 1);
        assert!(valid.is_none());
        assert_eq!(price, None);

        let mut fallback = Map::new();
        fallback.insert("1".to_owned(), json!({"unit_price": 700}));
        let (valid, price) = quote(&fallback, 1);
        assert!(valid.is_some());
        assert_eq!(price, Some(700.0));
    }

    #[test]
    fn unknown_input_stays_unpriced() {
        let quotes = Map::new();
        let (price, basis, stock) =
            input_price(assets::crafting(), &quotes, 999_999_999, 1.0, false);
        assert_eq!(price, None);
        assert_eq!(basis.value(), json!("Unpriced"));
        assert!(stock.is_none());
    }

    #[test]
    fn bracket_uses_the_highest_reached_threshold() {
        let spec = assets::crafting();
        assert_eq!(
            bracket(spec, "cooking", 0.0).unwrap()["masteryLevel"],
            json!(0)
        );
        assert_eq!(
            bracket(spec, "cooking", 75.0).unwrap()["masteryLevel"],
            json!(50)
        );
        assert_eq!(
            bracket(spec, "cooking", 3000.0).unwrap()["masteryLevel"],
            json!(3000)
        );
    }
}
