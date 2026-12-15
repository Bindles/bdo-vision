//! Read-only Home snapshot from the existing profile ledger and
//! `settings.json`.
//!
//! Every query opens the profile read-only and never creates a table, file or
//! reward. Missing ledgers, settings and insights schemas stay explicit in the
//! snapshot instead of becoming zeros or empty lists. Live Python reader health
//! is in memory only; this snapshot reports only persisted settings and saved
//! activity.

use crate::{Error, Result};
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use std::fs;
use std::path::Path;

pub const DAILY_GOAL_DEFAULT: i64 = 1000;
pub const DAILY_GOAL_MIN: i64 = 1;
pub const DAILY_GOAL_MAX: i64 = 100_000_000;
pub const MILESTONES: [i64; 5] = [100, 1_000, 10_000, 100_000, 1_000_000];
pub const RECENT_SESSION_LIMIT: usize = 5;

#[derive(Debug)]
struct Totals {
    lifetime_units: i64,
    today_units: i64,
    crafted: i64,
    rare: i64,
    events: i64,
}

impl Totals {
    fn value(&self) -> Value {
        json!({
            "lifetime_units": self.lifetime_units,
            "today_units": self.today_units,
            "crafted": self.crafted,
            "rare": self.rare,
            "events": self.events,
        })
    }
}

#[derive(Debug)]
struct Session {
    id: String,
    spot: String,
    observed_seconds: f64,
    units: i64,
}

impl Session {
    fn value(&self) -> Value {
        json!({
            "id": self.id,
            "spot": self.spot,
            "observed_seconds": self.observed_seconds,
            "units": self.units,
        })
    }
}

#[derive(Debug)]
struct SettingsReading {
    state: &'static str,
    note: Option<String>,
    daily_goal: Option<i64>,
    goal_source: &'static str,
    reader: Option<Value>,
}

#[derive(Debug)]
struct LedgerReading {
    state: &'static str,
    note: Option<String>,
    totals: Option<Totals>,
    sessions: Option<Vec<Session>>,
    sessions_note: Option<String>,
    latest_recorded_at: Option<String>,
    uncertain_observations: Option<i64>,
    capture_clock: Option<Value>,
}

/// Build one read-only Home snapshot for an explicit local date (`YYYY-MM-DD`).
/// `today` is a parameter so tests and fixtures do not depend on wall time.
pub fn snapshot(path: &Path, today: &str) -> Result<Value> {
    if !valid_today(today) {
        return Err(Error::invalid("today must be a YYYY-MM-DD date"));
    }
    let root = path.parent().unwrap_or_else(|| Path::new("."));
    let settings = read_settings(&root.join("settings.json"));
    let ledger = read_ledger(path, today)?;
    let milestones = ledger.totals.as_ref().map(|totals| {
        MILESTONES
            .iter()
            .map(|units| {
                json!({
                    "units": units,
                    "unlocked": totals.lifetime_units >= *units,
                })
            })
            .collect::<Vec<_>>()
    });
    let sessions = ledger
        .sessions
        .as_ref()
        .map(|rows| rows.iter().map(Session::value).collect::<Vec<_>>());
    let basis = match (ledger.state, settings.state) {
        ("missing", _) => "No profile ledger yet — totals and sessions are unknown.",
        ("partial", _) => "Ledger has no accepted loot table — totals are unknown.",
        (_, "invalid") => {
            "Totals loaded · settings.json is unreadable, so goal and reader health are unknown."
        }
        _ => "Read-only snapshot · accepted loot, saved sessions and reader settings.",
    };
    Ok(json!({
        "schema": 1,
        "today": today,
        "ledger_state": ledger.state,
        "ledger_note": ledger.note,
        "settings_state": settings.state,
        "settings_note": settings.note,
        "totals": ledger.totals.as_ref().map(Totals::value),
        "daily_goal": settings.daily_goal,
        "daily_goal_source": settings.goal_source,
        "milestones": milestones,
        "sessions": sessions,
        "sessions_note": ledger.sessions_note,
        "latest_recorded_at": ledger.latest_recorded_at,
        "uncertain_observations": ledger.uncertain_observations,
        "capture_clock": ledger.capture_clock,
        "reader": settings.reader,
        "basis": basis,
    }))
}

