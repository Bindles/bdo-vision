//! `vision planner` — the shared native planner host and its read-only views.
//!
//! The planner opens one native window. Big Drops reads the ledger; CP
//! Intelligence reads the imported `planner-state.json` and cached market quotes,
//! and lets the user edit its target and byproduct counts in memory. All profile
//! and quote access happens on the window's loader thread through
//! `vision_planners`; the UI never opens SQLite, reads the CP catalog, captures
//! pixels or writes a file. A missing ledger or import is shown as unavailable,
//! never as zero, and an edit is never saved to the profile.

use anyhow::{Context, Result};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use vision_store::Profile;
use vision_ui::planner::{
    BigDropsPage, CpPage, CpProduct, ImperialPage, MarketPage, PlannerOptions,
    PlannerSource,
};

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

    /// Build both Imperial rankings from exact cached item IDs. The imported CP
    /// fixes the possible daily box count; a missing import leaves totals
    /// unknown, never zero. A bad quote cache keeps the rankings visible with
    /// every cost unknown.
    fn imperial(&self, mastery: i64) -> std::result::Result<ImperialPage, String> {
        if !(0..=3000).contains(&mastery) {
            return Err("Mastery must be 0–3,000".to_owned());
        }
        let state = vision_planners::native_state::load(&self.root)
            .ok()
            .flatten();
        let cp = state
            .as_ref()
            .and_then(|state| state.get("cp_plan"))
            .and_then(|plan| plan.get("cp"))
            .and_then(Value::as_i64)
            .filter(|cp| (0..=3000).contains(cp));
        let (quotes, region, quote_count, quote_error) = imperial_quotes(&self.history);
        let rank_boxes = cp.map(|cp| cp / 2).unwrap_or(0).max(1);
        let levels = json!({"cooking": mastery, "alchemy": mastery});
        let options = vision_planners::imperial::ImperialOptions {
            boxes: rank_boxes,
            mastery: Some(&levels),
            guru_only: false,
            ..Default::default()
        };
        let cooking = vision_planners::imperial::imperial_ranks(&quotes, options)
            .map_err(|error| format!("Imperial cooking rankings: {error}"))?;
        let alchemy = vision_planners::imperial::imperial_ranks(&quotes, options)
            .map_err(|error| format!("Imperial alchemy rankings: {error}"))?;
        ImperialPage::from_ranks(
            &cooking,
            &alchemy,
            mastery,
            cp,
            region,
            quote_count,
            quote_error,
        )
    }

    /// Read the cached market rows for one region. `requested` pins NA/EU;
    /// `None` follows the saved `market_context`. A missing cache is an empty
    /// ready view, not an invented quote. This never writes and never fetches.
    fn market(&self, requested: Option<String>) -> std::result::Result<MarketPage, String> {
        if !self.history.is_file() {
            let region = requested.unwrap_or_else(|| "NA".to_owned());
            return MarketPage::from_rows(None, region, &json!([]));
        }
        let book = vision_planners::price_book::PriceBook::open_readonly(&self.history)
            .map_err(|error| format!("quote cache: {error}"))?;
        let saved = book
            .market_region()
            .map_err(|error| format!("quote cache: {error}"))?;
        let region = requested
            .map(|region| region.trim().to_uppercase())
            .filter(|region| region == "NA" || region == "EU")
            .or_else(|| saved.clone())
            .unwrap_or_else(|| "NA".to_owned());
        let rows = book
            .market_rows(&region)
            .map_err(|error| format!("quote cache: {error}"))?;
        MarketPage::from_rows(saved, region, &Value::Array(rows))
    }
}

