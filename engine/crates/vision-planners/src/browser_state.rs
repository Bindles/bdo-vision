//! Import the planner state that lives in browser `localStorage`.
//!
//! The shipped planner keeps its own state in a few keys. This module reads an
//! exported map of those keys and produces the same shapes the native planner
//! can consume. It never writes files or the network, and a malformed value is
//! reported as absent instead of being replaced by invented data.
//!
//! Gear sanitization is a direct port of `sanitizeItem`/`sanitizeState` in
//! `desktop/assets/gear-planner.js`, including the slot rules and the 12-build
//! cap. Non-scalar labels are the only deliberate deviation: the browser would
//! label an object as `[object Object]`, while this port treats it as empty so
//! a malformed item can never become a real equipment name.

use serde_json::{Map, Value, json};
use std::collections::HashSet;

pub const GEAR_KEY: &str = "vision-gear-v1";
pub const CRAFT_STUDIO_KEY: &str = "vision.craft.studio.v1";
pub const ROADMAP_KEY: &str = "vision.craft.roadmap.v1";
pub const CRAFT_WORKFLOW_KEY: &str = "vision.craft.workspace.v1";
pub const CRAFT_SIMULATOR_KEY: &str = "vision.craft.simulator.v1";
pub const CP_PLAN_KEY: &str = "vision-cp-plan-v1";

/// The combined file written by the browser's **Export native state** action.
pub const PLANNER_STATE_SCHEMA: &str = "bdo-vision-planner-state/v1";

/// Every key this module can consume, in the order a combined export writes.
pub const PLANNER_STATE_KEYS: [&str; 6] = [
    GEAR_KEY,
    CRAFT_STUDIO_KEY,
    ROADMAP_KEY,
    CRAFT_WORKFLOW_KEY,
    CRAFT_SIMULATOR_KEY,
    CP_PLAN_KEY,
];

pub const WORKFLOWS: [&str; 4] = ["planner", "simulator", "imperial", "timers"];

const MAX_BUILDS: usize = 12;
const MAX_NAME_CHARS: usize = 150;
const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;
const CATEGORIES: [i64; 8] = [1, 5, 10, 15, 20, 40, 45, 85];
const ORIGIN_NAMES: [&str; 4] = [
    "labreska's helmet",
    "fallen god's armor",
    "dahn's gloves",
    "ator's shoes",
];

/// One equipment slot and its compatibility rule, in `gear-planner.js` order.
struct Slot {
    key: &'static str,
    main_category: i64,
    rule: SlotRule,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SlotRule {
    /// Main, awakening, sub-weapon and alchemy stone accept any sub-category.
    Any,
    Tool,
    Clothes,
    UpTo(i64),
    Exact(i64),
}

const SLOTS: [Slot; 22] = [
    Slot {
        key: "main",
        main_category: 1,
        rule: SlotRule::Any,
    },
    Slot {
        key: "awakening",
        main_category: 10,
        rule: SlotRule::Any,
    },
    Slot {
        key: "sub",
        main_category: 5,
        rule: SlotRule::Any,
    },
    Slot {
        key: "helmet",
        main_category: 15,
        rule: SlotRule::Exact(1),
    },
    Slot {
        key: "armor",
        main_category: 15,
        rule: SlotRule::Exact(2),
    },
    Slot {
        key: "gloves",
        main_category: 15,
        rule: SlotRule::Exact(3),
    },
    Slot {
        key: "shoes",
        main_category: 15,
        rule: SlotRule::Exact(4),
    },
    Slot {
        key: "necklace",
        main_category: 20,
        rule: SlotRule::Exact(2),
    },
    Slot {
        key: "belt",
        main_category: 20,
        rule: SlotRule::Exact(4),
    },
    Slot {
        key: "ring1",
        main_category: 20,
        rule: SlotRule::Exact(1),
    },
    Slot {
        key: "ring2",
        main_category: 20,
        rule: SlotRule::Exact(1),
    },
    Slot {
        key: "earring1",
        main_category: 20,
        rule: SlotRule::Exact(3),
    },
    Slot {
        key: "earring2",
        main_category: 20,
        rule: SlotRule::Exact(3),
    },
    Slot {
        key: "stone",
        main_category: 45,
        rule: SlotRule::Any,
    },
    Slot {
        key: "artifact1",
        main_category: 85,
        rule: SlotRule::Exact(6),
    },
    Slot {
        key: "artifact2",
        main_category: 85,
        rule: SlotRule::Exact(6),
    },
    Slot {
        key: "tool",
        main_category: 40,
        rule: SlotRule::Tool,
    },
    Slot {
        key: "clothes",
        main_category: 15,
        rule: SlotRule::Clothes,
    },
    Slot {
        key: "lightstone1",
        main_category: 85,
        rule: SlotRule::UpTo(5),
    },
    Slot {
        key: "lightstone2",
        main_category: 85,
        rule: SlotRule::UpTo(5),
    },
    Slot {
        key: "lightstone3",
        main_category: 85,
        rule: SlotRule::UpTo(5),
    },
    Slot {
        key: "lightstone4",
        main_category: 85,
        rule: SlotRule::UpTo(5),
    },
];

/// The sanitized gear state plus the other browser keys that were accepted.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportedState {
    pub gear: Value,
    pub gear_imported: bool,
    pub workflow: Option<String>,
    pub craft_studio: Option<Map<String, Value>>,
    pub roadmap: Option<Map<String, Value>>,
    pub simulator: Option<Map<String, Value>>,
    pub cp_plan: Option<Map<String, Value>>,
}

