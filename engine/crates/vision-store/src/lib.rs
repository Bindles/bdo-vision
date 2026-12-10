//! The shipped loot profile, without changing its schema.
//!
//! Python owns the production app today. These functions read and write the
//! same `loot` table (`recorded_at`, `session`, `item`, `quantity`, `source`,
//! `kind`) and use SQLite's backup API, so the two can alternate on one profile
//! without a migration step or a copied live database.

use chrono::{Local, SecondsFormat};
use rusqlite::{Connection, OpenFlags, params};
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use thiserror::Error;

pub mod profile;

pub use profile::{Profile, ProfileLock, data_root};

pub const MAX_QUANTITY: i64 = 1_000_000;
pub const MAX_ITEM_CHARS: usize = 100;

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("sqlite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("file: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid loot: {0}")]
    Invalid(&'static str),
    #[error("backup target already exists: {0}")]
    TargetExists(PathBuf),
    #[error("backup failed its integrity check: {0}")]
    CorruptBackup(PathBuf),
    #[error("BDO Vision is already running with this profile ({0}); close it first")]
    AlreadyRunning(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerInfo {
    pub rows: i64,
    pub bytes: u64,
    pub schema_ok: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LootRow {
    pub id: i64,
    pub recorded_at: String,
    pub session: String,
    pub item: String,
    pub quantity: i64,
    pub source: String,
    pub kind: String,
}

/// One accepted loot row plus the optional Big Drops moment. Timing and the
/// linked session stay absent when the profile has no recorded moment.
#[derive(Debug, Clone, PartialEq)]
pub struct LootObservation {
    pub row: LootRow,
    pub session_id: Option<String>,
    pub observed_seconds: Option<f64>,
}

/// A profile's ledger. Open the same file Python opens.
#[derive(Debug)]
pub struct Store {
    db: Connection,
    revision: u64,
}

impl Store {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let db = Connection::open(path)?;
        db.busy_timeout(std::time::Duration::from_secs(3))?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS loot (
                id INTEGER PRIMARY KEY,
                recorded_at TEXT NOT NULL,
                session TEXT NOT NULL,
                item TEXT NOT NULL,
                quantity INTEGER NOT NULL,
                source TEXT NOT NULL
            );",
        )?;
        if !has_kind(&db)? {
            db.execute(
                "ALTER TABLE loot ADD COLUMN kind TEXT NOT NULL DEFAULT 'Drop'",
                [],
            )?;
        }
        Ok(Self { db, revision: 0 })
    }

    /// Open an existing ledger without creating or migrating it. Read-only
    /// commands (CSV export) use this so describing history never changes it.
    pub fn open_read_only(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.busy_timeout(std::time::Duration::from_secs(3))?;
        Ok(Self { db, revision: 0 })
    }

    /// Add one observation. Validation matches `LootLedger.add` exactly.
    pub fn add(
        &mut self,
        item: &str,
        quantity: i64,
        source: &str,
        session: &str,
        kind: &str,
        recorded_at: Option<&str>,
    ) -> Result<i64, StoreError> {
        let item = item.split_whitespace().collect::<Vec<_>>().join(" ");
        if item.is_empty() || item.chars().count() > MAX_ITEM_CHARS {
            return Err(StoreError::Invalid("item name must be 1–100 characters"));
        }
        if !(1..=MAX_QUANTITY).contains(&quantity) {
            return Err(StoreError::Invalid("quantity must be 1–1,000,000"));
        }
        let stamp = recorded_at.map(str::to_owned).unwrap_or_else(now);
        self.db.execute(
            "INSERT INTO loot(recorded_at, session, item, quantity, source, kind) VALUES (?, ?, ?, ?, ?, ?)",
            params![stamp, session, item, quantity, source, kind],
        )?;
        self.revision += 1;
        Ok(self.db.last_insert_rowid())
    }

    /// Newest first, like `LootLedger.rows`.
    pub fn rows(&self, limit: usize) -> Result<Vec<LootRow>, StoreError> {
        let limit = limit.clamp(1, 10_000);
        let kind = self.kind_column()?;
        let mut statement = self.db.prepare(&format!(
            "SELECT id, recorded_at, item, quantity, source, session, {kind} FROM loot ORDER BY id DESC LIMIT ?"
        ))?;
        let rows = statement.query_map([limit as i64], |row| {
            Ok(LootRow {
                id: row.get(0)?,
                recorded_at: row.get(1)?,
                item: row.get(2)?,
                quantity: row.get(3)?,
                source: row.get(4)?,
                session: row.get(5)?,
                kind: row.get(6)?,
            })
        })?;
        rows.collect::<Result<_, _>>().map_err(Into::into)
    }

    /// Every accepted row, newest first, joined to the additive Python
    /// `big_drop_moments` table when it exists. This reader never creates or
    /// migrates that table: a profile without it keeps timing unknown.
    pub fn loot_observations(&self) -> Result<Vec<LootObservation>, StoreError> {
        let kind = self.kind_column()?;
        let moments = table_exists(&self.db, "big_drop_moments")?;
        let (join, session, seconds) = if moments {
            (
                "LEFT JOIN big_drop_moments b ON b.loot_id=l.id",
                "b.session_id",
                "b.observed_seconds",
            )
        } else {
            ("", "NULL", "NULL")
        };
        let mut statement = self.db.prepare(&format!(
            "SELECT l.id, l.recorded_at, l.item, l.quantity, l.source, l.session, {kind}, {session}, {seconds} FROM loot l {join} ORDER BY l.id DESC"
        ))?;
        let rows = statement.query_map([], |row| {
            Ok(LootObservation {
                row: LootRow {
                    id: row.get(0)?,
                    recorded_at: row.get(1)?,
                    item: row.get(2)?,
                    quantity: row.get(3)?,
                    source: row.get(4)?,
                    session: row.get(5)?,
                    kind: row.get(6)?,
                },
                session_id: row.get(7)?,
                observed_seconds: row.get(8)?,
            })
        })?;
        rows.collect::<Result<_, _>>().map_err(Into::into)
    }

    pub fn count(&self) -> Result<i64, StoreError> {
        Ok(self
            .db
            .query_row("SELECT COUNT(*) FROM loot", [], |row| row.get(0))?)
    }

    /// Bumped by every write this handle makes; a bridge can stream on it.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn mark_rare(&mut self, id: i64, kind: &str) -> Result<(), StoreError> {
        self.db
            .execute("UPDATE loot SET kind=? WHERE id=?", params![kind, id])?;
        self.revision += 1;
        Ok(())
    }

    /// The shipped columns, in the shipped order, with the same spreadsheet
    /// formula guard.
    pub fn export_csv(&self, path: impl AsRef<Path>) -> Result<usize, StoreError> {
        let path = path.as_ref();
        let mut out = BufWriter::new(File::create(path)?);
        out.write_all(b"\xef\xbb\xbf")?;
        out.write_all(b"ID,Observed locally at,Item,Quantity,Source,Session,Category\r\n")?;
        let kind = self.kind_column()?;
        let mut statement = self.db.prepare(&format!(
            "SELECT id, recorded_at, item, quantity, source, session, {kind} FROM loot ORDER BY id"
        ))?;
        let mut rows = statement.query([])?;
        let mut count = 0usize;
        while let Some(row) = rows.next()? {
            let fields = [
                row.get::<_, i64>(0)?.to_string(),
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?.to_string(),
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, String>(6)?,
            ];
            let line = fields
                .iter()
                .map(|value| csv_field(value))
                .collect::<Vec<_>>()
                .join(",");
            out.write_all(line.as_bytes())?;
            out.write_all(b"\r\n")?;
            count += 1;
        }
        out.flush()?;
        Ok(count)
    }
}

impl Store {
    /// Read a pre-`kind` Python profile without migrating it.
    fn kind_column(&self) -> Result<&'static str, StoreError> {
        Ok(if has_kind(&self.db)? {
            "kind"
        } else {
            "'Drop'"
        })
    }
}

