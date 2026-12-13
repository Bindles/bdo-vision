//! `vision planner` — the shared native planner host and its read-only views.
//!
//! The planner opens one native window. Big Drops reads the ledger; CP
//! Intelligence reads the imported `planner-state.json` and lets the user edit
//! its target and byproduct counts in memory. All profile and quote access
//! happens on the window's loader thread through `vision_planners`; the UI never
//! opens SQLite, reads the CP catalog, captures pixels or writes a file. A
//! missing ledger or import is shown as unavailable, never as zero, and an edit
//! is never saved to the profile.

use anyhow::{Context, Result};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use vision_store::Profile;
use vision_ui::planner::{BigDropsPage, CpPage, CpProduct, PlannerOptions, PlannerSource};

pub struct PlannerArgs {
    pub profile: Profile,
    pub run_for: Option<Duration>,
}

struct ProfilePlanner {
    root: PathBuf,
    history: PathBuf,
    big_drops: vision_planners::profile::BigDropsBook,
}

impl ProfilePlanner {
    fn new(root: PathBuf, history: PathBuf) -> Self {
        let big_drops = vision_planners::profile::BigDropsBook::new(&history);
        Self {
            root,
            history,
            big_drops,
        }
    }
}

impl PlannerSource for ProfilePlanner {
    fn big_drops(&self) -> std::result::Result<BigDropsPage, String> {
        let snapshot = self
            .big_drops
            .snapshot()
            .map_err(|error| format!("{error}"))?;
        BigDropsPage::from_snapshot(&snapshot)
    }

    fn cp(&self) -> std::result::Result<CpPage, String> {
        let state = vision_planners::native_state::load(&self.root)
            .map_err(|error| format!("planner state: {error}"))?;
        Ok(match state {
            Some(state) => CpPage::from_state_with_curve(&state, &cp_products(), &cp_curve()),
            None => CpPage::unavailable(
                "No imported planner state. Export native state from CP Intelligence, then run vision import-state.",
            ),
        })
    }
}

/// The CP display names and batch sizes come from the same bundled asset as
/// the domain rules. The UI only formats the values that this source supplies.
fn cp_products() -> Vec<CpProduct> {
    vision_planners::assets::cp()["products"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|product| {
            Some(CpProduct {
                key: product["key"].as_str()?.to_owned(),
                name: product["name"].as_str()?.to_owned(),
                batch: product["batch"].as_i64().filter(|batch| *batch > 0),
                xp: product["xp"].as_i64().filter(|xp| *xp > 0).unwrap_or(0),
            })
        })
        .collect()
}

/// The exact exchange curve from the same bundled asset. A missing point keeps
/// the curve empty, so required quantities stay unknown instead of guessed.
fn cp_curve() -> Vec<i64> {
    (0..vision_planners::cp::max_cp())
        .map(vision_planners::cp::xp_per_cp)
        .collect::<Option<Vec<_>>>()
        .unwrap_or_default()
}