impl ImportedState {
    /// Keys that were present and had a usable shape, in a stable order.
    pub fn accepted_keys(&self) -> Vec<&'static str> {
        let mut keys = Vec::new();
        if self.gear_imported {
            keys.push(GEAR_KEY);
        }
        if self.craft_studio.is_some() {
            keys.push(CRAFT_STUDIO_KEY);
        }
        if self.roadmap.is_some() {
            keys.push(ROADMAP_KEY);
        }
        if self.workflow.is_some() {
            keys.push(CRAFT_WORKFLOW_KEY);
        }
        if self.simulator.is_some() {
            keys.push(CRAFT_SIMULATOR_KEY);
        }
        if self.cp_plan.is_some() {
            keys.push(CP_PLAN_KEY);
        }
        keys
    }

    /// Imported builds only. A malformed gear key holds a starter build for
    /// its callers, but that starter was not part of the export and is not
    /// reported as imported data.
    pub fn gear_builds(&self) -> usize {
        if !self.gear_imported {
            return 0;
        }
        self.gear
            .get("builds")
            .and_then(Value::as_array)
            .map_or(0, Vec::len)
    }

    /// A small, explicit report for a CLI or settings screen.
    pub fn summary(&self) -> Value {
        json!({
            "accepted": self.accepted_keys(),
            "gear_builds": self.gear_builds(),
            "workflow": self.workflow,
            "craft_studio": self.craft_studio.is_some(),
            "roadmap": self.roadmap.is_some(),
            "simulator": self.simulator.is_some(),
            "cp_plan": self.cp_plan.is_some(),
        })
    }
}

/// Read a browser export file. It accepts the combined
/// `bdo-vision-planner-state/v1` file, a plain map of `localStorage` keys, the
/// gear **Export builds** file and the crafting **Export plans** file.
///
/// A `localStorage` value is a JSON string, so a string that parses is decoded
/// before sanitization. A malformed value stays absent; it never becomes an
/// imported blank build or an invented count. A file with no known planner key
/// is an error, not an empty import.
pub fn import_export(value: &Value) -> Result<ImportedState, String> {
    let object = value
        .as_object()
        .ok_or_else(|| "the export is not a JSON object".to_owned())?;
    let schema = object.get("schema").and_then(Value::as_str);
    let data = object.get("data").and_then(Value::as_object);

    let mut entries = if schema == Some(PLANNER_STATE_SCHEMA) {
        data.cloned()
            .ok_or_else(|| "the combined export has no data object".to_owned())?
    } else if let Some(data) = data.filter(|data| has_known_key(data)) {
        data.clone()
    } else {
        object.clone()
    };

    // A gear backup is the raw state, not a map of localStorage keys.
    if !has_known_key(&entries) && entries.get("builds").is_some_and(Value::is_array) {
        let gear = Value::Object(entries);
        entries = Map::new();
        entries.insert(GEAR_KEY.to_owned(), gear);
    } else if !has_known_key(&entries)
        && schema.is_some_and(|schema| schema.starts_with("bdo-vision-crafting/"))
        && let Some(data) = object.get("data").and_then(Value::as_object)
    {
        // The crafting **Export plans** file wraps the studio state in `data`.
        entries.insert(CRAFT_STUDIO_KEY.to_owned(), Value::Object(data.clone()));
    }

    if !has_known_key(&entries) {
        return Err(format!(
            "the export does not contain a known planner key ({})",
            PLANNER_STATE_KEYS.join(", ")
        ));
    }

    for key in [
        GEAR_KEY,
        CRAFT_STUDIO_KEY,
        ROADMAP_KEY,
        CRAFT_WORKFLOW_KEY,
        CRAFT_SIMULATOR_KEY,
        CP_PLAN_KEY,
    ] {
        if let Some(value) = entries.get_mut(key) {
            *value = decode_value(value);
        }
    }
    Ok(import_storage(&entries))
}

