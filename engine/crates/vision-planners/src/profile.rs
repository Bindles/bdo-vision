//! Read-only profile projections shared by native surfaces.
//!
//! These functions open the existing ledger and quote cache read-only. A
//! missing ledger or an unreadable cache is unavailable; they never create a
//! file, table or price. The projection itself still comes from the pure
//! planner rules, so the native view and the bridge route cannot disagree.

use crate::big_drops::{self, JournalRow};
use crate::price_book::PriceBook;
use crate::{Error, Result};
use serde_json::Value;
use std::path::Path;
use vision_store::Store;

/// Build the accepted Big Drops journal from one profile path.
///
/// `rows` stays newest first, as the ledger returns it. Observed time and the
/// linked session come only from an existing `big_drop_moments` row. An absent
/// quote table leaves catalog treasures meaningful; a cache that exists and
/// cannot be read fails instead of presenting a partial market.
pub fn big_drops_journal(path: &Path) -> Result<Value> {
    let observations = Store::open_read_only(path)
        .and_then(|store| store.loot_observations())
        .map_err(|error| Error::unavailable(format!("profile history is unavailable: {error}")))?;
    let quotes = PriceBook::open_readonly(path).and_then(|book| book.all(None))?;
    let rows: Vec<JournalRow> = observations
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
    Ok(big_drops::journal(&rows, &quotes))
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
}
