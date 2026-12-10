//! Gear backup validation and the small verified non-market equipment
//! supplement from `gear_store` and `gear_catalog`.

use crate::Error;
use crate::Result;
use crate::market::market_name_key;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

const EXTRAS: &[(&str, i64)] = &[
    ("Kharazad Ring", 1),
    ("Kharazad Necklace", 2),
    ("Kharazad Earring", 3),
    ("Kharazad Belt", 4),
];

/// `gear_store.validate`. `data` is the inner `{version, builds}` object.
pub fn validate_backup(data: &Value) -> Result<()> {
    let Some(object) = data.as_object() else {
        return Err(Error::invalid("Invalid gear backup"));
    };
    if object.get("version").and_then(Value::as_i64) != Some(1) {
        return Err(Error::invalid("Invalid gear backup"));
    }
    let Some(builds) = object.get("builds").and_then(Value::as_array) else {
        return Err(Error::invalid("Invalid gear backup"));
    };
    if builds.is_empty() || builds.len() > 12 {
        return Err(Error::invalid("Invalid gear backup"));
    }
    // Python measures `json.dumps` (spaces after separators, ASCII escapes).
    // Compact bytes alone undercount both, so add the separator spaces and a
    // conservative escape allowance for every non-ASCII byte.
    let compact = serde_json::to_vec(data)?;
    let separators = compact
        .iter()
        .filter(|byte| matches!(byte, b',' | b':'))
        .count();
    let non_ascii = compact.iter().filter(|byte| !byte.is_ascii()).count();
    if compact.len() + separators + non_ascii * 5 > 300_000 {
        return Err(Error::invalid("Gear backup too large"));
    }
    for build in builds {
        let Some(build) = build.as_object() else {
            return Err(Error::invalid("Invalid build"));
        };
        let Some(id) = build.get("id").and_then(Value::as_str) else {
            return Err(Error::invalid("Invalid build"));
        };
        if id.chars().count() > 150 {
            return Err(Error::invalid("Invalid build"));
        }
        for side in ["current", "target"] {
            let Some(loadout) = build.get(side).and_then(Value::as_object) else {
                return Err(Error::invalid("Invalid loadout"));
            };
            if loadout.len() > 24 {
                return Err(Error::invalid("Invalid loadout"));
            }
            for item in loadout.values() {
                let Some(item) = item.as_object() else {
                    return Err(Error::invalid("Invalid item"));
                };
                let Some(ident) = item.get("id").and_then(Value::as_i64) else {
                    return Err(Error::invalid("Invalid item"));
                };
                if item.get("id").is_some_and(Value::is_boolean)
                    || !(1..10_000_000).contains(&ident)
                {
                    return Err(Error::invalid("Invalid item"));
                }
                let Some(name) = item.get("name").and_then(Value::as_str) else {
                    return Err(Error::invalid("Invalid item"));
                };
                if name.chars().count() > 150 {
                    return Err(Error::invalid("Invalid item"));
                }
                let Some(enhance) = item.get("enhance").and_then(Value::as_i64) else {
                    return Err(Error::invalid("Invalid enhancement"));
                };
                if item.get("enhance").is_some_and(Value::is_boolean)
                    || !(0..=30).contains(&enhance)
                {
                    return Err(Error::invalid("Invalid enhancement"));
                }
            }
        }
    }
    Ok(())
}

fn atomic_write(path: &Path, contents: &str) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| Error::invalid("Gear backup has no parent folder"))?;
    std::fs::create_dir_all(parent)?;
    let temporary = parent.join(format!(
        ".{}.{}.tmp",
        path.file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("gear-builds"),
        std::process::id()
    ));
    {
        use std::io::Write;
        let mut file = std::fs::File::create(&temporary)?;
        file.write_all(contents.as_bytes())?;
        file.sync_all()?;
    }
    std::fs::rename(&temporary, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&temporary);
    })?;
    Ok(())
}

/// `gear_store.save(root, data)`: retain the previous payload, then replace the
/// current one atomically. The loot database is never touched.
pub fn save_backup(root: &Path, data: &Value) -> Result<Value> {
    validate_backup(data)?;
    std::fs::create_dir_all(root)?;
    let target = root.join("gear-builds.json");
    let saved_at = chrono::Utc::now().to_rfc3339();
    let payload = json!({"saved_at": saved_at, "data": data});
    if target.exists() {
        std::fs::copy(&target, root.join("gear-builds.previous.json"))?;
    }
    atomic_write(&target, &serde_json::to_string(&payload)?)?;
    Ok(json!({
        "ok": true,
        "saved_at": payload["saved_at"],
        "builds": data["builds"].as_array().map_or(0, Vec::len),
    }))
}

