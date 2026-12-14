//! The immutable assets the shipped planner reads from `desktop/assets`.
//!
//! They are embedded so parity tests and the bridge cannot silently read a
//! different copy from the working directory.

use crate::market;
use serde_json::Value;
use std::sync::OnceLock;

const RECIPES: &str = include_str!("../../../../desktop/assets/recipes.json");
const CRAFTING: &str = include_str!("../../../../desktop/assets/crafting-data.json");
const CP: &str = include_str!("../../../../desktop/assets/cp-data.json");
const NAMES: &str = include_str!("../../../../desktop/assets/item-names.json");
const FAIRY: &str = include_str!("../../../../desktop/assets/fairy-catalog.json");

fn parsed(source: &str) -> Value {
    serde_json::from_str(source).expect("bundled planner asset is valid JSON")
}

pub fn recipes() -> &'static Value {
    static VALUE: OnceLock<Value> = OnceLock::new();
    VALUE.get_or_init(|| parsed(RECIPES))
}

pub fn crafting() -> &'static Value {
    static VALUE: OnceLock<Value> = OnceLock::new();
    VALUE.get_or_init(|| parsed(CRAFTING))
}

pub fn cp() -> &'static Value {
    static VALUE: OnceLock<Value> = OnceLock::new();
    VALUE.get_or_init(|| parsed(CP))
}

pub fn item_names() -> &'static Value {
    static VALUE: OnceLock<Value> = OnceLock::new();
    VALUE.get_or_init(|| parsed(NAMES))
}

/// The exact bundled Fairy Codex catalog. Recorded finds come from the
/// profile; this asset only supplies the static treasure facts.
pub fn fairy() -> &'static Value {
    static VALUE: OnceLock<Value> = OnceLock::new();
    VALUE.get_or_init(|| parsed(FAIRY))
}

/// The exact case-folded name table from `item_names.NAMES`.
pub fn exact_names() -> &'static std::collections::HashMap<String, String> {
    static VALUE: OnceLock<std::collections::HashMap<String, String>> = OnceLock::new();
    VALUE.get_or_init(|| {
        item_names()
            .as_array()
            .expect("item-names.json is an array")
            .iter()
            .filter_map(Value::as_str)
            .map(|name| (market::casefold(name), name.to_owned()))
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_assets_have_the_shipped_shape() {
        assert_eq!(recipes().as_array().unwrap().len(), 990);
        assert_eq!(crafting()["items"].as_object().unwrap().len(), 1_665);
        assert_eq!(cp()["maxCp"], 600);
        assert_eq!(item_names().as_array().unwrap().len(), 217);
        assert_eq!(fairy().as_array().unwrap().len(), 12);
        assert_eq!(fairy()[0]["name"], "Upgraded Telescope");
    }
}