fn valid_today(today: &str) -> bool {
    let bytes = today.as_bytes();
    bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(index, byte)| matches!(index, 4 | 7) || byte.is_ascii_digit())
}

fn read_settings(path: &Path) -> SettingsReading {
    if !path.is_file() {
        return SettingsReading {
            state: "missing",
            note: Some(
                "No saved settings.json; the default daily goal is shown and saved reader health is unknown."
                    .to_owned(),
            ),
            daily_goal: Some(DAILY_GOAL_DEFAULT),
            goal_source: "default",
            reader: None,
        };
    }
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(_) => return invalid_settings(),
    };
    let value: Value = match serde_json::from_str(&text) {
        Ok(value) => value,
        Err(_) => return invalid_settings(),
    };
    let Some(object) = value.as_object() else {
        return invalid_settings();
    };
    let reader = Some(json!({
        "loot_enabled": bool_setting(object, "loot_enabled", false),
        "loot_feed": text_setting(object, "loot_feed", "Item Drop logs"),
        "record_loot": bool_setting(object, "record_loot", true),
        "share_crafting_loot": bool_setting(object, "share_crafting_loot", false),
        "craft_tracking": bool_setting(object, "craft_tracking", false),
        "track_rare": bool_setting(object, "track_rare", true),
        "lite_use": bool_setting(object, "lite_use", false),
        "detailed_craft_tracking": bool_setting(object, "detailed_craft_tracking", false),
        "loot_auto_align": bool_setting(object, "loot_auto_align", true),
        "loot_interval": interval_setting(object),
    }));
    let (daily_goal, goal_source, note) = match object.get("platform_preferences") {
        None => (
            Some(DAILY_GOAL_DEFAULT),
            "default",
            Some("No saved daily goal; showing the default of 1,000 units.".to_owned()),
        ),
        Some(Value::Object(preferences)) => match preferences.get("daily_goal") {
            None => (
                Some(DAILY_GOAL_DEFAULT),
                "default",
                Some("No saved daily goal; showing the default of 1,000 units.".to_owned()),
            ),
            Some(value) => match value.as_i64() {
                Some(goal) if (DAILY_GOAL_MIN..=DAILY_GOAL_MAX).contains(&goal) => {
                    (Some(goal), "saved", None)
                }
                _ => (
                    None,
                    "unknown",
                    Some(
                        "Saved daily goal is invalid; expected a whole number from 1 to 100,000,000."
                            .to_owned(),
                    ),
                ),
            },
        },
        Some(_) => (
            None,
            "unknown",
            Some("Saved platform_preferences is invalid; daily goal is unknown.".to_owned()),
        ),
    };
    SettingsReading {
        state: "saved",
        note,
        daily_goal,
        goal_source,
        reader,
    }
}

fn invalid_settings() -> SettingsReading {
    SettingsReading {
        state: "invalid",
        note: Some(
            "settings.json could not be read; daily goal and saved reader health are unknown."
                .to_owned(),
        ),
        daily_goal: None,
        goal_source: "unknown",
        reader: None,
    }
}

fn bool_setting(object: &serde_json::Map<String, Value>, key: &str, default: bool) -> Option<bool> {
    match object.get(key) {
        None => Some(default),
        Some(Value::Bool(value)) => Some(*value),
        Some(_) => None,
    }
}

fn text_setting(
    object: &serde_json::Map<String, Value>,
    key: &str,
    default: &str,
) -> Option<String> {
    match object.get(key) {
        None => Some(default.to_owned()),
        Some(Value::String(value)) => {
            let trimmed = value.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        }
        Some(_) => None,
    }
}