fn has_known_key(entries: &Map<String, Value>) -> bool {
    PLANNER_STATE_KEYS
        .iter()
        .any(|key| entries.contains_key(*key))
}

/// A `localStorage` value is a JSON string; a native edited map may already
/// hold the parsed object. A non-JSON string is left in place so the
/// sanitizers can reject it without guessing.
fn decode_value(value: &Value) -> Value {
    if let Some(text) = value.as_str()
        && let Ok(parsed) = serde_json::from_str(text)
    {
        return parsed;
    }
    value.clone()
}

/// Read the exported browser keys. Unknown keys are ignored.
pub fn import_storage(entries: &Map<String, Value>) -> ImportedState {
    let gear_value = entries.get(GEAR_KEY);
    let gear_imported = gear_value.is_some_and(has_importable_builds);
    let gear = gear_value.map_or_else(blank_gear, import_gear);

    let craft_studio = entries
        .get(CRAFT_STUDIO_KEY)
        .and_then(Value::as_object)
        .cloned();

    let roadmap = entries.get(ROADMAP_KEY).and_then(Value::as_object).cloned();

    let workflow = entries
        .get(CRAFT_WORKFLOW_KEY)
        .and_then(Value::as_str)
        .filter(|value| WORKFLOWS.contains(value))
        .map(str::to_owned);

    let simulator = entries
        .get(CRAFT_SIMULATOR_KEY)
        .and_then(Value::as_object)
        .cloned();

    let cp_plan = entries.get(CP_PLAN_KEY).and_then(import_cp_plan);

    ImportedState {
        gear,
        gear_imported,
        workflow,
        craft_studio,
        roadmap,
        simulator,
        cp_plan,
    }
}

/// The exact `sanitizeState` contract from `gear-planner.js`.
pub fn import_gear(value: &Value) -> Value {
    let Some(raw) = value.as_object() else {
        return blank_gear();
    };
    let Some(builds) = raw.get("builds").and_then(Value::as_array) else {
        return blank_gear();
    };
    let mut seen = HashSet::new();
    let sanitized: Vec<Value> = builds
        .iter()
        .take(MAX_BUILDS)
        .filter(|build| {
            let Some(object) = build.as_object() else {
                return false;
            };
            let Some(id) = object.get("id").and_then(Value::as_str) else {
                return false;
            };
            seen.insert(id.to_owned())
        })
        .filter_map(|build| build.as_object().map(sanitize_build))
        .collect();
    if sanitized.is_empty() {
        return blank_gear();
    }
    let active = raw
        .get("active")
        .and_then(Value::as_str)
        .filter(|active| {
            sanitized
                .iter()
                .any(|build| build.get("id").and_then(Value::as_str) == Some(*active))
        })
        .map_or_else(
            || sanitized[0]["id"].clone(),
            |active| Value::String(active.to_owned()),
        );
    json!({
        "version": 1,
        "active": active,
        "builds": sanitized,
    })
}

