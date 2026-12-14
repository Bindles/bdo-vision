//! Read-only profile projections shared by native surfaces.
//!
//! These functions open the existing ledger and quote cache read-only. A
//! missing ledger or an unreadable cache is unavailable; they never create a
//! file, table or price. The projection itself still comes from the pure
//! planner rules, so the native view and the bridge route cannot disagree.

use crate::big_drops::{self, JournalRow, SessionRow};
use crate::price_book::PriceBook;
use crate::{Error, Result};
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};
use vision_store::Store;

/// Build the accepted Big Drops journal from one profile path.
///
/// `rows` stays newest first, as the ledger returns it. Observed time and the
/// linked session come only from an existing `big_drop_moments` row. An absent
/// quote table leaves catalog treasures meaningful; a cache that exists and
/// cannot be read fails instead of presenting a partial market.
pub fn big_drops_journal(path: &Path) -> Result<Value> {
    let (rows, quotes) = history(path)?;
    Ok(big_drops::journal(&rows, &quotes))
}

/// Group accepted loot by exact item for the Fairy desk. A missing ledger is
/// `None`, so the caller can show the catalog and say that no history exists;
/// an existing ledger without a `loot` table is an empty observation set. This
/// query never creates a table and never changes a row.
pub fn treasure_totals(path: &Path) -> Result<Option<Vec<(String, i64)>>> {
    if !path.is_file() {
        return Ok(None);
    }
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.busy_timeout(std::time::Duration::from_secs(3))?;
    if !table_exists(&db, "loot")? {
        return Ok(Some(Vec::new()));
    }
    let mut statement =
        db.prepare("SELECT item,COALESCE(SUM(quantity),0) FROM loot GROUP BY item ORDER BY item")?;
    let rows = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(Some(rows))
}

/// Read the accepted rows and the active cached quote set. A missing cache
/// table is an empty quote set; a present cache that cannot be read is an
/// error, so a partial market never looks complete.
fn history(path: &Path) -> Result<(Vec<JournalRow>, BTreeMap<String, Value>)> {
    let observations = Store::open_read_only(path)
        .and_then(|store| store.loot_observations())
        .map_err(|error| Error::unavailable(format!("profile history is unavailable: {error}")))?;
    let quotes = PriceBook::open_readonly(path).and_then(|book| book.all(None))?;
    let rows = observations
        .into_iter()
        .map(|observation| JournalRow {
            id: observation.row.id,
            at: observation.row.recorded_at,
            item: observation.row.item,
            quantity: observation.row.quantity,
            kind: observation.row.kind,
            session_id: observation.session_id,
            observed_seconds: observation.observed_seconds,
        })
        .collect();
    Ok((rows, quotes))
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
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(columns
        .iter()
        .all(|column| names.iter().any(|name| name == column)))
}

