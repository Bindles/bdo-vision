//! Recipe model validation, craft-panel reply validation and the linked model
//! store from `craft_economy` and `craft_panel_contract`.

use crate::Error;
use crate::Result;
use crate::assets;
use crate::loot::Quotes;
use rusqlite::{Connection, params};
use serde_json::{Map, Value, json};
use std::collections::HashSet;
use std::path::Path;

fn recipe_index() -> &'static std::collections::HashMap<String, Value> {
    static INDEX: std::sync::OnceLock<std::collections::HashMap<String, Value>> =
        std::sync::OnceLock::new();
    INDEX.get_or_init(|| {
        assets::recipes()
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|recipe| {
                let id = recipe.get("id")?.as_str()?.to_owned();
                Some((id, recipe.clone()))
            })
            .collect()
    })
}

pub fn recipe(id: &str) -> Option<&'static Value> {
    recipe_index().get(id)
}

/// The bundled craft item name for an ID, when the ID is part of the spec.
pub fn item_name(id: i64) -> Option<&'static str> {
    assets::crafting()
        .get("items")?
        .get(id.to_string())?
        .get("name")?
        .as_str()
}

pub fn item_ids() -> Vec<i64> {
    let mut ids: Vec<i64> = assets::crafting()
        .get("items")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|items| items.keys())
        .filter_map(|id| id.parse().ok())
        .collect();
    ids.sort_unstable();
    ids
}

fn number(value: Option<&Value>, low: f64, high: f64) -> Option<f64> {
    let value = value?;
    if value.is_boolean() {
        return None;
    }
    value
        .as_f64()
        .filter(|value| value.is_finite() && (low..=high).contains(value))
}

fn integer(value: Option<&Value>, low: i64, high: i64) -> Option<i64> {
    // Python's panel contract uses `type(value) is int`; a JSON 3.0 is a
    // different type even though its value is whole.
    let value = value?;
    if value.is_boolean() {
        return None;
    }
    let number = value.as_i64()?;
    (low..=high).contains(&number).then_some(number)
}

/// `craft_economy.validate_model`.
pub fn validate_model(body: &Value) -> Result<Value> {
    let Some(body) = body.as_object() else {
        return Err(Error::invalid("Invalid price model"));
    };
    let Some(ident) = body.get("recipe_id").and_then(Value::as_str) else {
        return Err(Error::invalid("Unknown recipe"));
    };
    let Some(recipe) = recipe(ident) else {
        return Err(Error::invalid("Unknown recipe"));
    };
    let mut result = Map::new();
    result.insert("recipe_id".to_owned(), json!(ident));
    if let Some(region) = body.get("region") {
        let Some(region) = region.as_str() else {
            return Err(Error::invalid("Unknown model region"));
        };
        let region = region.to_uppercase();
        if region != "NA" && region != "EU" {
            return Err(Error::invalid("Unknown model region"));
        }
        result.insert("region".to_owned(), json!(region));
    }
    for (key, low, high, message) in [
        ("yield", 0.01, 100.0, "Invalid yield"),
        ("retention", 0.0, 100.0, "Invalid retention"),
        ("extra", 0.0, 1e12, "Invalid extra"),
    ] {
        if number(body.get(key), low, high).is_none() {
            return Err(Error::invalid(message));
        }
        // Preserve whether the caller sent an integer or a float, as Python
        // keeps the original number in its validated model.
        result.insert(key.to_owned(), body[key].clone());
    }
    if let Some(rows) = body.get("materials") {
        let Some(rows) = rows.as_array() else {
            return Err(Error::invalid("Invalid resolved ingredients"));
        };
        let Some(slots) = recipe.get("mats").and_then(Value::as_array) else {
            return Err(Error::invalid("Recipe has no ingredients"));
        };
        if rows.len() != slots.len() {
            return Err(Error::invalid("Invalid resolved ingredients"));
        }
        let spec = assets::crafting();
        let mut checked = Vec::new();
        for (given, slot) in rows.iter().zip(slots) {
            let Some(given) = given.as_object() else {
                return Err(Error::invalid("Invalid ingredient identity"));
            };
            let Some(item_id) = given.get("itemId").and_then(Value::as_i64) else {
                return Err(Error::invalid("Invalid ingredient identity"));
            };
            if given.get("itemId").is_some_and(Value::is_boolean) {
                return Err(Error::invalid("Invalid ingredient identity"));
            }
            let group_id = slot.get("groupId").and_then(|id| match id {
                Value::String(text) => (!text.is_empty()).then(|| text.clone()),
                Value::Number(number) => Some(number.to_string()),
                _ => None,
            });
            let qty = if let Some(group_id) = group_id.filter(|id| id != "0") {
                let options = spec
                    .get("groups")
                    .and_then(|groups| groups.get(&group_id))
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let Some(choice) = options
                    .iter()
                    .find(|option| option.get("itemId").and_then(Value::as_i64) == Some(item_id))
                else {
                    return Err(Error::invalid("Ingredient is not a valid substitution"));
                };
                let required = slot
                    .get("required")
                    .or_else(|| slot.get("qty"))
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                let value = choice
                    .get("value")
                    .and_then(Value::as_f64)
                    .filter(|value| *value > 0.0)
                    .unwrap_or(1.0);
                (required / value).ceil()
            } else if slot.get("itemId").and_then(Value::as_i64) == Some(item_id) {
                slot.get("qty").and_then(Value::as_f64).unwrap_or(0.0)
            } else {
                return Err(Error::invalid("Ingredient is not a valid substitution"));
            };
            let name = spec
                .get("items")
                .and_then(|items| items.get(item_id.to_string()))
                .and_then(|item| item.get("name"))
                .and_then(Value::as_str)
                .ok_or_else(|| Error::invalid("Invalid ingredient identity"))?;
            if given.get("qty").and_then(Value::as_f64) != Some(qty)
                || given.get("name").and_then(Value::as_str) != Some(name)
            {
                return Err(Error::invalid(
                    "Ingredient quantity/name disagrees with recipe",
                ));
            }
            let qty = if qty.is_finite() && qty.fract() == 0.0 && qty.abs() <= i64::MAX as f64 {
                json!(qty as i64)
            } else {
                json!(qty)
            };
            checked.push(json!({"itemId": item_id, "name": name, "qty": qty}));
        }
        result.insert("materials".to_owned(), Value::Array(checked));
    }
    if body.get("cost_basis").and_then(Value::as_str) == Some("recursive_plan") {
        let cost = body.get("input_cost_per_batch");
        if let Some(cost) = cost
            && number(Some(cost), 0.0, 1e15).is_none()
        {
            return Err(Error::invalid("Invalid linked input cost"));
        }
        result.insert("cost_basis".to_owned(), json!("recursive_plan"));
        result.insert(
            "input_cost_per_batch".to_owned(),
            cost.cloned().unwrap_or(Value::Null),
        );
    }
    Ok(Value::Object(result))
}