/// A malformed or empty key is reported as absent, not as an imported blank
/// build. `sanitizeState` still returns the starter build for its own callers.
fn has_importable_builds(value: &Value) -> bool {
    value
        .as_object()
        .and_then(|object| object.get("builds"))
        .and_then(Value::as_array)
        .is_some_and(|builds| {
            builds.iter().take(MAX_BUILDS).any(|build| {
                build
                    .as_object()
                    .and_then(|object| object.get("id"))
                    .is_some_and(Value::is_string)
            })
        })
}

fn blank_gear() -> Value {
    json!({
        "version": 1,
        "active": "starter",
        "builds": [{
            "id": "starter",
            "name": "My equipment",
            "character": "",
            "current": {},
            "target": {},
            "sheet": {"ap": null, "aap": null, "dp": null},
            "budget": 0,
        }],
    })
}

fn sanitize_build(build: &Map<String, Value>) -> Value {
    let name = clean(build.get("name"));
    let name = if name.is_empty() {
        "Untitled build".to_owned()
    } else {
        name
    };
    let mut output = Map::new();
    output.insert("id".to_owned(), Value::String(clean(build.get("id"))));
    output.insert("name".to_owned(), Value::String(name));
    output.insert(
        "character".to_owned(),
        Value::String(clean(build.get("character"))),
    );

    for side in ["current", "target"] {
        let source = build.get(side).and_then(Value::as_object);
        let mut loadout = Map::new();
        for slot in &SLOTS {
            let Some(item) = source
                .and_then(|source| source.get(slot.key))
                .and_then(sanitize_item)
            else {
                continue;
            };
            if fits(&item, slot) {
                loadout.insert(slot.key.to_owned(), item);
            }
        }
        output.insert(side.to_owned(), Value::Object(loadout));
    }

    let sheet = build.get("sheet").and_then(Value::as_object);
    output.insert(
        "sheet".to_owned(),
        json!({
            "ap": sheet.and_then(|sheet| number(sheet.get("ap"), 2_000.0)),
            "aap": sheet.and_then(|sheet| number(sheet.get("aap"), 2_000.0)),
            "dp": sheet.and_then(|sheet| number(sheet.get("dp"), 2_000.0)),
        }),
    );
    output.insert(
        "budget".to_owned(),
        json!(number(build.get("budget"), 1e15).unwrap_or(0)),
    );
    Value::Object(output)
}

fn sanitize_item(value: &Value) -> Option<Value> {
    let object = value.as_object()?;
    let name = clean(object.get("name"));
    if name.trim().is_empty() {
        return None;
    }
    let id = number(object.get("id"), 10_000_000.0)?;
    if id == 0 {
        return None;
    }
    let enhance = number(object.get("enhance"), 30.0)?;
    let main_category = object.get("mainCategory")?.as_f64()?;
    if !main_category.is_finite() || main_category.fract() != 0.0 {
        return None;
    }
    let main_category = main_category as i64;
    if !CATEGORIES.contains(&main_category) {
        return None;
    }
    let sub_category = number(object.get("subCategory"), 100.0).unwrap_or(0);
    let caphras = number(object.get("caphras"), 20.0).unwrap_or(0);
    let market_listed = object.get("marketListed") != Some(&Value::Bool(false));
    let origin_key = name.to_lowercase().replace('\u{2019}', "'");
    let max_enhance = if ORIGIN_NAMES.contains(&origin_key.as_str()) {
        Some(5)
    } else {
        number(object.get("maxEnhance"), 30.0)
    };
    Some(json!({
        "id": id,
        "name": name,
        "mainCategory": main_category,
        "subCategory": sub_category,
        "enhance": enhance,
        "caphras": caphras,
        "marketListed": market_listed,
        "maxEnhance": max_enhance,
    }))
}

fn fits(item: &Value, slot: &Slot) -> bool {
    let main = item
        .get("mainCategory")
        .and_then(Value::as_i64)
        .unwrap_or_default();
    if main != slot.main_category {
        return false;
    }
    let sub = item
        .get("subCategory")
        .and_then(Value::as_i64)
        .unwrap_or_default();
    match slot.rule {
        SlotRule::Any => true,
        SlotRule::Tool => sub <= 8,
        SlotRule::Clothes => sub == 5 || sub == 6,
        SlotRule::UpTo(limit) => sub <= limit,
        SlotRule::Exact(want) => sub == want,
    }
}

