//! The read-only Gear Studio page.
//!
//! The page consumes the sanitized `vision-gear-v1` value from the imported
//! `planner-state.json`. It never opens the profile, the ledger, a quote cache
//! or the network. A missing build, slot, name or enhancement stays visibly
//! unknown; it is never replaced by a zero or a starter item.

use super::PageState;
use serde_json::Value;

const MAX_BUILDS: usize = 12;
const MAX_SLOTS: usize = 22;

/// One equipped item. `enhance` is the displayed enhancement level; `caphras`
/// and `max_enhance` are optional because the browser state may omit them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GearItem {
    pub id: i64,
    pub name: String,
    pub enhance: i64,
    pub caphras: Option<i64>,
    pub max_enhance: Option<i64>,
}

impl GearItem {
    fn from_value(value: &Value) -> Option<Self> {
        let object = value.as_object()?;
        let id = object.get("id").and_then(Value::as_i64)?;
        if !(1..10_000_000).contains(&id) {
            return None;
        }
        let name = object
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty())?
            .chars()
            .take(150)
            .collect::<String>();
        let enhance = object.get("enhance").and_then(Value::as_i64)?;
        if !(0..=30).contains(&enhance) {
            return None;
        }
        let caphras = object
            .get("caphras")
            .and_then(Value::as_i64)
            .filter(|value| (0..=30).contains(value));
        let max_enhance = object
            .get("maxEnhance")
            .and_then(Value::as_i64)
            .filter(|value| (0..=30).contains(value));
        Some(Self {
            id,
            name,
            enhance,
            caphras,
            max_enhance,
        })
    }

    /// `Name +N`, with Caphras only when the imported state carries it.
    pub fn label(&self) -> String {
        let mut label = format!("{} +{}", self.name, self.enhance);
        if let Some(caphras) = self.caphras.filter(|value| *value > 0) {
            label.push_str(&format!(" · Caphras {caphras}"));
        }
        label
    }
}

/// One imported build. `current` and `target` keep the browser slot order and
/// only contain slots that passed the browser sanitizer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GearBuild {
    pub id: String,
    pub name: String,
    pub character: String,
    pub current: Vec<(String, GearItem)>,
    pub target: Vec<(String, GearItem)>,
    pub ap: Option<i64>,
    pub aap: Option<i64>,
    pub dp: Option<i64>,
    pub budget: Option<i64>,
}

impl GearBuild {
    fn from_value(value: &Value) -> Option<Self> {
        let object = value.as_object()?;
        let id = object
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|id| !id.is_empty())?
            .chars()
            .take(150)
            .collect::<String>();
        let name = object
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or("Untitled build")
            .chars()
            .take(150)
            .collect::<String>();
        let character = object
            .get("character")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default()
            .chars()
            .take(150)
            .collect::<String>();
        let current = loadout(object.get("current"));
        let target = loadout(object.get("target"));
        let sheet = object.get("sheet").and_then(Value::as_object);
        let sheet_value = |key: &str| {
            sheet
                .and_then(|sheet| sheet.get(key))
                .and_then(Value::as_i64)
                .filter(|value| (0..=100_000).contains(value))
        };
        let budget = object
            .get("budget")
            .and_then(Value::as_i64)
            .filter(|value| (0..=9_007_199_254_740_992).contains(value));
        Some(Self {
            id,
            name,
            character,
            current,
            target,
            ap: sheet_value("ap"),
            aap: sheet_value("aap"),
            dp: sheet_value("dp"),
            budget,
        })
    }

    /// Slots in the browser order, with the current and target item for each.
    /// A slot absent from both sides is not shown.
    pub fn slots(&self) -> Vec<(&str, Option<&GearItem>, Option<&GearItem>)> {
        let mut slots = Vec::new();
        for key in SLOT_ORDER {
            let current = self
                .current
                .iter()
                .find(|(slot, _)| slot == key)
                .map(|(_, item)| item);
            let target = self
                .target
                .iter()
                .find(|(slot, _)| slot == key)
                .map(|(_, item)| item);
            if current.is_some() || target.is_some() {
                slots.push((key, current, target));
            }
        }
        slots
    }

    pub fn changed_slots(&self) -> usize {
        self.slots()
            .iter()
            .filter(|(_, current, target)| current != target)
            .count()
    }
}