pub fn run(args: PlannerArgs) -> Result<()> {
    let history = args.profile.ledger();
    let root = args.profile.root;
    println!("planner: read-only Big Drops and CP views");
    if !history.is_file() {
        println!("planner: no ledger yet; the Big Drops view will show unavailable");
    }
    if !vision_planners::native_state::path(&root).is_file() {
        println!("planner: no imported planner state yet; the CP view will show unavailable");
    }
    let source = Arc::new(ProfilePlanner::new(root, history));
    vision_ui::planner::run(
        source,
        PlannerOptions {
            run_for: args.run_for,
        },
    )
    .map_err(|error| anyhow::anyhow!(error))
    .context("run the native planner host")?;
    println!("planner: stopped");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cp_state() -> serde_json::Value {
        serde_json::json!({
            "schema": 1,
            "imported_at": "2026-12-09T12:00:00Z",
            "accepted": ["vision-cp-plan-v1"],
            "cp_plan": {
                "cp": 490,
                "percent": 19.26,
                "target": 500,
                "counts": {"catalyst": 750_000, "witch": 0}
            }
        })
    }

    #[test]
    fn the_source_reads_a_catalog_treasure_without_a_quote_cache() {
        let folder = tempfile::tempdir().unwrap();
        let history = folder.path().join("loot-history.sqlite3");
        {
            let mut store = vision_store::Store::open(&history).unwrap();
            store
                .add(
                    "Archaeologist's Map Piece",
                    1,
                    "OCR",
                    "s1",
                    "Drop",
                    Some("2026-12-09T10:00:00+00:00"),
                )
                .unwrap();
        }
        let source = ProfilePlanner::new(folder.path().to_path_buf(), history);
        let page = source.big_drops().unwrap();
        assert_eq!(page.entries.len(), 1);
        assert_eq!(page.entries[0].category, "Treasure");
        assert_eq!(page.entries[0].value, None);
        assert_eq!(page.lifetime_events, Some(1));
        assert_eq!(
            page.heat.as_ref().map(|heat| heat.title.as_str()),
            Some("TROPHY SECURED")
        );
        assert!(
            page.comparisons
                .iter()
                .any(|row| row.item == "Archaeologist's Map Piece")
        );
    }

    #[test]
    fn a_missing_ledger_stays_an_error_for_the_view() {
        let folder = tempfile::tempdir().unwrap();
        let source = ProfilePlanner::new(
            folder.path().to_path_buf(),
            folder.path().join("missing.sqlite3"),
        );
        assert!(source.big_drops().is_err());
    }

    #[test]
    fn the_source_reads_the_imported_cp_plan_without_a_ledger() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("profile");
        std::fs::create_dir_all(&root).unwrap();
        let state_path = vision_planners::native_state::path(&root);
        std::fs::write(&state_path, serde_json::to_string(&cp_state()).unwrap()).unwrap();
        let history = root.join("loot-history.sqlite3");
        let source = ProfilePlanner::new(root.clone(), history.clone());
        let page = source.cp().unwrap();
        assert!(page.state.is_ready());
        assert_eq!(page.cp, Some(490));
        assert_eq!(page.percent, Some(19.26));
        assert_eq!(page.target, Some(500));
        assert_eq!(page.counts.len(), 3);
        assert_eq!(page.counts[0].name, "Mysterious Catalyst");
        assert_eq!(page.counts[0].quantity, Some(750_000));
        assert_eq!(page.counts[0].batches, Some(75_000));
        assert_eq!(page.counts[0].market_value, None);
        assert_eq!(page.counts[2].name, "Blush Leaf");
        assert_eq!(page.counts[2].quantity, None);
        assert!(page.required_batches().is_some());
        assert!(page.required_xp().is_some());
        assert!(page.required_items(&page.counts[0]).is_some());
        assert!(!page.is_edited());
        assert!(!history.exists(), "a CP read must not create the ledger");
    }

    #[test]
    fn the_browser_import_feeds_the_cp_source() {
        let folder = tempfile::tempdir().unwrap();
        let profile = folder.path().join("profile");
        let export = folder.path().join("bdo-vision-planner-state.json");
        let export_value = serde_json::json!({
            "schema": "bdo-vision-planner-state/v1",
            "exportedAt": "2026-12-09T12:00:00.000Z",
            "data": {
                "vision-cp-plan-v1": {
                    "cp": 490,
                    "percent": 19.26,
                    "target": 500,
                    "counts": {"catalyst": 750_000, "witch": 0, "leaf": 0},
                    "example": true
                }
            }
        });
        std::fs::write(&export, serde_json::to_vec(&export_value).unwrap()).unwrap();
        crate::state_import::run(crate::state_import::ImportArgs {
            file: export,
            profile: profile.clone(),
            dry_run: false,
            json: true,
        })
        .unwrap();
        let history = profile.join("loot-history.sqlite3");
        let source = ProfilePlanner::new(profile.clone(), history.clone());
        let page = source.cp().unwrap();
        assert!(page.state.is_ready());
        assert_eq!(page.cp, Some(490));
        assert_eq!(page.percent, Some(19.26));
        assert_eq!(page.target, Some(500));
        assert!(page.example, "the browser example flag must survive import");
        assert_eq!(page.counts.len(), 3);
        assert_eq!(page.counts[0].name, "Mysterious Catalyst");
        assert_eq!(page.counts[2].name, "Blush Leaf");
        assert!(page.required_batches().is_some());
        assert!(page.required_items(&page.counts[2]).is_some());
        assert!(
            page.counts.iter().all(|row| row.market_value.is_none()),
            "no market price may be invented"
        );
        assert!(
            !history.exists(),
            "the import and CP read must not create the ledger"
        );
    }

    #[test]
    fn a_missing_import_is_an_unavailable_cp_page() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().to_path_buf();
        let source =
            ProfilePlanner::new(root, folder.path().join("loot-history.sqlite3"));
        let page = source.cp().unwrap();
        assert!(!page.state.is_ready());
    }

    #[test]
    fn an_unreadable_import_is_an_error_for_the_view() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().to_path_buf();
        std::fs::write(vision_planners::native_state::path(&root), "{not json").unwrap();
        let source =
            ProfilePlanner::new(root, folder.path().join("loot-history.sqlite3"));
        assert!(source.cp().is_err());
    }
}