/// Convert the cached quote book to exact-ID inputs. A quote is used only when
/// its market name matches the bundled craft item, so a same-name collision
/// cannot price the wrong ingredient. A missing ledger is an unpriced profile.
fn imperial_quotes(history: &Path) -> (Map<String, Value>, Option<String>, usize, Option<String>) {
    if !history.is_file() {
        return (Map::new(), None, 0, None);
    }
    let book = match vision_planners::price_book::PriceBook::open_readonly(history) {
        Ok(book) => book,
        Err(error) => {
            return (Map::new(), None, 0, Some(format!("quote cache: {error}")));
        }
    };
    let quotes = match book.all(None) {
        Ok(quotes) => quotes,
        Err(error) => {
            return (Map::new(), None, 0, Some(format!("quote cache: {error}")));
        }
    };
    let spec = vision_planners::assets::crafting();
    let mut by_id = Map::new();
    let mut region = None;
    for (name, quote) in quotes {
        let Some(id) = quote.get("item_id").and_then(Value::as_i64) else {
            continue;
        };
        if quote.get("price_basis").and_then(Value::as_str) == Some("npc_vendor") {
            continue;
        }
        let Some(expected) = spec
            .get("items")
            .and_then(|items| items.get(id.to_string()))
            .and_then(|item| item.get("name"))
            .and_then(Value::as_str)
        else {
            continue;
        };
        if name != expected {
            continue;
        }
        if region.is_none() {
            region = quote
                .get("region")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|region| !region.is_empty())
                .map(str::to_owned);
        }
        by_id.insert(id.to_string(), quote);
    }
    let count = by_id.len();
    (by_id, region, count, None)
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
    println!("planner: read-only Big Drops, CP, Imperial and Market views");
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
        let source = ProfilePlanner::new(root, folder.path().join("loot-history.sqlite3"));
        let page = source.cp().unwrap();
        assert!(!page.state.is_ready());
    }

    #[test]
    fn an_unreadable_import_is_an_error_for_the_view() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().to_path_buf();
        std::fs::write(vision_planners::native_state::path(&root), "{not json").unwrap();
        let source = ProfilePlanner::new(root, folder.path().join("loot-history.sqlite3"));
        assert!(source.cp().is_err());
    }

    fn write_cp_import(root: &Path, cp: i64) {
        let mut entries = Map::new();
        entries.insert(
            vision_planners::browser_state::CP_PLAN_KEY.to_owned(),
            json!({"cp": cp, "percent": 0, "target": 600, "counts": {}}),
        );
        vision_planners::native_state::save(
            root,
            &vision_planners::browser_state::import_storage(&entries),
        )
        .unwrap();
    }

    fn cooking_material() -> (i64, String) {
        let spec = vision_planners::assets::crafting();
        let recipe = vision_planners::assets::recipes()
            .as_array()
            .unwrap()
            .iter()
            .find(|recipe| {
                recipe["method"] == "imperial_cooking"
                    && recipe["mats"]
                        .as_array()
                        .is_some_and(|mats| mats.len() == 1)
            })
            .expect("a cooking Imperial box recipe");
        let id = recipe["mats"][0]["itemId"].as_i64().unwrap();
        let name = spec["items"][id.to_string()]["name"]
            .as_str()
            .unwrap()
            .to_owned();
        (id, name)
    }

    #[test]
    fn market_reads_the_saved_region_and_keeps_unknown_prices_visible() {
        let folder = tempfile::tempdir().unwrap();
        let profile = folder.path().join("profile");
        std::fs::create_dir_all(&profile).unwrap();
        let history = profile.join("loot-history.sqlite3");
        {
            vision_store::Store::open(&history).unwrap();
            let book = vision_planners::price_book::PriceBook::open(&history).unwrap();
            book.update_market(
                &json!([
                    {"id": 1, "name": "Quoted Item", "price": 950},
                    {"id": 2, "name": "Unknown Item", "price": 0}
                ]),
                "NA",
                true,
            )
            .unwrap();
            book.update_market(
                &json!([{"id": 3, "name": "EU Item", "price": 1200}]),
                "EU",
                false,
            )
            .unwrap();
        }
        let source = ProfilePlanner::new(profile, history);
        let page = source.market(None).unwrap();
        assert!(page.state.is_ready());
        assert_eq!(page.region.as_deref(), Some("NA"));
        assert_eq!(page.saved_region.as_deref(), Some("NA"));
        assert_eq!(page.rows.len(), 2);
        assert_eq!(page.priced_count(), 1);
        assert_eq!(page.unknown_count(), 1);
        let quoted = page
            .rows
            .iter()
            .find(|row| row.name == "Quoted Item")
            .unwrap();
        assert_eq!(quoted.id, Some(1));
        assert_eq!(quoted.price, Some(950));
        assert_eq!(quoted.stock, None);
        let unknown = page
            .rows
            .iter()
            .find(|row| row.name == "Unknown Item")
            .unwrap();
        assert_eq!(unknown.price, None);
        assert_eq!(unknown.stock, None);

        let eu = source.market(Some("eu".to_owned())).unwrap();
        assert_eq!(eu.region.as_deref(), Some("EU"));
        assert_eq!(eu.saved_region.as_deref(), Some("NA"));
        assert_eq!(eu.rows.len(), 1);
        assert_eq!(eu.rows[0].price, Some(1200));
        assert!(eu.quote_note().contains("saved region is NA"));
    }

    #[test]
    fn market_without_a_cache_is_ready_and_empty() {
        let folder = tempfile::tempdir().unwrap();
        let source = ProfilePlanner::new(
            folder.path().to_path_buf(),
            folder.path().join("missing.sqlite3"),
        );
        let page = source.market(None).unwrap();
        assert!(page.state.is_ready());
        assert_eq!(page.region.as_deref(), Some("NA"));
        assert!(page.rows.is_empty());
        assert!(page.basis.contains("No cached"));
    }

    #[test]
    fn imperial_reads_exact_cached_quotes_and_keeps_unknown_stock_unknown() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("profile");
        std::fs::create_dir_all(&root).unwrap();
        write_cp_import(&root, 500);
        let history = root.join("loot-history.sqlite3");
        let (item_id, item_name) = cooking_material();
        {
            vision_store::Store::open(&history).unwrap();
            let book = vision_planners::price_book::PriceBook::open(&history).unwrap();
            book.update_market(
                &json!([{"name": item_name, "price": 100, "id": item_id}]),
                "NA",
                true,
            )
            .unwrap();
        }
        let source = ProfilePlanner::new(root, history.clone());
        let page = source.imperial(1000).unwrap();
        assert!(page.state.is_ready());
        assert_eq!(page.mastery, 1000);
        assert_eq!(page.cp, Some(500));
        assert_eq!(page.daily_boxes, Some(250));
        assert_eq!(page.quote_count, 1);
        assert_eq!(page.quote_region.as_deref(), Some("NA"));
        assert!(!page.rows.is_empty());
        let best = page.best_buy().expect("the bought box is fully priced");
        assert!(best.cost.is_some());
        assert_eq!(best.stock, None, "a base quote has no stock value");
        assert!(!best.in_stock);
        assert!(page.best_buy_in_stock().is_none());
        assert!(page.actual_deliveries.is_none());
        assert!(page.basis.contains("not actual deliveries"));
        assert!(page.potential_total(best).is_some());
    }

    #[test]
    fn imperial_without_a_ledger_or_import_stays_ready_with_daily_unknown() {
        let folder = tempfile::tempdir().unwrap();
        let source = ProfilePlanner::new(
            folder.path().to_path_buf(),
            folder.path().join("missing.sqlite3"),
        );
        let page = source.imperial(0).unwrap();
        assert!(page.state.is_ready());
        assert!(!page.rows.is_empty());
        assert_eq!(page.quote_count, 0);
        assert_eq!(page.daily_boxes, None);
        assert!(page.best_buy().is_none());
        if let Some(craft) = page.best_craft() {
            assert!(
                craft.cost.is_some(),
                "a ranked craft route is never itself unpriced"
            );
            assert_eq!(page.potential_total(craft), None);
        }
    }
}