/// Read the newest eligible insight sessions and every loot membership. A
/// profile with no insights schema stays readable with no measured heat; this
/// never creates or migrates a table.
fn sessions(path: &Path) -> Result<(Vec<SessionRow>, HashMap<i64, String>)> {
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.busy_timeout(std::time::Duration::from_secs(3))?;
    if !table_exists(&db, "insight_sessions")?
        || !has_columns(
            &db,
            "insight_sessions",
            &["id", "created_at", "active_seconds", "activity", "ended_at"],
        )?
    {
        return Ok((Vec::new(), HashMap::new()));
    }
    let grind_details = table_exists(&db, "grind_details")?;
    let spot = if grind_details {
        "COALESCE(d.spot,s.label)"
    } else {
        "s.label"
    };
    let join = if grind_details {
        "LEFT JOIN grind_details d ON d.session=s.id"
    } else {
        ""
    };
    let mut statement = db.prepare(&format!(
        "SELECT s.id,s.active_seconds,s.created_at,s.ended_at,s.activity,s.label,{spot}
         FROM insight_sessions s {join}
         WHERE s.activity IN ('Grinding','Treasure hunt')
         ORDER BY s.created_at DESC LIMIT 200"
    ))?;
    let sessions = statement
        .query_map([], |row| {
            Ok(SessionRow {
                id: row.get(0)?,
                active_seconds: row.get(1)?,
                created_at: row.get(2)?,
                ended_at: row.get(3)?,
                activity: row.get(4)?,
                label: row.get(5)?,
                spot: row.get(6)?,
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let mut memberships = HashMap::new();
    if table_exists(&db, "insight_members")? {
        let mut statement = db.prepare(
            "SELECT m.loot_id,m.session
             FROM insight_members m JOIN insight_sessions s ON s.id=m.session
             WHERE s.activity IN ('Grinding','Treasure hunt')
             ORDER BY s.created_at",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (loot_id, session) = row?;
            memberships.insert(loot_id, session);
        }
    }
    Ok((sessions, memberships))
}

fn unix_now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs_f64())
        .unwrap_or(0.0)
}

/// One read-only snapshot with heat, personal rarity and the journal. `now` is
/// explicit so a test can measure an active session without wall-clock drift.
pub fn big_drops_snapshot_at(path: &Path, now: f64) -> Result<Value> {
    let (rows, quotes) = history(path)?;
    let (sessions, memberships) = sessions(path)?;
    Ok(big_drops::snapshot(
        &rows,
        &sessions,
        &memberships,
        &quotes,
        now,
    ))
}

pub fn big_drops_snapshot(path: &Path) -> Result<Value> {
    big_drops_snapshot_at(path, unix_now())
}

/// A cached Big Drops snapshot. The fingerprint covers the ledger, quotes,
/// sessions, memberships and recorded moments; an ordinary read reuses the last
/// result until one of those changes. The cache is in memory and read-only.
#[derive(Debug)]
pub struct BigDropsBook {
    path: PathBuf,
    cache: Mutex<Option<(String, Value)>>,
}

impl BigDropsBook {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            cache: Mutex::new(None),
        }
    }

    pub fn snapshot(&self) -> Result<Value> {
        let key = self.fingerprint()?;
        if let Some((cached, value)) = self
            .cache
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .as_ref()
            && *cached == key
        {
            return Ok(value.clone());
        }
        let value = big_drops_snapshot(&self.path)?;
        *self.cache.lock().unwrap_or_else(|error| error.into_inner()) = Some((key, value.clone()));
        Ok(value)
    }

    fn fingerprint(&self) -> Result<String> {
        let db = Connection::open_with_flags(&self.path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|error| {
                Error::unavailable(format!("profile history is unavailable: {error}"))
            })?;
        db.busy_timeout(std::time::Duration::from_secs(3))?;
        let loot = if table_exists(&db, "loot")? {
            db.query_row("SELECT COUNT(*),COALESCE(MAX(id),0) FROM loot", [], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
            })?
        } else {
            (0, 0)
        };
        let quotes = if table_exists(&db, "market_quotes")? {
            db.query_row(
                "SELECT COUNT(*),COALESCE(SUM(unit_price),0),COALESCE(MAX(updated_at),'') FROM market_quotes",
                [],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, String>(2)?,
                    ))
                },
            )?
        } else {
            (0, 0, String::new())
        };
        let sessions = if table_exists(&db, "insight_sessions")? {
            db.query_row(
                "SELECT COUNT(*),COALESCE(SUM(active_seconds),0),COUNT(ended_at),COALESCE(MAX(created_at),0) FROM insight_sessions",
                [],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, f64>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, f64>(3)?,
                    ))
                },
            )?
        } else {
            (0, 0.0, 0, 0.0)
        };
        let members = if table_exists(&db, "insight_members")? {
            db.query_row("SELECT COUNT(*) FROM insight_members", [], |row| {
                row.get::<_, i64>(0)
            })?
        } else {
            0
        };
        let moments = if table_exists(&db, "big_drop_moments")? {
            db.query_row("SELECT COUNT(*) FROM big_drop_moments", [], |row| {
                row.get::<_, i64>(0)
            })?
        } else {
            0
        };
        let region = if table_exists(&db, "market_context")? {
            db.query_row("SELECT region FROM market_context WHERE id=1", [], |row| {
                row.get::<_, String>(0)
            })
            .unwrap_or_default()
        } else {
            String::new()
        };
        let (session_count, session_seconds, ended_count, latest_created) = sessions;
        Ok(format!(
            "{loot:?}|{quotes:?}|{session_count}|{}|{ended_count}|{latest_created:?}|{members}|{moments}|{region}",
            session_seconds.to_bits()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;
    use serde_json::json;

    fn profile() -> (tempfile::TempDir, std::path::PathBuf) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("loot-history.sqlite3");
        (folder, path)
    }

    #[test]
    fn a_catalog_treasure_needs_no_quote_table() {
        let (_folder, path) = profile();
        {
            let db = Connection::open(&path).unwrap();
            db.execute_batch(
                "CREATE TABLE loot (id INTEGER PRIMARY KEY, recorded_at TEXT NOT NULL, item TEXT NOT NULL, quantity INTEGER NOT NULL, source TEXT NOT NULL, session TEXT NOT NULL, kind TEXT NOT NULL);
                 CREATE TABLE big_drop_moments (loot_id INTEGER PRIMARY KEY, session_id TEXT, observed_seconds REAL);
                 INSERT INTO loot VALUES (1,'2026-12-09T10:00:00+00:00','Archaeologist''s Map Piece',1,'OCR','s1','Drop');
                 INSERT INTO big_drop_moments VALUES (1,'run-1',123.5);",
            )
            .unwrap();
        }
        let view = big_drops_journal(&path).unwrap();
        assert_eq!(view["entries"][0]["category"], json!("Treasure"));
        assert_eq!(view["entries"][0]["observed_seconds"], json!(123.5));
        assert_eq!(view["entries"][0]["session_id"], json!("run-1"));
        assert!(view["entries"][0]["value"].is_null());
        assert_eq!(view["lifetime_events"], json!(1));

        let db =
            Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        assert!(
            db.query_row(
                "SELECT 1 FROM sqlite_master WHERE type='table' AND name='market_quotes'",
                [],
                |_| Ok(()),
            )
            .is_err(),
            "a read must not create the quote table"
        );
    }

    #[test]
    fn a_missing_ledger_is_unavailable_not_an_empty_journal() {
        let (_folder, path) = profile();
        assert!(matches!(
            big_drops_journal(&path),
            Err(Error::Unavailable(_))
        ));
        assert!(!path.exists(), "a read must not create the ledger");
    }

    #[test]
    fn a_saved_snapshot_uses_measured_sessions_for_heat_and_pace() {
        let (_folder, path) = profile();
        let mut store = Store::open(&path).unwrap();
        let mut ids = Vec::new();
        for index in 0..7 {
            ids.push(
                store
                    .add(
                        "Kabua's Artifact",
                        1,
                        "OCR",
                        "s",
                        "Drop",
                        Some(&format!("2026-12-09T10:0{index}:00+00:00")),
                    )
                    .unwrap(),
            );
        }
        {
            let db = Connection::open(&path).unwrap();
            db.execute_batch(
                "CREATE TABLE insight_sessions (id TEXT PRIMARY KEY, created_at REAL NOT NULL, active_seconds REAL NOT NULL, label TEXT NOT NULL DEFAULT '', activity TEXT NOT NULL DEFAULT 'Other', ended_at REAL);
                 CREATE TABLE insight_members (session TEXT NOT NULL, loot_id INTEGER NOT NULL, PRIMARY KEY(session,loot_id));
                 CREATE TABLE grind_details (session TEXT PRIMARY KEY, spot TEXT NOT NULL, goal INTEGER NOT NULL);
                 INSERT INTO insight_sessions VALUES ('current',19000,600,'Yzrahid','Grinding',NULL);
                 INSERT INTO insight_sessions VALUES ('prior-1',1000,3600,'Yzrahid','Grinding',4600);
                 INSERT INTO insight_sessions VALUES ('prior-2',5000,3600,'Yzrahid','Grinding',8600);
                 INSERT INTO insight_sessions VALUES ('prior-3',9000,3600,'Yzrahid','Grinding',12600);
                 INSERT INTO grind_details VALUES ('current','Yzrahid Highlands',20);
                 INSERT INTO grind_details VALUES ('prior-1','Yzrahid Highlands',20);
                 INSERT INTO grind_details VALUES ('prior-2','Yzrahid Highlands',20);
                 INSERT INTO grind_details VALUES ('prior-3','Yzrahid Highlands',20);",
            )
            .unwrap();
            for (index, id) in ids.iter().enumerate() {
                let session = match index {
                    0 | 1 => "prior-1",
                    2 | 3 => "prior-2",
                    4 => "prior-3",
                    _ => "current",
                };
                db.execute(
                    "INSERT INTO insight_members VALUES (?,?)",
                    rusqlite::params![session, id],
                )
                .unwrap();
            }
        }
        let view = big_drops_snapshot_at(&path, 19_600.0).unwrap();
        assert_eq!(view["heat"]["title"], json!("INFERNO"));
        assert_eq!(view["baseline"]["runs"], json!(3));
        assert_eq!(view["baseline"]["hits"], json!(5));
        assert_eq!(view["current_events"], json!(2));
        assert_eq!(view["lifetime_events"], json!(7));
        let kabua = view["comparisons"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["item"] == json!("Kabua's Artifact"))
            .unwrap();
        assert!((kabua["personal_hours_per_event"].as_f64().unwrap() - 0.6).abs() < 1e-9);
        assert_eq!(kabua["sample_runs"], json!(3));
        assert_eq!(kabua["sample_events"], json!(5));
        assert!(kabua["global_odds"].is_null());
    }

    #[test]
    fn treasure_totals_are_grouped_and_a_missing_ledger_is_not_zero() {
        let (_folder, path) = profile();
        assert_eq!(treasure_totals(&path).unwrap(), None);
        {
            let db = Connection::open(&path).unwrap();
            db.execute_batch(
                "CREATE TABLE loot (id INTEGER PRIMARY KEY, recorded_at TEXT NOT NULL, item TEXT NOT NULL, quantity INTEGER NOT NULL, source TEXT NOT NULL, session TEXT NOT NULL, kind TEXT NOT NULL);
                 INSERT INTO loot VALUES (1,'2026-12-09T10:00:00+00:00','Archaeologist''s Map Piece',1,'OCR','s1','Drop');
                 INSERT INTO loot VALUES (2,'2026-12-09T10:01:00+00:00','Archaeologist''s Map Piece',2,'OCR','s1','Drop');
                 INSERT INTO loot VALUES (3,'2026-12-09T10:02:00+00:00','Black Stone',4,'OCR','s1','Drop');",
            )
            .unwrap();
        }
        let totals = treasure_totals(&path).unwrap().unwrap();
        assert_eq!(
            totals,
            vec![
                ("Archaeologist's Map Piece".to_owned(), 3),
                ("Black Stone".to_owned(), 4),
            ]
        );
    }

    #[test]
    fn the_book_cache_reuses_a_snapshot_and_invalidates_on_new_loot() {
        let (_folder, path) = profile();
        let mut store = Store::open(&path).unwrap();
        store
            .add(
                "Archaeologist's Map Piece",
                1,
                "OCR",
                "s",
                "Drop",
                Some("2026-12-09T10:00:00+00:00"),
            )
            .unwrap();
        let book = BigDropsBook::new(&path);
        let first = book.snapshot().unwrap();
        assert_eq!(first["lifetime_events"], json!(1));
        assert_eq!(first["heat"]["title"], json!("TROPHY SECURED"));
        store
            .add(
                "Archaeologist's Map Piece",
                1,
                "OCR",
                "s",
                "Drop",
                Some("2026-12-09T10:01:00+00:00"),
            )
            .unwrap();
        let second = book.snapshot().unwrap();
        assert_eq!(second["lifetime_events"], json!(2));
        assert_eq!(second["latest"]["id"], json!(2));
    }
}