/// The imported gear page. `active` is the browser's active build id, or the
/// first build when the imported id is missing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GearPage {
    pub state: PageState,
    pub builds: Vec<GearBuild>,
    pub active: Option<String>,
    pub basis: String,
    pub note: Option<String>,
}

impl Default for GearPage {
    fn default() -> Self {
        Self {
            state: PageState::Loading,
            builds: Vec::new(),
            active: None,
            basis: "Reading imported gear state…".to_owned(),
            note: None,
        }
    }
}

impl GearPage {
    pub fn unavailable(message: impl Into<String>) -> Self {
        Self {
            state: PageState::Unavailable(message.into()),
            builds: Vec::new(),
            active: None,
            basis: "Gear Studio unavailable".to_owned(),
            note: None,
        }
    }

    /// Parse the sanitized `gear` object from `planner-state.json`.
    pub fn from_gear(value: &Value) -> Self {
        let Some(object) = value.as_object() else {
            return Self::unavailable(
                "No imported gear builds. Export native state from Gear Studio, then run vision import-state.",
            );
        };
        let Some(builds) = object.get("builds").and_then(Value::as_array) else {
            return Self::unavailable(
                "No imported gear builds. Export native state from Gear Studio, then run vision import-state.",
            );
        };
        if builds.len() > MAX_BUILDS {
            return Self::unavailable(
                "Too many gear builds in the imported state. Export native state again.",
            );
        }
        let mut parsed = Vec::with_capacity(builds.len());
        for build in builds {
            let Some(build) = GearBuild::from_value(build) else {
                return Self::unavailable(
                    "An imported gear build is invalid. Export native state again.",
                );
            };
            parsed.push(build);
        }
        if parsed.is_empty() {
            return Self::unavailable(
                "No usable gear builds in the imported state. Export native state again.",
            );
        }
        let builds = parsed;
        let active = object
            .get("active")
            .and_then(Value::as_str)
            .filter(|active| builds.iter().any(|build| build.id == *active))
            .map(str::to_owned)
            .or_else(|| builds.first().map(|build| build.id.clone()));
        Self {
            state: PageState::Ready,
            builds,
            active,
            basis: "Imported browser gear state · read-only".to_owned(),
            note: None,
        }
    }

    pub fn active_build(&self) -> Option<&GearBuild> {
        let active = self.active.as_deref()?;
        self.builds.iter().find(|build| build.id == active)
    }

    pub fn selected_build(&self, index: Option<usize>) -> Option<&GearBuild> {
        index.and_then(|index| self.builds.get(index))
    }

    pub fn slot_count(&self) -> usize {
        self.builds
            .iter()
            .map(|build| build.current.len().max(build.target.len()))
            .sum()
    }
}

fn loadout(value: Option<&Value>) -> Vec<(String, GearItem)> {
    let Some(object) = value.and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut slots = Vec::new();
    for key in SLOT_ORDER {
        let Some(item) = object.get(key).and_then(GearItem::from_value) else {
            continue;
        };
        slots.push((key.to_owned(), item));
        if slots.len() >= MAX_SLOTS {
            break;
        }
    }
    slots
}

/// The browser slot order. A new slot in the browser state is ignored until
/// this list and the page layout know how to show it.
pub const SLOT_ORDER: [&str; 22] = [
    "main",
    "awakening",
    "sub",
    "helmet",
    "armor",
    "gloves",
    "shoes",
    "necklace",
    "belt",
    "ring1",
    "ring2",
    "earring1",
    "earring2",
    "stone",
    "artifact1",
    "artifact2",
    "tool",
    "clothes",
    "lightstone1",
    "lightstone2",
    "lightstone3",
    "lightstone4",
];