fn interval_setting(object: &serde_json::Map<String, Value>) -> Option<f64> {
    let value = match object.get("loot_interval") {
        None => return Some(2.0),
        Some(Value::Number(number)) => number.as_f64(),
        Some(Value::String(text)) => text.trim().parse::<f64>().ok(),
        Some(_) => None,
    }?;
    value.is_finite().then(|| value.clamp(0.5, 30.0))
}

fn read_ledger(path: &Path, today: &str) -> Result<LedgerReading> {
    if !path.is_file() {
        return Ok(LedgerReading {
            state: "missing",
            note: Some(
                "No profile ledger yet; totals, recent sessions and activity are unknown."
                    .to_owned(),
            ),
            totals: None,
            sessions: None,
            sessions_note: Some("No profile ledger yet.".to_owned()),
            latest_recorded_at: None,
            uncertain_observations: None,
            capture_clock: None,
        });
    }
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|error| Error::unavailable(format!("profile ledger is unavailable: {error}")))?;
    db.busy_timeout(std::time::Duration::from_secs(3))?;
    let loot_exists = table_exists(&db, "loot")?;
    let loot_ready =
        loot_exists && has_columns(&db, "loot", &["id", "recorded_at", "quantity", "kind"])?;
    let totals = if loot_ready {
        Some(read_totals(&db, today)?)
    } else {
        None
    };
    let latest_recorded_at = if loot_ready {
        db.query_row("SELECT MAX(recorded_at) FROM loot", [], |row| {
            row.get::<_, Option<String>>(0)
        })?
        .map(|at| at.trim().to_owned())
        .filter(|at| !at.is_empty())
    } else {
        None
    };
    let uncertain_observations = if table_exists(&db, "uncertain_observations")? {
        Some(
            db.query_row("SELECT COUNT(*) FROM uncertain_observations", [], |row| {
                row.get::<_, i64>(0)
            })?,
        )
    } else {
        None
    };
    let capture_clock = if table_exists(&db, "capture_clock")?
        && has_columns(&db, "capture_clock", &["id", "observed", "paused"])?
    {
        let row = db
            .query_row(
                "SELECT observed,paused FROM capture_clock WHERE id=1",
                [],
                |row| Ok((row.get::<_, Option<f64>>(0)?, row.get::<_, Option<f64>>(1)?)),
            )
            .ok();
        row.and_then(|(observed, paused)| {
            let observed = observed.filter(|value| value.is_finite() && *value >= 0.0)?;
            let paused = paused.filter(|value| value.is_finite() && *value >= 0.0)?;
            Some(json!({
                "observed_seconds": observed,
                "paused_seconds": paused,
            }))
        })
    } else {
        None
    };
    let (sessions, sessions_note) = read_sessions(&db)?;
    let (state, note) = if loot_ready {
        ("ready", None)
    } else {
        (
            "partial",
            Some(
                "The ledger has no complete accepted loot table; totals and latest activity are unknown."
                    .to_owned(),
            ),
        )
    };
    Ok(LedgerReading {
        state,
        note,
        totals,
        sessions,
        sessions_note,
        latest_recorded_at,
        uncertain_observations,
        capture_clock,
    })
}

fn read_totals(db: &Connection, today: &str) -> Result<Totals> {
    let automatic = table_exists(db, "auto_craft_members")?;
    let craft_kind = if automatic {
        "(kind IN ('Crafted','Rare craft') OR id IN (SELECT loot_id FROM auto_craft_members))"
    } else {
        "kind IN ('Crafted','Rare craft')"
    };
    let sql = format!(
        "SELECT COALESCE(SUM(quantity),0),
         COALESCE(SUM(CASE WHEN substr(recorded_at,1,10)=? THEN quantity ELSE 0 END),0),
         COALESCE(SUM(CASE WHEN substr(recorded_at,1,10)=? AND {craft_kind} THEN quantity ELSE 0 END),0),
         COALESCE(SUM(CASE WHEN substr(recorded_at,1,10)=? AND kind IN ('Rare drop','Rare craft') THEN quantity ELSE 0 END),0),
         COUNT(CASE WHEN substr(recorded_at,1,10)=? THEN 1 END)
         FROM loot"
    );
    let totals = db.query_row(&sql, [today, today, today, today], |row| {
        Ok(Totals {
            lifetime_units: row.get(0)?,
            today_units: row.get(1)?,
            crafted: row.get(2)?,
            rare: row.get(3)?,
            events: row.get(4)?,
        })
    })?;
    Ok(totals)
}