fn import_cp_plan(value: &Value) -> Option<Map<String, Value>> {
    let object = value.as_object()?;
    let counts = object.get("counts")?.as_object()?;
    let mut sanitized = Map::new();
    for (key, value) in counts {
        if let Some(quantity) = number(Some(value), 1e15) {
            sanitized.insert(key.clone(), json!(quantity));
        }
    }
    let mut plan = object.clone();
    plan.insert("counts".to_owned(), Value::Object(sanitized));
    Some(plan)
}

/// `clean`: coerce a scalar to a 150-character label. Falsy values are empty,
/// exactly like `String(s || '')` for the strings and numbers the planner uses.
fn clean(value: Option<&Value>) -> String {
    let text = match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => {
            if number.as_f64() == Some(0.0) {
                String::new()
            } else {
                number.to_string()
            }
        }
        Some(Value::Bool(true)) => "true".to_owned(),
        _ => String::new(),
    };
    text.chars().take(MAX_NAME_CHARS).collect()
}

/// `Number(v)` in JavaScript, restricted to non-negative safe integers up to
/// `max`. A boolean, object or empty string is not a number.
fn number(value: Option<&Value>, max: f64) -> Option<i64> {
    let value = value?;
    let parsed = match value {
        Value::Number(number) => number.as_f64()?,
        Value::String(text) => {
            let text = text.trim();
            if text.is_empty() {
                return None;
            }
            parse_js_number(text)?
        }
        _ => return None,
    };
    if !parsed.is_finite()
        || parsed.fract() != 0.0
        || parsed < 0.0
        || parsed > max
        || parsed > MAX_SAFE_INTEGER
    {
        return None;
    }
    Some(parsed as i64)
}