/// `craft_economy.save_model`.
pub fn save_model(path: &Path, body: &Value) -> Result<Value> {
    let model = validate_model(body)?;
    let db = Connection::open(path)?;
    db.busy_timeout(std::time::Duration::from_secs(5))?;
    db.execute(
        "CREATE TABLE IF NOT EXISTS craft_models (recipe_id TEXT PRIMARY KEY,payload TEXT NOT NULL)",
        [],
    )?;
    let payload = serde_json::to_string(&model)?;
    db.execute(
        "INSERT INTO craft_models VALUES (?,?) ON CONFLICT(recipe_id) DO UPDATE SET payload=excluded.payload",
        params![model["recipe_id"].as_str().unwrap_or_default(), payload],
    )?;
    Ok(model)
}

/// `craft_economy.load_model`.
pub fn load_model(path: &Path, ident: &str) -> Result<Option<Value>> {
    let db = Connection::open(path)?;
    db.busy_timeout(std::time::Duration::from_secs(5))?;
    let exists = db
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type='table' AND name='craft_models'",
            [],
            |_| Ok(()),
        )
        .is_ok();
    if !exists {
        return Ok(None);
    }
    let payload: Option<String> = db
        .query_row(
            "SELECT payload FROM craft_models WHERE recipe_id=?",
            [ident],
            |row| row.get(0),
        )
        .ok();
    let Some(payload) = payload else {
        return Ok(None);
    };
    let value: Value = serde_json::from_str(&payload)?;
    validate_model(&value).map(Some)
}

/// `craft_economy.material_price`: the cheaper of a market quote and the NPC
/// buy value, except that an NPC-vendor quote is not a market material price.
pub fn material_price(material: &Value, quotes: &Quotes) -> Option<f64> {
    let name = material.get("name").and_then(Value::as_str)?;
    let quote = quotes.get(name);
    let value = quote
        .filter(|quote| quote.get("price_basis").and_then(Value::as_str) != Some("npc_vendor"))
        .and_then(|quote| quote.get("unit_price").and_then(Value::as_f64));
    let npc = material
        .get("itemId")
        .and_then(Value::as_i64)
        .and_then(|id| {
            assets::crafting()
                .get("items")
                .and_then(|items| items.get(id.to_string()))
        })
        .and_then(|item| item.get("npcBuy"))
        .and_then(Value::as_f64);
    match (value, npc) {
        (Some(value), Some(npc)) => Some(value.min(npc)),
        (Some(value), None) => Some(value),
        (None, Some(npc)) => Some(npc),
        (None, None) => None,
    }
}