fn table_exists(db: &Connection, name: &str) -> Result<bool, rusqlite::Error> {
    db.query_row(
        "SELECT 1 FROM sqlite_master WHERE type='table' AND name=?",
        [name],
        |_| Ok(()),
    )
    .map(|()| true)
    .or_else(|error| match error {
        rusqlite::Error::QueryReturnedNoRows => Ok(false),
        other => Err(other),
    })
}

fn has_kind(db: &Connection) -> Result<bool, rusqlite::Error> {
    let mut statement = db.prepare("PRAGMA table_info(loot)")?;
    let names = statement.query_map([], |row| row.get::<_, String>(1))?;
    for name in names {
        if name? == "kind" {
            return Ok(true);
        }
    }
    Ok(false)
}

fn now() -> String {
    Local::now().to_rfc3339_opts(SecondsFormat::Millis, false)
}

fn csv_field(value: &str) -> String {
    // A leading formula character is neutralised before quoting, as Python does.
    let value = if value.starts_with(['=', '+', '-', '@']) {
        format!("'{value}")
    } else {
        value.to_owned()
    };
    if value.contains([',', '"', '\r', '\n']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value
    }
}

/// Copy a profile database with SQLite's backup API, then prove the copy.
/// The target must not exist: never overwrite a backup.
pub fn verified_backup(source: &Path, target: &Path) -> Result<(), StoreError> {
    if target.exists() {
        return Err(StoreError::TargetExists(target.to_path_buf()));
    }
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    {
        let db = Connection::open_with_flags(source, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.backup(
            rusqlite::MAIN_DB,
            target,
            None::<fn(rusqlite::backup::Progress)>,
        )?;
    }
    let copy = Connection::open(target)?;
    let integrity: String = copy.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
    if integrity != "ok" {
        return Err(StoreError::CorruptBackup(target.to_path_buf()));
    }
    Ok(())
}

/// Inspect an existing ledger without creating or migrating it. `doctor` must
/// never change a profile just to describe it.
pub fn inspect(path: &Path) -> Result<Option<LedgerInfo>, StoreError> {
    if !path.is_file() {
        return Ok(None);
    }
    let bytes = std::fs::metadata(path)?.len();
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let has_loot: bool = db.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='loot'",
        [],
        |row| row.get::<_, i64>(0),
    )? > 0;
    if !has_loot {
        return Ok(Some(LedgerInfo {
            rows: 0,
            bytes,
            schema_ok: false,
        }));
    }
    let rows: i64 = db.query_row("SELECT COUNT(*) FROM loot", [], |row| row.get(0))?;
    let columns: Vec<String> = db
        .prepare("PRAGMA table_info(loot)")?
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<Result<_, _>>()?;
    let schema_ok = [
        "recorded_at",
        "session",
        "item",
        "quantity",
        "source",
        "kind",
    ]
    .iter()
    .all(|required| columns.iter().any(|column| column == required));
    Ok(Some(LedgerInfo {
        rows,
        bytes,
        schema_ok,
    }))
}