fn parse_js_number(text: &str) -> Option<f64> {
    if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        return i64::from_str_radix(hex, 16).ok().map(|value| value as f64);
    }
    if let Some(binary) = text.strip_prefix("0b").or_else(|| text.strip_prefix("0B")) {
        return i64::from_str_radix(binary, 2)
            .ok()
            .map(|value| value as f64);
    }
    if let Some(octal) = text.strip_prefix("0o").or_else(|| text.strip_prefix("0O")) {
        return i64::from_str_radix(octal, 8).ok().map(|value| value as f64);
    }
    text.parse::<f64>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ring() -> Value {
        json!({
            "id": 123,
            "name": "Kharazad Ring",
            "mainCategory": 20,
            "subCategory": 1,
            "enhance": 4,
            "caphras": 2,
            "marketListed": true,
            "maxEnhance": 10,
        })
    }

    fn build(id: &str) -> Value {
        json!({
            "id": id,
            "name": "Build",
            "character": "",
            "current": {},
            "target": {},
            "sheet": {"ap": null, "aap": null, "dp": null},
            "budget": 0,
        })
    }

    #[test]
    fn a_valid_gear_state_round_trips_with_item_fields() {
        let mut current = Map::new();
        current.insert("ring1".to_owned(), ring());
        let state = json!({
            "version": 1,
            "active": "b1",
            "builds": [{
                "id": "b1",
                "name": "Main",
                "character": "Ranger",
                "current": current,
                "target": {},
                "sheet": {"ap": 280, "aap": null, "dp": "350"},
                "budget": "1000000",
            }],
        });
        let output = import_gear(&state);
        assert_eq!(output["version"], json!(1));
        assert_eq!(output["active"], json!("b1"));
        assert_eq!(output["builds"][0]["name"], json!("Main"));
        assert_eq!(output["builds"][0]["character"], json!("Ranger"));
        assert_eq!(output["builds"][0]["current"]["ring1"]["id"], json!(123));
        assert_eq!(output["builds"][0]["current"]["ring1"]["enhance"], json!(4));
        assert_eq!(output["builds"][0]["current"]["ring1"]["caphras"], json!(2));
        assert_eq!(output["builds"][0]["sheet"]["ap"], json!(280));
        assert_eq!(output["builds"][0]["sheet"]["aap"], Value::Null);
        assert_eq!(output["builds"][0]["sheet"]["dp"], json!(350));
        assert_eq!(output["builds"][0]["budget"], json!(1_000_000));
    }

    #[test]
    fn thirteen_builds_keep_the_first_twelve() {
        let builds: Vec<Value> = (0..13).map(|index| build(&format!("b{index}"))).collect();
        let output = import_gear(&json!({"active": "b0", "builds": builds}));
        let builds = output["builds"].as_array().unwrap();
        assert_eq!(builds.len(), 12);
        assert_eq!(builds[11]["id"], json!("b11"));
        assert_eq!(output["active"], json!("b0"));
    }

    #[test]
    fn duplicate_build_ids_are_dropped() {
        let output = import_gear(&json!({
            "active": "b2",
            "builds": [build("b1"), build("b1"), build("b2")],
        }));
        let builds = output["builds"].as_array().unwrap();
        assert_eq!(builds.len(), 2);
        assert_eq!(builds[0]["id"], json!("b1"));
        assert_eq!(builds[1]["id"], json!("b2"));
        assert_eq!(output["active"], json!("b2"));
    }

    #[test]
    fn an_invalid_item_is_dropped_but_the_build_stays() {
        let mut current = Map::new();
        current.insert("ring1".to_owned(), ring());
        // A belt sub-category does not fit a ring slot.
        current.insert(
            "ring2".to_owned(),
            json!({
                "id": 55, "name": "Kharazad Belt", "mainCategory": 20,
                "subCategory": 4, "enhance": 0,
            }),
        );
        // A missing enhancement is not a valid item.
        current.insert(
            "belt".to_owned(),
            json!({
                "id": 56, "name": "Kharazad Belt", "mainCategory": 20,
                "subCategory": 4,
            }),
        );
        let output = import_gear(&json!({
            "builds": [{
                "id": "b1", "name": "Main", "current": current,
                "target": {}, "sheet": {}, "budget": 0,
            }],
        }));
        assert_eq!(output["builds"][0]["current"]["ring1"]["id"], json!(123));
        assert!(output["builds"][0]["current"].get("ring2").is_none());
        assert!(output["builds"][0]["current"].get("belt").is_none());
        assert_eq!(output["builds"][0]["sheet"]["ap"], Value::Null);
    }

    #[test]
    fn malformed_gear_yields_the_starter_build() {
        for value in [json!(null), json!({"builds": "nope"}), json!([1, 2])] {
            let output = import_gear(&value);
            assert_eq!(output["active"], json!("starter"));
            assert_eq!(output["builds"].as_array().unwrap().len(), 1);
            assert_eq!(output["builds"][0]["id"], json!("starter"));
            assert_eq!(output["builds"][0]["sheet"]["ap"], Value::Null);
        }
    }

    #[test]
    fn origin_items_cap_enhancement_at_five() {
        let output = import_gear(&json!({
            "builds": [{
                "id": "b1", "name": "Main",
                "current": {"armor": {
                    "id": 1, "name": "Fallen God\u{2019}s Armor", "mainCategory": 15,
                    "subCategory": 2, "enhance": 7, "maxEnhance": 30,
                }},
                "target": {}, "sheet": {}, "budget": 0,
            }],
        }));
        let armor = &output["builds"][0]["current"]["armor"];
        assert_eq!(armor["name"], json!("Fallen God\u{2019}s Armor"));
        assert_eq!(armor["maxEnhance"], json!(5));
        assert_eq!(armor["marketListed"], json!(true));
    }

    #[test]
    fn slot_rules_match_the_browser() {
        let cases = [
            ("tool", 40, 8, true),
            ("tool", 40, 9, false),
            ("clothes", 15, 5, true),
            ("clothes", 15, 6, true),
            ("clothes", 15, 4, false),
            ("lightstone1", 85, 5, true),
            ("lightstone1", 85, 6, false),
            ("artifact1", 85, 6, true),
            ("artifact1", 85, 5, false),
            ("ring1", 20, 1, true),
            ("ring1", 20, 2, false),
            ("main", 1, 99, true),
            ("stone", 45, 9, true),
        ];
        for (slot, main, sub, expected) in cases {
            let slot = SLOTS
                .iter()
                .find(|candidate| candidate.key == slot)
                .unwrap();
            let item = json!({"mainCategory": main, "subCategory": sub});
            assert_eq!(
                fits(&item, slot),
                expected,
                "{slot_key}",
                slot_key = slot.key
            );
        }
    }

    #[test]
    fn ids_and_numbers_follow_the_browser_bounds() {
        let base = json!({
            "name": "Ring", "mainCategory": 20, "subCategory": 1, "enhance": 0,
        });
        for id in [
            json!(0),
            json!("0"),
            json!(-1),
            json!(true),
            json!(10_000_001),
        ] {
            let mut item = base.clone();
            item["id"] = id;
            assert!(sanitize_item(&item).is_none());
        }
        let mut item = base.clone();
        item["id"] = json!("123");
        assert_eq!(sanitize_item(&item).unwrap()["id"], json!(123));
        let mut item = base;
        item["id"] = json!(123);
        item["marketListed"] = json!(false);
        assert_eq!(sanitize_item(&item).unwrap()["marketListed"], json!(false));
    }

    #[test]
    fn a_malformed_gear_key_is_not_reported_as_imported() {
        for value in [
            json!(null),
            json!({"builds": "nope"}),
            json!({"builds": []}),
        ] {
            let mut entries = Map::new();
            entries.insert(GEAR_KEY.to_owned(), value);
            let imported = import_storage(&entries);
            assert!(!imported.gear_imported);
            assert!(!imported.accepted_keys().contains(&GEAR_KEY));
            assert_eq!(imported.gear_builds(), 0);
        }
    }

    #[test]
    fn long_names_are_truncated_to_150_characters() {
        let name = "n".repeat(200);
        let output = import_gear(&json!({
            "builds": [{
                "id": "b1", "name": name,
                "current": {}, "target": {}, "sheet": {}, "budget": 0,
            }],
        }));
        assert_eq!(
            output["builds"][0]["name"]
                .as_str()
                .unwrap()
                .chars()
                .count(),
            150
        );
    }

    #[test]
    fn an_invalid_workflow_is_absent_not_defaulted() {
        let mut entries = Map::new();
        entries.insert(
            CRAFT_WORKFLOW_KEY.to_owned(),
            Value::String("gear".to_owned()),
        );
        let imported = import_storage(&entries);
        assert!(imported.workflow.is_none());
        assert!(!imported.accepted_keys().contains(&CRAFT_WORKFLOW_KEY));
        assert_eq!(imported.gear_builds(), 0);
    }

    #[test]
    fn counts_with_wrong_types_are_ignored() {
        let mut entries = Map::new();
        entries.insert(
            CP_PLAN_KEY.to_owned(),
            json!({
                "cp": 490,
                "counts": {"catalyst": "750000", "witch": -1, "leaf": {}, "empty": null},
            }),
        );
        entries.insert(
            CRAFT_SIMULATOR_KEY.to_owned(),
            json!({"recipeId": 5, "stock": {"1": 10}}),
        );
        let imported = import_storage(&entries);
        assert!(imported.simulator.is_some());
        assert_eq!(imported.gear_builds(), 0);
        let plan = imported.cp_plan.as_ref().unwrap();
        assert_eq!(plan["cp"], json!(490));
        assert_eq!(plan["counts"]["catalyst"], json!(750_000));
        assert!(plan["counts"].get("witch").is_none());
        assert!(plan["counts"].get("leaf").is_none());
    }

    #[test]
    fn a_malformed_cp_plan_is_absent() {
        let mut entries = Map::new();
        entries.insert(CP_PLAN_KEY.to_owned(), json!({"cp": 490}));
        assert!(import_storage(&entries).cp_plan.is_none());
        entries.insert(
            CP_PLAN_KEY.to_owned(),
            json!({"counts": ["not", "a", "map"]}),
        );
        assert!(import_storage(&entries).cp_plan.is_none());
    }

    #[test]
    fn a_combined_export_decodes_local_storage_strings() {
        let gear = serde_json::to_string(&json!({
            "version": 1,
            "active": "b1",
            "builds": [build("b1")],
        }))
        .unwrap();
        let cp = serde_json::to_string(&json!({"counts": {"catalyst": 750_000}})).unwrap();
        let exported = json!({
            "schema": PLANNER_STATE_SCHEMA,
            "exportedAt": "2026-12-09T12:00:00.000Z",
            "data": {
                GEAR_KEY: gear,
                ROADMAP_KEY: "{\"goals\":{\"x\":1}}",
                CRAFT_WORKFLOW_KEY: "timers",
                CRAFT_SIMULATOR_KEY: "{\"quantity\":1000}",
                CP_PLAN_KEY: cp,
            },
        });
        let imported = import_export(&exported).unwrap();
        assert_eq!(
            imported.accepted_keys(),
            vec![
                GEAR_KEY,
                ROADMAP_KEY,
                CRAFT_WORKFLOW_KEY,
                CRAFT_SIMULATOR_KEY,
                CP_PLAN_KEY
            ]
        );
        assert_eq!(imported.gear_builds(), 1);
        assert_eq!(imported.workflow.as_deref(), Some("timers"));
        assert_eq!(imported.roadmap.unwrap()["goals"]["x"], json!(1));
        assert_eq!(
            imported.cp_plan.unwrap()["counts"]["catalyst"],
            json!(750_000)
        );
    }

    #[test]
    fn a_raw_gear_build_export_is_accepted() {
        let imported = import_export(&json!({
            "version": 1,
            "active": "b1",
            "builds": [build("b1")],
        }))
        .unwrap();
        assert_eq!(imported.accepted_keys(), vec![GEAR_KEY]);
        assert_eq!(imported.gear_builds(), 1);
    }

    #[test]
    fn a_crafting_plans_export_is_accepted() {
        let imported = import_export(&json!({
            "schema": "bdo-vision-crafting/v2",
            "exportedAt": "2026-12-09T12:00:00.000Z",
            "data": {"variants": {"1": 2}},
        }))
        .unwrap();
        assert_eq!(imported.accepted_keys(), vec![CRAFT_STUDIO_KEY]);
        assert_eq!(imported.craft_studio.unwrap()["variants"]["1"], json!(2));
    }

    #[test]
    fn an_export_without_a_known_key_is_rejected() {
        for value in [
            json!(null),
            json!([]),
            json!({"schema": PLANNER_STATE_SCHEMA}),
            json!({"schema": PLANNER_STATE_SCHEMA, "data": {}}),
            json!({"unknown": "key"}),
        ] {
            assert!(import_export(&value).is_err(), "accepted {value}");
        }
    }

    #[test]
    fn a_malformed_known_value_is_accepted_as_absent() {
        let imported = import_export(&json!({
            "schema": PLANNER_STATE_SCHEMA,
            "data": {GEAR_KEY: "{not json"},
        }))
        .unwrap();
        assert!(imported.accepted_keys().is_empty());
        assert!(!imported.gear_imported);
    }

    #[test]
    fn storage_import_reports_every_accepted_key() {
        let mut entries = Map::new();
        entries.insert(
            GEAR_KEY.to_owned(),
            json!({"active": "b1", "builds": [build("b1")]}),
        );
        entries.insert(CRAFT_STUDIO_KEY.to_owned(), json!({"variants": {"1": 2}}));
        entries.insert(ROADMAP_KEY.to_owned(), json!({"goals": {"x": 1}}));
        entries.insert(
            CRAFT_WORKFLOW_KEY.to_owned(),
            Value::String("timers".to_owned()),
        );
        entries.insert(CRAFT_SIMULATOR_KEY.to_owned(), json!({"quantity": 1000}));
        entries.insert(CP_PLAN_KEY.to_owned(), json!({"counts": {"catalyst": 1}}));
        entries.insert("unknown".to_owned(), json!(1));
        let imported = import_storage(&entries);
        assert_eq!(
            imported.accepted_keys(),
            vec![
                GEAR_KEY,
                CRAFT_STUDIO_KEY,
                ROADMAP_KEY,
                CRAFT_WORKFLOW_KEY,
                CRAFT_SIMULATOR_KEY,
                CP_PLAN_KEY
            ]
        );
        assert_eq!(imported.gear_builds(), 1);
        assert_eq!(imported.summary()["workflow"], json!("timers"));
        assert_eq!(imported.summary()["gear_builds"], json!(1));
    }
}