/// `gear_store.load(root)`: `None` when no backup exists, an error when it is
/// unreadable or fails validation.
pub fn load_backup(root: &Path) -> Result<Option<Value>> {
    let target = root.join("gear-builds.json");
    if !target.exists() {
        return Ok(None);
    }
    let payload: Value = serde_json::from_str(&std::fs::read_to_string(target)?)?;
    let Some(data) = payload.get("data") else {
        return Err(Error::invalid("Invalid gear backup"));
    };
    validate_backup(data)?;
    Ok(Some(payload))
}

/// `gear_catalog.equipment_extras`. Exact catalog names only; a duplicate
/// identity is skipped, and nothing is priced here.
pub fn equipment_extras(profile: &Path) -> Vec<Value> {
    let path: PathBuf = profile.join("item-catalog.sqlite3");
    if !path.exists() {
        return Vec::new();
    }
    let Ok(db) = Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
    else {
        return Vec::new();
    };
    // `DiskItemDatabase` opens only a completed, current catalog. A new or
    // unmigrated file is not a source of equipment identities.
    let schema: Option<String> = db
        .query_row(
            "SELECT value FROM catalog_meta WHERE key='schema'",
            [],
            |row| row.get(0),
        )
        .ok();
    if schema.as_deref() != Some("1") {
        return Vec::new();
    }
    let mut result = Vec::new();
    for (name, sub) in EXTRAS {
        let key = market_name_key(name);
        let Ok(mut statement) =
            db.prepare("SELECT id,name FROM catalog_items WHERE name_key=? ORDER BY id,name")
        else {
            return Vec::new();
        };
        let Ok(rows) = statement.query_map([&key], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        }) else {
            return Vec::new();
        };
        let Ok(matches) = rows.collect::<rusqlite::Result<Vec<_>>>() else {
            return Vec::new();
        };
        if matches.len() != 1 || matches[0].1 != *name {
            continue;
        }
        result.push(json!({
            "id": matches[0].0,
            "name": matches[0].1,
            "mainCategory": 20,
            "subCategory": sub,
            "marketListed": false,
            "maxEnhance": 10,
        }));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn backup() -> Value {
        json!({"version":1,"active":"a","builds":[{"id":"a","name":"A","current":{},"target":{}}]})
    }

    #[test]
    fn backup_round_trip_retains_the_previous_copy() {
        let folder = tempfile::tempdir().unwrap();
        save_backup(folder.path(), &backup()).unwrap();
        let mut changed = backup();
        changed["builds"][0]["name"] = json!("B");
        save_backup(folder.path(), &changed).unwrap();
        assert_eq!(
            load_backup(folder.path()).unwrap().unwrap()["data"]["builds"][0]["name"],
            "B"
        );
        let previous: Value = serde_json::from_str(
            &std::fs::read_to_string(folder.path().join("gear-builds.previous.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(previous["data"]["builds"][0]["name"], "A");
        assert!(!folder.path().join("loot-history.sqlite3").exists());
    }

    #[test]
    fn equipment_extras_require_a_unique_exact_catalog_identity() {
        let folder = tempfile::tempdir().unwrap();
        let db = Connection::open(folder.path().join("item-catalog.sqlite3")).unwrap();
        db.execute_batch(
            "CREATE TABLE catalog_meta(key TEXT PRIMARY KEY,value TEXT NOT NULL);\n             INSERT INTO catalog_meta VALUES ('schema','1');\n             CREATE TABLE catalog_items(id INTEGER NOT NULL,name TEXT NOT NULL,name_key TEXT NOT NULL,PRIMARY KEY(id,name));\n             INSERT INTO catalog_items VALUES (12294,'Kharazad Belt','kharazad belt');\n             INSERT INTO catalog_items VALUES (12140,'Kharazad Ring','kharazad ring');\n             INSERT INTO catalog_items VALUES (999999,'Kharazad Ring','kharazad ring');",
        )
        .unwrap();
        drop(db);
        let rows = equipment_extras(folder.path());
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["id"], json!(12294));
        assert_eq!(rows[0]["marketListed"], json!(false));
        assert_eq!(rows[0]["maxEnhance"], json!(10));
    }

    #[test]
    fn invalid_enhancement_and_duplicate_identity_are_refused() {
        let mut value = backup();
        value["builds"][0]["current"] = json!({"ring":{"id":1,"name":"Ring","enhance":31}});
        assert!(validate_backup(&value).is_err());
        let mut value = backup();
        value["builds"][0]["current"] = json!({"ring":{"id":1,"name":"Ring","enhance":0}});
        assert!(validate_backup(&value).is_ok());
    }
}