/// `craft_panel_contract.validate_reply`. The result is bounded and only names
/// ingredients the shipped recipe spec admits.
pub fn validate_reply(value: &Value, expected_recipe: &str) -> Result<Value> {
    let Some(object) = value.as_object() else {
        return Err(Error::invalid("Invalid crafting reply"));
    };
    if let Some(error) = object.get("error") {
        let Some(error) = error.as_str() else {
            return Err(Error::invalid("Invalid error"));
        };
        return Ok(json!({"error": error.chars().take(400).collect::<String>()}));
    }
    if object.get("recipe").and_then(Value::as_str) != Some(expected_recipe) {
        return Err(Error::invalid("Recipe changed"));
    }
    let batches = integer(object.get("batches"), 0, 1_000_000_000)
        .ok_or_else(|| Error::invalid("Invalid crafts"))?;
    integer(object.get("maxCrafts"), 0, 1_000_000_000)
        .ok_or_else(|| Error::invalid("Invalid crafts"))?;
    for key in ["seconds", "output", "gross", "profit", "perHour", "peak"] {
        let Some(number) = object.get(key) else {
            return Err(Error::invalid("Invalid model number"));
        };
        if number.is_null() && matches!(key, "gross" | "profit" | "perHour") {
            continue;
        }
        let valid = number
            .as_f64()
            .is_some_and(|value| value.is_finite() && value.abs() <= 1e24)
            && !number.is_boolean();
        if !valid {
            return Err(Error::invalid("Invalid model number"));
        }
    }
    let Some(rows) = object.get("rows").and_then(Value::as_array) else {
        return Err(Error::invalid("Too many ingredients"));
    };
    if rows.len() > 12 {
        return Err(Error::invalid("Too many ingredients"));
    }
    let spec = assets::crafting();
    let mut seen = HashSet::new();
    for row in rows {
        let Some(row) = row.as_object() else {
            return Err(Error::invalid("Invalid ingredient"));
        };
        let Some(ident) = row.get("id").and_then(Value::as_i64) else {
            return Err(Error::invalid("Invalid ingredient"));
        };
        if row.get("id").is_some_and(Value::is_boolean) || ident <= 0 {
            return Err(Error::invalid("Invalid ingredient"));
        }
        let Some(definition) = spec
            .get("items")
            .and_then(|items| items.get(ident.to_string()))
        else {
            return Err(Error::invalid("Invalid ingredient"));
        };
        if !seen.insert(ident) {
            return Err(Error::invalid("Invalid ingredient"));
        }
        if row.get("name").and_then(Value::as_str) != definition.get("name").and_then(Value::as_str)
        {
            return Err(Error::invalid("Invalid ingredient name"));
        }
        let mut numbers = [0.0f64; 3];
        for (index, key) in ["ratio", "quantity", "leftover"].iter().enumerate() {
            let Some(value) = number(row.get(*key), 0.0, 1e15) else {
                return Err(Error::invalid("Invalid ingredient count"));
            };
            numbers[index] = value;
        }
        if numbers[0] <= 0.0 || numbers[1] != numbers[0] * batches as f64 {
            return Err(Error::invalid("Invalid ingredient ratio"));
        }
    }
    if !object.get("fits").is_some_and(Value::is_boolean) {
        return Err(Error::invalid("Invalid fit state"));
    }
    let mut result = object.clone();
    result.insert(
        "name".to_owned(),
        json!(
            object
                .get("name")
                .map(|name| match name {
                    Value::String(text) => text.clone(),
                    other => other.to_string(),
                })
                .unwrap_or_default()
                .chars()
                .take(120)
                .collect::<String>()
        ),
    );
    result.insert(
        "note".to_owned(),
        json!(
            object
                .get("note")
                .map(|note| match note {
                    Value::String(text) => text.clone(),
                    other => other.to_string(),
                })
                .unwrap_or_default()
                .chars()
                .take(400)
                .collect::<String>()
        ),
    );
    Ok(Value::Object(result))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_validation_keeps_the_shipped_bounds() {
        assert!(
            validate_model(
                &json!({"recipe_id": "missing", "yield": 1, "retention": 1, "extra": 0})
            )
            .is_err()
        );
        let id = assets::recipes().as_array().unwrap()[0]["id"]
            .as_str()
            .unwrap();
        assert!(
            validate_model(&json!({"recipe_id": id, "yield": 1, "retention": 1, "extra": 0}))
                .is_ok()
        );
        assert!(
            validate_model(&json!({"recipe_id": id, "yield": true, "retention": 1, "extra": 0}))
                .is_err()
        );
    }

    #[test]
    fn linked_model_round_trips_through_the_profile() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("loot-history.sqlite3");
        let id = assets::recipes().as_array().unwrap()[0]["id"]
            .as_str()
            .unwrap();
        let body = json!({"recipe_id": id, "yield": 2, "retention": 84.5, "extra": 0});
        let saved = save_model(&path, &body).unwrap();
        assert_eq!(saved["yield"], json!(2));
        assert_eq!(load_model(&path, id).unwrap().unwrap(), saved);
        assert!(load_model(&path, "missing").unwrap().is_none());
    }

    #[test]
    fn material_price_prefers_the_verified_npc_or_market_floor() {
        let mut quotes = Quotes::new();
        quotes.insert(
            "Milk".to_owned(),
            json!({"unit_price": 12000, "price_basis": "market"}),
        );
        let material = json!({"name": "Milk", "itemId": 9501});
        assert_eq!(material_price(&material, &quotes), Some(12000.0));
        quotes.insert(
            "Milk".to_owned(),
            json!({"unit_price": 500, "price_basis": "npc_vendor"}),
        );
        assert_eq!(material_price(&material, &quotes), None);
    }
}