/// Item names from the generated catalog the planner already builds.
pub fn catalog_names(path: &Path) -> Result<Vec<String>, StoreError> {
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
    )?;
    let mut statement = db.prepare("SELECT DISTINCT name FROM catalog_items ORDER BY name")?;
    let names = statement.query_map([], |row| row.get::<_, String>(0))?;
    Ok(names.collect::<Result<Vec<_>, _>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn profile() -> (tempfile::TempDir, PathBuf) {
        let folder = tempdir().unwrap();
        let path = folder.path().join("loot-history.sqlite3");
        (folder, path)
    }

    #[test]
    fn creates_the_shipped_columns() {
        let (_folder, path) = profile();
        let store = Store::open(&path).unwrap();
        let columns: Vec<String> = store
            .db
            .prepare("PRAGMA table_info(loot)")
            .unwrap()
            .query_map([], |row| row.get(1))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(
            columns,
            [
                "id",
                "recorded_at",
                "session",
                "item",
                "quantity",
                "source",
                "kind"
            ],
            "Python can keep opening this file"
        );
    }

    #[test]
    fn adds_and_reads_newest_first() {
        let (_folder, path) = profile();
        let mut store = Store::open(&path).unwrap();
        let first = store
            .add("Black Stone", 10, "OCR", "session", "Drop", None)
            .unwrap();
        let second = store
            .add("Cron Stone", 5, "OCR", "session", "Drop", None)
            .unwrap();
        assert!(second > first);
        let rows = store.rows(10).unwrap();
        assert_eq!(rows[0].item, "Cron Stone");
        assert_eq!(rows[0].kind, "Drop");
        assert_eq!(rows[1].id, first);
        assert_eq!(store.count().unwrap(), 2);
        assert_eq!(store.revision(), 2);
    }

    #[test]
    fn loot_observations_keep_moment_time_and_never_create_the_table() {
        let (_folder, path) = profile();
        {
            let db = Connection::open(&path).unwrap();
            db.execute_batch(
                "CREATE TABLE loot (id INTEGER PRIMARY KEY, recorded_at TEXT NOT NULL, session TEXT NOT NULL, item TEXT NOT NULL, quantity INTEGER NOT NULL, source TEXT NOT NULL, kind TEXT NOT NULL);
                 CREATE TABLE big_drop_moments (loot_id INTEGER PRIMARY KEY, session_id TEXT, observed_seconds REAL);
                 INSERT INTO loot VALUES (1,'2026-01-01T00:00:00.000+00:00','s','Kabua''s Artifact',1,'OCR','Drop');
                 INSERT INTO loot VALUES (2,'2026-01-01T00:01:00.000+00:00','s','Unknown Drop',1,'OCR','Drop');
                 INSERT INTO big_drop_moments VALUES (1,'run-1',123.5);",
            )
            .unwrap();
        }
        let store = Store::open_read_only(&path).unwrap();
        let rows = store.loot_observations().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].row.id, 2);
        assert!(rows[0].session_id.is_none() && rows[0].observed_seconds.is_none());
        assert_eq!(rows[1].session_id.as_deref(), Some("run-1"));
        assert_eq!(rows[1].observed_seconds, Some(123.5));

        let (_folder, plain) = profile();
        {
            let db = Connection::open(&plain).unwrap();
            db.execute_batch(
                "CREATE TABLE loot (id INTEGER PRIMARY KEY, recorded_at TEXT NOT NULL, session TEXT NOT NULL, item TEXT NOT NULL, quantity INTEGER NOT NULL, source TEXT NOT NULL);
                 INSERT INTO loot VALUES (1,'2026-01-01T00:00:00.000+00:00','s','Old Drop',3,'OCR');",
            )
            .unwrap();
        }
        let store = Store::open_read_only(&plain).unwrap();
        let rows = store.loot_observations().unwrap();
        assert_eq!(rows[0].row.kind, "Drop");
        assert!(rows[0].session_id.is_none() && rows[0].observed_seconds.is_none());
        let db = Connection::open_with_flags(&plain, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        assert!(
            !table_exists(&db, "big_drop_moments").unwrap(),
            "a read must not create the optional moment table"
        );
    }

    #[test]
    fn upgrades_a_python_profile_that_predates_kind() {
        let (_folder, path) = profile();
        {
            let db = Connection::open(&path).unwrap();
            db.execute_batch(
                "CREATE TABLE loot (id INTEGER PRIMARY KEY, recorded_at TEXT NOT NULL, session TEXT NOT NULL, item TEXT NOT NULL, quantity INTEGER NOT NULL, source TEXT NOT NULL);
                 INSERT INTO loot(recorded_at, session, item, quantity, source) VALUES ('2026-01-01T00:00:00.000+00:00','', 'Old Drop', 3, 'OCR');",
            )
            .unwrap();
        }
        let mut store = Store::open(&path).unwrap();
        assert_eq!(store.rows(1).unwrap()[0].kind, "Drop");
        store
            .add("New Drop", 1, "OCR", "", "Rare drop", None)
            .unwrap();
        assert_eq!(store.rows(1).unwrap()[0].kind, "Rare drop");
    }

    #[test]
    fn read_only_export_never_adds_the_kind_column() {
        let (_folder, path) = profile();
        {
            let db = Connection::open(&path).unwrap();
            db.execute_batch(
                "CREATE TABLE loot (id INTEGER PRIMARY KEY, recorded_at TEXT NOT NULL, session TEXT NOT NULL, item TEXT NOT NULL, quantity INTEGER NOT NULL, source TEXT NOT NULL);
                 INSERT INTO loot(recorded_at, session, item, quantity, source) VALUES ('2026-01-01T00:00:00.000+00:00','', 'Old Drop', 3, 'OCR');",
            )
            .unwrap();
        }
        let store = Store::open_read_only(&path).unwrap();
        assert_eq!(store.rows(1).unwrap()[0].kind, "Drop");
        let csv = path.with_file_name("loot.csv");
        assert_eq!(store.export_csv(&csv).unwrap(), 1);
        assert!(
            std::fs::read_to_string(&csv)
                .unwrap()
                .contains(",Old Drop,3,OCR,,Drop\r\n")
        );
        let db = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let columns: Vec<String> = db
            .prepare("PRAGMA table_info(loot)")
            .unwrap()
            .query_map([], |row| row.get(1))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert!(!columns.iter().any(|column| column == "kind"));
    }

    #[test]
    fn refuses_values_python_refuses() {
        let (_folder, path) = profile();
        let mut store = Store::open(&path).unwrap();
        for (item, quantity) in [
            ("", 1),
            ("   ", 1),
            (&"x".repeat(101), 1),
            ("Milk", 0),
            ("Milk", -1),
            ("Milk", 1_000_001),
        ] {
            assert!(
                store.add(item, quantity, "OCR", "", "Drop", None).is_err(),
                "{item:?} x{quantity}"
            );
        }
    }

    #[test]
    fn normalizes_whitespace_like_python() {
        let (_folder, path) = profile();
        let mut store = Store::open(&path).unwrap();
        store
            .add("  Sharp   Black Crystal Shard ", 2, "OCR", "", "Drop", None)
            .unwrap();
        assert_eq!(store.rows(1).unwrap()[0].item, "Sharp Black Crystal Shard");
    }

    #[test]
    fn a_backup_is_complete_and_verified() {
        let (folder, path) = profile();
        let mut store = Store::open(&path).unwrap();
        for quantity in 1..=3 {
            store
                .add("Black Stone", quantity, "OCR", "", "Drop", None)
                .unwrap();
        }
        let target = folder.path().join("backups/one/loot-history.sqlite3");
        verified_backup(&path, &target).unwrap();
        let copy = Store::open(&target).unwrap();
        assert_eq!(copy.rows(10).unwrap().len(), 3);
        assert!(matches!(
            verified_backup(&path, &target),
            Err(StoreError::TargetExists(_))
        ));
    }

    #[test]
    fn csv_keeps_the_shipped_header_and_guards_formulas() {
        let (folder, path) = profile();
        let mut store = Store::open(&path).unwrap();
        store.add("=SUM(A1)", 1, "OCR", "", "Drop", None).unwrap();
        store
            .add("Milk, fresh", 2, "OCR", "", "Drop", None)
            .unwrap();
        let csv = folder.path().join("loot.csv");
        assert_eq!(store.export_csv(&csv).unwrap(), 2);
        let text = std::fs::read_to_string(&csv).unwrap();
        assert!(text.starts_with('\u{feff}'));
        assert!(text.contains("ID,Observed locally at,Item,Quantity,Source,Session,Category\r\n"));
        assert!(text.contains(",'=SUM(A1),1,"));
        assert!(text.contains("\"Milk, fresh\""));
        let milk = text.find("Milk, fresh").unwrap();
        let sum = text.find("=SUM(A1)").unwrap();
        assert!(sum < milk, "oldest first");
    }

    #[test]
    fn inspection_never_creates_a_profile() {
        let (folder, path) = profile();
        assert_eq!(inspect(&path).unwrap(), None);
        assert!(!path.exists(), "inspect must not create the ledger");
        {
            let mut store = Store::open(&path).unwrap();
            store.add("Milk", 1, "OCR", "", "Drop", None).unwrap();
        }
        let info = inspect(&path).unwrap().unwrap();
        assert_eq!(info.rows, 1);
        assert!(info.schema_ok);
        assert!(info.bytes > 0);
        assert!(folder.path().is_dir());
    }

    #[test]
    fn reads_the_generated_item_catalog() {
        let (folder, path) = profile();
        {
            let db = Connection::open(&path).unwrap();
            db.execute_batch(
                "CREATE TABLE catalog_items(id INTEGER NOT NULL,name TEXT NOT NULL,name_key TEXT NOT NULL,PRIMARY KEY(id,name));",
            )
            .unwrap();
            db.execute_batch(
                "INSERT INTO catalog_items VALUES (1,'Black Stone','blackstone'),(2,'Cron Stone','cronstone'),(3,'Black Stone','blackstone');",
            )
            .unwrap();
        }
        assert_eq!(
            catalog_names(&path).unwrap(),
            ["Black Stone", "Cron Stone"],
            "distinct, sorted, no duplicates"
        );
        assert!(catalog_names(&folder.path().join("missing.sqlite3")).is_err());
    }
}