pub fn slot_label(slot: &str) -> &str {
    match slot {
        "main" => "Main weapon",
        "awakening" => "Awakening weapon",
        "sub" => "Sub-weapon",
        "helmet" => "Helmet",
        "armor" => "Armor",
        "gloves" => "Gloves",
        "shoes" => "Shoes",
        "necklace" => "Necklace",
        "belt" => "Belt",
        "ring1" => "Ring 1",
        "ring2" => "Ring 2",
        "earring1" => "Earring 1",
        "earring2" => "Earring 2",
        "stone" => "Alchemy stone",
        "artifact1" => "Artifact 1",
        "artifact2" => "Artifact 2",
        "tool" => "Tool",
        "clothes" => "Clothes",
        "lightstone1" => "Lightstone 1",
        "lightstone2" => "Lightstone 2",
        "lightstone3" => "Lightstone 3",
        "lightstone4" => "Lightstone 4",
        _ => "Unknown slot",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn item(name: &str, enhance: i64) -> Value {
        json!({
            "id": 123,
            "name": name,
            "mainCategory": 20,
            "subCategory": 1,
            "enhance": enhance,
            "caphras": 2,
            "maxEnhance": 10,
        })
    }

    fn state() -> Value {
        json!({
            "version": 1,
            "active": "b2",
            "builds": [
                {
                    "id": "b1",
                    "name": "Main",
                    "character": "Ranger",
                    "current": {"ring1": item("Kharazad Ring", 4)},
                    "target": {"ring1": item("Kharazad Ring", 5)},
                    "sheet": {"ap": 280, "aap": null, "dp": 350},
                    "budget": 1_000_000
                },
                {
                    "id": "b2",
                    "name": "Grind",
                    "character": "",
                    "current": {},
                    "target": {},
                    "sheet": {},
                    "budget": 0
                }
            ]
        })
    }

    #[test]
    fn parses_builds_and_keeps_unknown_sheet_values() {
        let page = GearPage::from_gear(&state());
        assert!(page.state.is_ready());
        assert_eq!(page.builds.len(), 2);
        assert_eq!(page.active.as_deref(), Some("b2"));
        assert_eq!(page.active_build().unwrap().name, "Grind");
        let main = &page.builds[0];
        assert_eq!(main.ap, Some(280));
        assert_eq!(main.aap, None);
        assert_eq!(main.dp, Some(350));
        assert_eq!(main.budget, Some(1_000_000));
        assert_eq!(main.current[0].1.label(), "Kharazad Ring +4 · Caphras 2");
        assert_eq!(main.target[0].1.enhance, 5);
        assert_eq!(main.changed_slots(), 1);
    }

    #[test]
    fn missing_or_invalid_state_is_unavailable_not_an_empty_build() {
        for value in [
            json!(null),
            json!({}),
            json!({"builds": []}),
            json!({"builds": [{}]}),
        ] {
            let page = GearPage::from_gear(&value);
            assert!(!page.state.is_ready());
            assert!(page.builds.is_empty());
            assert!(page.active.is_none());
        }
    }

    #[test]
    fn invalid_items_are_skipped_and_do_not_become_zero() {
        let page = GearPage::from_gear(&json!({
            "builds": [{
                "id": "b1",
                "name": "Main",
                "current": {
                    "ring1": {"id": 1, "name": "Ring", "enhance": -1},
                    "ring2": {"id": 2, "name": "", "enhance": 0},
                    "belt": {"id": 3, "name": "Belt", "enhance": 0}
                },
                "target": {},
                "sheet": {},
                "budget": 0
            }]
        }));
        assert!(page.state.is_ready());
        assert_eq!(page.builds[0].current.len(), 1);
        assert_eq!(page.builds[0].current[0].0, "belt");
    }

    #[test]
    fn a_mixed_valid_and_invalid_build_list_is_unavailable() {
        let page = GearPage::from_gear(&json!({
            "builds": [
                {"id": "b1", "name": "Main", "current": {}, "target": {}, "sheet": {}},
                {"name": "No id", "current": {}, "target": {}, "sheet": {}}
            ]
        }));
        assert!(matches!(page.state, PageState::Unavailable(_)));
        assert!(page.builds.is_empty());
    }

    #[test]
    fn missing_active_falls_back_to_the_first_build() {
        let page = GearPage::from_gear(&json!({
            "builds": [{
                "id": "b1", "name": "Main", "current": {}, "target": {},
                "sheet": {}, "budget": 0
            }]
        }));
        assert_eq!(page.active.as_deref(), Some("b1"));
    }

    #[test]
    fn slot_labels_cover_every_supported_slot() {
        for slot in SLOT_ORDER {
            assert_ne!(slot_label(slot), "Unknown slot");
        }
    }
}