/// `None` means the insights schema is absent, so the view can say sessions
/// are unavailable instead of claiming there are no sessions. `Some(empty)`
/// means the schema exists and has no qualifying session.
fn read_sessions(db: &Connection) -> Result<(Option<Vec<Session>>, Option<String>)> {
    let missing_note =
        "Insights schema is not present in this ledger; recent sessions are unavailable.";
    if !table_exists(db, "insight_sessions")?
        || !table_exists(db, "insight_members")?
        || !table_exists(db, "loot")?
        || !has_columns(
            db,
            "insight_sessions",
            &["id", "created_at", "active_seconds", "label", "activity"],
        )?
        || !has_columns(db, "insight_members", &["session", "loot_id"])?
        || !has_columns(db, "loot", &["id", "quantity"])?
    {
        return Ok((None, Some(missing_note.to_owned())));
    }
    let grind_details = table_exists(db, "grind_details")?
        && has_columns(db, "grind_details", &["session", "spot"])?;
    let join = if grind_details {
        "LEFT JOIN grind_details d ON d.session=s.id"
    } else {
        ""
    };
    let spot = if grind_details {
        "COALESCE(CAST(d.spot AS TEXT), CAST(s.label AS TEXT), '')"
    } else {
        "COALESCE(CAST(s.label AS TEXT), '')"
    };
    let sql = format!(
        "SELECT CAST(s.id AS TEXT),
                COALESCE(CAST(s.active_seconds AS REAL), 0.0),
                {spot} AS spot,
                CAST(COALESCE(SUM(l.quantity),0) AS INTEGER) AS units
         FROM insight_sessions s
         {join}
         LEFT JOIN insight_members m ON m.session=s.id
         LEFT JOIN loot l ON l.id=m.loot_id
         WHERE s.activity IN ('Grinding','Treasure hunt')
         GROUP BY s.id
         ORDER BY s.created_at DESC
         LIMIT ?"
    );
    let mut statement = db.prepare(&sql)?;
    let rows = statement
        .query_map([RECENT_SESSION_LIMIT as i64], |row| {
            Ok(Session {
                id: row.get(0)?,
                observed_seconds: row.get(1)?,
                spot: row.get(2)?,
                units: row.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok((Some(rows), None))
}

fn table_exists(db: &Connection, name: &str) -> Result<bool> {
    db.query_row(
        "SELECT 1 FROM sqlite_master WHERE type='table' AND name=?",
        [name],
        |_| Ok(()),
    )
    .map(|()| true)
    .or_else(|error| match error {
        rusqlite::Error::QueryReturnedNoRows => Ok(false),
        other => Err(Error::Sqlite(other)),
    })
}

fn has_columns(db: &Connection, table: &str, columns: &[&str]) -> Result<bool> {
    let mut statement = db.prepare(&format!("PRAGMA table_info({table})"))?;
    let names = statement
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(columns
        .iter()
        .all(|column| names.iter().any(|name| name == column)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    fn seed_loot(path: &Path) {
        let db = Connection::open(path).unwrap();
        db.execute_batch(
            "CREATE TABLE loot (id INTEGER PRIMARY KEY, recorded_at TEXT NOT NULL, item TEXT NOT NULL, quantity INTEGER NOT NULL, source TEXT NOT NULL, session TEXT NOT NULL, kind TEXT NOT NULL);
             CREATE TABLE auto_craft_members (loot_id INTEGER PRIMARY KEY);
             CREATE TABLE uncertain_observations (item TEXT NOT NULL, quantity INTEGER NOT NULL, feed TEXT NOT NULL, first_seen REAL NOT NULL, last_seen REAL NOT NULL, sightings INTEGER NOT NULL, PRIMARY KEY(item,quantity,feed));
             CREATE TABLE capture_clock (id INTEGER PRIMARY KEY CHECK(id=1), history_id TEXT NOT NULL, observed REAL NOT NULL, paused REAL NOT NULL);
             INSERT INTO loot VALUES (1,'2026-11-01T10:00:00+00:00','Elixir',4,'OCR','s','Crafted');
             INSERT INTO loot VALUES (2,'2026-11-01T10:00:01+00:00','Rare',1,'OCR','s','Rare craft');
             INSERT INTO loot VALUES (3,'2026-10-31T10:00:00+00:00','Loot',100,'OCR','s','Drop');
             INSERT INTO loot VALUES (4,'2026-11-01T11:00:00+00:00','Linked Craft',2,'OCR','s','Drop');
             INSERT INTO auto_craft_members VALUES (4);
             INSERT INTO uncertain_observations VALUES ('Maybe',1,'item-log',1,2,3);
             INSERT INTO uncertain_observations VALUES ('Maybe',2,'rare-log',1,2,1);
             INSERT INTO capture_clock VALUES (1,'history',3600,120);",
        )
        .unwrap();
    }

    fn seed_sessions(path: &Path) {
        let db = Connection::open(path).unwrap();
        db.execute_batch(
            "CREATE TABLE insight_sessions (id TEXT PRIMARY KEY, created_at REAL NOT NULL, active_seconds REAL NOT NULL, label TEXT NOT NULL DEFAULT '', activity TEXT NOT NULL DEFAULT 'Other', ended_at REAL);
             CREATE TABLE insight_members (session TEXT NOT NULL, loot_id INTEGER NOT NULL, PRIMARY KEY(session,loot_id));
             CREATE TABLE grind_details (session TEXT PRIMARY KEY, spot TEXT NOT NULL, goal INTEGER NOT NULL);
             INSERT INTO insight_sessions VALUES ('live',100,10,'Live run','Grinding',NULL);
             INSERT INTO insight_sessions VALUES ('done',200,30,'Done run','Treasure hunt',400);
             INSERT INTO insight_sessions VALUES ('craft',300,50,'Craft run','Crafting',500);
             INSERT INTO insight_sessions VALUES ('old',50,60,'Old run','Grinding',60);
             INSERT INTO insight_sessions VALUES ('older',40,70,'Older run','Grinding',70);
             INSERT INTO insight_sessions VALUES ('oldest',30,80,'Oldest run','Grinding',80);
             INSERT INTO insight_sessions VALUES ('spare',20,90,'Spare run','Grinding',90);
             INSERT INTO insight_members VALUES ('live',1);
             INSERT INTO insight_members VALUES ('done',2);
             INSERT INTO insight_members VALUES ('done',3);
             INSERT INTO insight_members VALUES ('craft',4);
             INSERT INTO insight_members VALUES ('oldest',1);
             INSERT INTO grind_details VALUES ('live','Gyfin','20');
             INSERT INTO grind_details VALUES ('done','Crypt','20');",
        )
        .unwrap();
    }

    #[test]
    fn snapshot_matches_python_totals_and_keeps_missing_rewards_read_only() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("loot-history.sqlite3");
        seed_loot(&path);
        seed_sessions(&path);
        fs::write(
            folder.path().join("settings.json"),
            json!({
                "loot_enabled": true,
                "loot_feed": "Text feed",
                "record_loot": true,
                "share_crafting_loot": false,
                "craft_tracking": true,
                "track_rare": false,
                "lite_use": false,
                "detailed_craft_tracking": false,
                "loot_auto_align": false,
                "loot_interval": 2.5,
                "platform_preferences": {"daily_goal": 500}
            })
            .to_string(),
        )
        .unwrap();
        let value = snapshot(&path, "2026-11-01").unwrap();
        assert_eq!(value["schema"], json!(1));
        assert_eq!(value["ledger_state"], json!("ready"));
        assert_eq!(value["settings_state"], json!("saved"));
        assert_eq!(
            value["totals"],
            json!({
                "lifetime_units": 107,
                "today_units": 7,
                "crafted": 7,
                "rare": 1,
                "events": 3
            })
        );
        assert_eq!(value["daily_goal"], json!(500));
        assert_eq!(value["daily_goal_source"], json!("saved"));
        assert_eq!(value["milestones"][0]["units"], json!(100));
        assert_eq!(value["milestones"][0]["unlocked"], json!(true));
        assert_eq!(value["milestones"][1]["unlocked"], json!(false));
        let sessions = value["sessions"].as_array().unwrap();
        assert_eq!(sessions.len(), 5);
        assert_eq!(sessions[0]["id"], json!("done"));
        assert_eq!(sessions[0]["spot"], json!("Crypt"));
        assert_eq!(sessions[0]["observed_seconds"], json!(30.0));
        assert_eq!(sessions[0]["units"], json!(101));
        assert_eq!(sessions[1]["id"], json!("live"));
        assert!(
            sessions
                .iter()
                .all(|session| session["id"] != json!("craft")),
            "non-grind activities are excluded"
        );
        assert!(
            sessions
                .iter()
                .all(|session| session["id"] != json!("spare"))
        );
        assert_eq!(
            value["latest_recorded_at"],
            json!("2026-11-01T11:00:00+00:00")
        );
        assert_eq!(value["uncertain_observations"], json!(2));
        assert_eq!(
            value["capture_clock"],
            json!({"observed_seconds": 3600.0, "paused_seconds": 120.0})
        );
        assert_eq!(value["reader"]["loot_enabled"], json!(true));
        assert_eq!(value["reader"]["loot_feed"], json!("Text feed"));
        assert_eq!(value["reader"]["record_loot"], json!(true));
        assert_eq!(value["reader"]["share_crafting_loot"], json!(false));
        assert_eq!(value["reader"]["craft_tracking"], json!(true));
        assert_eq!(value["reader"]["track_rare"], json!(false));
        assert_eq!(value["reader"]["loot_auto_align"], json!(false));
        assert_eq!(value["reader"]["loot_interval"], json!(2.5));
        let db = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        assert!(
            db.query_row(
                "SELECT 1 FROM sqlite_master WHERE type='table' AND name='platform_achievements'",
                [],
                |_| Ok(())
            )
            .is_err(),
            "a Home snapshot must not create the reward table"
        );
    }

    #[test]
    fn missing_ledger_and_settings_are_explicit_without_creating_files() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("loot-history.sqlite3");
        let value = snapshot(&path, "2026-11-01").unwrap();
        assert_eq!(value["ledger_state"], json!("missing"));
        assert!(value["ledger_note"].as_str().is_some());
        assert!(value["totals"].is_null());
        assert!(value["sessions"].is_null());
        assert!(value["sessions_note"].as_str().is_some());
        assert!(value["latest_recorded_at"].is_null());
        assert!(value["uncertain_observations"].is_null());
        assert!(value["capture_clock"].is_null());
        assert_eq!(value["settings_state"], json!("missing"));
        assert!(value["settings_note"].as_str().is_some());
        assert!(value["reader"].is_null());
        assert_eq!(value["daily_goal"], json!(1000));
        assert_eq!(value["daily_goal_source"], json!("default"));
        assert!(value["milestones"].is_null());
        assert!(!path.exists());
        assert!(!folder.path().join("settings.json").exists());
    }

    #[test]
    fn invalid_settings_and_a_missing_insights_schema_stay_explicit() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("loot-history.sqlite3");
        {
            let db = Connection::open(&path).unwrap();
            db.execute_batch(
                "CREATE TABLE loot (id INTEGER PRIMARY KEY, recorded_at TEXT NOT NULL, item TEXT NOT NULL, quantity INTEGER NOT NULL, source TEXT NOT NULL, session TEXT NOT NULL, kind TEXT NOT NULL);
                 INSERT INTO loot VALUES (1,'2026-11-01T10:00:00+00:00','Loot',2,'OCR','s','Drop');",
            )
            .unwrap();
        }
        fs::write(folder.path().join("settings.json"), "{not json").unwrap();
        let value = snapshot(&path, "2026-11-01").unwrap();
        assert_eq!(value["ledger_state"], json!("ready"));
        assert_eq!(value["settings_state"], json!("invalid"));
        assert!(value["reader"].is_null());
        assert!(value["daily_goal"].is_null());
        assert_eq!(value["daily_goal_source"], json!("unknown"));
        assert!(value["sessions"].is_null());
        assert!(value["sessions_note"].as_str().is_some());
        assert!(value["uncertain_observations"].is_null());
        assert!(value["capture_clock"].is_null());
        assert_eq!(value["totals"]["lifetime_units"], json!(2));
    }

    #[test]
    fn a_partial_ledger_and_invalid_goal_are_not_shown_as_zero() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("loot-history.sqlite3");
        Connection::open(&path)
            .unwrap()
            .execute_batch("CREATE TABLE unrelated (id INTEGER PRIMARY KEY);")
            .unwrap();
        let value = snapshot(&path, "2026-11-01").unwrap();
        assert_eq!(value["ledger_state"], json!("partial"));
        assert!(value["ledger_note"].as_str().is_some());
        assert!(value["totals"].is_null());
        assert!(value["milestones"].is_null());
        assert!(value["latest_recorded_at"].is_null());

        fs::write(
            folder.path().join("settings.json"),
            json!({"platform_preferences": {"daily_goal": 0}}).to_string(),
        )
        .unwrap();
        let value = snapshot(&path, "2026-11-01").unwrap();
        assert_eq!(value["settings_state"], json!("saved"));
        assert!(value["daily_goal"].is_null());
        assert_eq!(value["daily_goal_source"], json!("unknown"));
        assert!(value["settings_note"].as_str().is_some());
    }

    #[test]
    fn recent_sessions_keep_order_limit_and_live_time() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("loot-history.sqlite3");
        seed_loot(&path);
        seed_sessions(&path);
        let value = snapshot(&path, "2026-11-01").unwrap();
        let sessions = value["sessions"].as_array().unwrap();
        assert_eq!(sessions.len(), 5);
        let ids: Vec<&str> = sessions
            .iter()
            .map(|session| session["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, vec!["done", "live", "old", "older", "oldest"]);
        let live = &sessions[1];
        assert_eq!(live["spot"], json!("Gyfin"));
        assert_eq!(live["observed_seconds"], json!(10.0));
        assert_eq!(live["units"], json!(4));
        let done = &sessions[0];
        assert_eq!(done["units"], json!(101));
        assert_eq!(sessions[2]["spot"], json!("Old run"));
        assert_eq!(sessions[4]["spot"], json!("Oldest run"));
        assert!(!ids.contains(&"spare"));
        assert!(!ids.contains(&"craft"));
    }

    #[test]
    fn invalid_dates_are_rejected_and_a_corrupt_ledger_is_unavailable() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("loot-history.sqlite3");
        assert!(matches!(
            snapshot(&path, "2026-11-1"),
            Err(Error::Invalid(_))
        ));
        fs::write(&path, "not a database").unwrap();
        assert!(snapshot(&path, "2026-11-01").is_err());
    }
}
