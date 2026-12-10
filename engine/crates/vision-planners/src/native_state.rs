//! The native planner's imported browser snapshot.
//!
//! `vision import-state` writes one bounded, atomic `planner-state.json` into
//! the profile folder. It is presentation state only: this module never opens
//! the ledger, creates a quote, or contacts the network. A missing file is
//! `None`, and an unreadable or newer file is an error, never an empty state.

use crate::browser_state::ImportedState;
use crate::{Error, Result};
use serde_json::{Value, json};
use std::io::Write as _;
use std::path::{Path, PathBuf};

pub const FILE_NAME: &str = "planner-state.json";
pub const SCHEMA: i64 = 1;
pub const MAX_BYTES: usize = 1_048_576;

pub fn path(root: &Path) -> PathBuf {
    root.join(FILE_NAME)
}

/// Save one sanitized browser import. An import that accepted no key is
/// refused so a blank file can never look like a successful export.
pub fn save(root: &Path, imported: &ImportedState) -> Result<Value> {
    if imported.accepted_keys().is_empty() {
        return Err(Error::invalid(
            "the export contained no usable planner state",
        ));
    }
    let payload = json!({
        "schema": SCHEMA,
        "imported_at": chrono::Utc::now().to_rfc3339(),
        "accepted": imported.accepted_keys(),
        "gear": imported.gear_imported.then(|| imported.gear.clone()),
        "workflow": imported.workflow,
        "craft_studio": imported.craft_studio.clone().map(Value::Object),
        "roadmap": imported.roadmap.clone().map(Value::Object),
        "simulator": imported.simulator.clone().map(Value::Object),
        "cp_plan": imported.cp_plan.clone().map(Value::Object),
    });
    let text = serde_json::to_string_pretty(&payload)?;
    if text.len() > MAX_BYTES {
        return Err(Error::invalid(format!(
            "planner state is larger than {MAX_BYTES} bytes"
        )));
    }
    std::fs::create_dir_all(root)?;
    atomic_write(&path(root), &text)?;
    Ok(payload)
}

/// Read the snapshot back for a native view. A missing file is `None`.
pub fn load(root: &Path) -> Result<Option<Value>> {
    let target = path(root);
    if !target.exists() {
        return Ok(None);
    }
    let bytes = std::fs::metadata(&target)?.len();
    if bytes > MAX_BYTES as u64 {
        return Err(Error::invalid(format!(
            "planner state is larger than {MAX_BYTES} bytes"
        )));
    }
    let text = std::fs::read_to_string(target)?;
    let value: Value = serde_json::from_str(&text)?;
    if value.get("schema").and_then(Value::as_i64) != Some(SCHEMA) {
        return Err(Error::invalid(
            "planner state has an unknown schema; import it again",
        ));
    }
    Ok(Some(value))
}

fn atomic_write(target: &Path, contents: &str) -> Result<()> {
    let parent = target
        .parent()
        .ok_or_else(|| Error::invalid("planner state has no parent folder"))?;
    let temporary = parent.join(format!(".{FILE_NAME}.{}.tmp", std::process::id()));
    let result = (|| {
        let mut file = std::fs::File::create(&temporary)?;
        file.write_all(contents.as_bytes())?;
        file.sync_all()?;
        std::fs::rename(&temporary, target)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser_state::{
        CP_PLAN_KEY, CRAFT_STUDIO_KEY, CRAFT_WORKFLOW_KEY, GEAR_KEY, ROADMAP_KEY, import_storage,
    };
    use serde_json::Map;

    fn imported() -> ImportedState {
        let mut entries = Map::new();
        entries.insert(
            GEAR_KEY.to_owned(),
            json!({
                "version": 1,
                "active": "b1",
                "builds": [{
                    "id": "b1", "name": "Main", "character": "",
                    "current": {}, "target": {}, "sheet": {}, "budget": 0,
                }],
            }),
        );
        entries.insert(CRAFT_STUDIO_KEY.to_owned(), json!({"variants": {"1": 2}}));
        entries.insert(ROADMAP_KEY.to_owned(), json!({"goals": {"x": 1}}));
        entries.insert(
            CRAFT_WORKFLOW_KEY.to_owned(),
            Value::String("timers".to_owned()),
        );
        entries.insert(CP_PLAN_KEY.to_owned(), json!({"counts": {"catalyst": 5}}));
        import_storage(&entries)
    }

    #[test]
    fn a_import_round_trips_without_creating_a_ledger() {
        let folder = tempfile::tempdir().unwrap();
        let payload = save(folder.path(), &imported()).unwrap();
        assert_eq!(payload["schema"], json!(SCHEMA));
        assert_eq!(
            payload["accepted"],
            json!([
                GEAR_KEY,
                CRAFT_STUDIO_KEY,
                ROADMAP_KEY,
                CRAFT_WORKFLOW_KEY,
                CP_PLAN_KEY
            ])
        );
        let loaded = load(folder.path()).unwrap().unwrap();
        assert_eq!(loaded["gear"]["builds"][0]["id"], json!("b1"));
        assert_eq!(loaded["roadmap"]["goals"]["x"], json!(1));
        assert_eq!(loaded["cp_plan"]["counts"]["catalyst"], json!(5));
        assert!(!folder.path().join("loot-history.sqlite3").exists());
        assert!(std::fs::read_dir(folder.path()).unwrap().all(|entry| {
            !entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .ends_with(".tmp")
        }));
    }

    #[test]
    fn a_second_import_replaces_the_file() {
        let folder = tempfile::tempdir().unwrap();
        save(folder.path(), &imported()).unwrap();
        let mut entries = Map::new();
        entries.insert(CP_PLAN_KEY.to_owned(), json!({"counts": {"leaf": 9}}));
        save(folder.path(), &import_storage(&entries)).unwrap();
        let loaded = load(folder.path()).unwrap().unwrap();
        assert_eq!(loaded["accepted"], json!([CP_PLAN_KEY]));
        assert!(loaded["gear"].is_null());
        assert_eq!(loaded["cp_plan"]["counts"]["leaf"], json!(9));
    }

    #[test]
    fn an_empty_import_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        let empty = import_storage(&Map::new());
        assert!(matches!(
            save(folder.path(), &empty),
            Err(Error::Invalid(_))
        ));
        assert!(!path(folder.path()).exists());
    }

    #[test]
    fn a_oversized_import_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        let mut entries = Map::new();
        entries.insert(
            CRAFT_STUDIO_KEY.to_owned(),
            json!({"huge": "x".repeat(MAX_BYTES)}),
        );
        assert!(matches!(
            save(folder.path(), &import_storage(&entries)),
            Err(Error::Invalid(_))
        ));
        assert!(!path(folder.path()).exists());
    }

    #[test]
    fn missing_is_none_and_a_future_schema_is_an_error() {
        let folder = tempfile::tempdir().unwrap();
        assert!(load(folder.path()).unwrap().is_none());
        std::fs::write(path(folder.path()), r#"{"schema":2}"#).unwrap();
        assert!(matches!(load(folder.path()), Err(Error::Invalid(_))));
    }
}
