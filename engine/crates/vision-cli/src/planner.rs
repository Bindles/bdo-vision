//! `vision planner` — the shared native planner host.
//!
//! The planner opens one native window. Big Drops reads the ledger; CP
//! Intelligence reads the imported `planner-state.json` and cached market quotes,
//! and lets the user edit its target and byproduct counts in memory. All profile
//! and quote access happens on the window's loader thread through
//! `vision_planners`; the UI never opens SQLite, reads the CP catalog, captures
//! pixels or writes a file. The Market view has one explicit live action: it
//! fetches Arsha base quotes for the visible cached IDs and writes only the
//! shared quote cache. A missing ledger or import is shown as unavailable, never
//! as zero, and an edit is never saved to the profile.

mod market_refresh;

use anyhow::{Context, Result};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use vision_store::{Profile, ProfileLock};
use vision_ui::planner::{
    BigDropsPage, CpPage, CpProduct, CpQuote, FairyFind, FairyPage, GearPage, ImperialPage,
    MarketPage, PlannerOptions, PlannerSource, WorkermanPage,
};

/// The browser's default market sale retention. The native view has no quote
/// editor yet, so it uses the same documented default rather than invent a tax
/// rate. The cash ordering is unaffected by this factor.
const CP_SALE_RETENTION: f64 = 0.845;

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
        let Some(state) = state else {
            return Ok(CpPage::unavailable(
                "No imported planner state. Export native state from CP Intelligence, then run vision import-state.",
            ));
        };
        let mut page = CpPage::from_state_with_curve(&state, &cp_products(), &cp_curve());
        if !page.state.is_ready() {
            return Ok(page);
        }
        match cp_quotes(&self.history) {
            Ok(quotes) => page.apply_quotes(quotes),
            Err(error) => page.set_quote_error(error),
        }
        Ok(page)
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

    /// Read the imported `vision-gear-v1` builds. The state file is already
    /// sanitized by `vision import-state`; this view re-parses only the shape it
    /// displays and never opens the ledger or a quote cache.
    fn gear(&self) -> std::result::Result<GearPage, String> {
        let state = vision_planners::native_state::load(&self.root)
            .map_err(|error| format!("planner state: {error}"))?;
        let Some(state) = state else {
            return Ok(GearPage::unavailable(
                "No imported planner state. Export native state from Gear Studio, then run vision import-state.",
            ));
        };
        let Some(gear) = state.get("gear") else {
            return Ok(GearPage::unavailable(
                "The imported state has no gear builds. Export native state from Gear Studio, then run vision import-state.",
            ));
        };
        Ok(GearPage::from_gear(gear))
    }

    /// Build the bundled Fairy desk. The catalog is always available; recorded
    /// finds are accepted loot grouped by exact item and filtered through the
    /// shared Big Drops Treasure catalog. A missing or unreadable ledger leaves
    /// the finds empty with a visible note, never a zero that looks measured.
    fn fairy(&self) -> std::result::Result<FairyPage, String> {
        let (totals, note) = match vision_planners::profile::treasure_totals(&self.history) {
            Ok(Some(rows)) => {
                let note = rows
                    .is_empty()
                    .then_some("No accepted loot is recorded yet; finds are empty.".to_owned());
                (rows, note)
            }
            Ok(None) => (
                Vec::new(),
                Some("No profile ledger yet; recorded finds are empty.".to_owned()),
            ),
            Err(error) => (
                Vec::new(),
                Some(format!(
                    "Recorded finds unavailable: {error}; the catalog is still shown."
                )),
            ),
        };
        let treasures = vision_planners::big_drops::catalog()
            .iter()
            .map(|entry| json!({"item": entry.item, "category": entry.category}))
            .collect::<Vec<_>>();
        let recorded = vision_planners::fairy::recorded_treasure(&totals, &treasures)
            .into_iter()
            .map(|find| FairyFind {
                item: find.item,
                quantity: find.quantity,
            })
            .collect();
        FairyPage::from_catalog(vision_planners::assets::fairy(), recorded, note)
    }

    /// Read the cached Workerman reference and model each job from the imported
    /// CP plan and cached quotes. No network, no profile write and no OCR.
    fn workerman(&self) -> std::result::Result<WorkermanPage, String> {
        let reference = match vision_planners::workerman::cached_reference(&self.root) {
            Ok(reference) => reference,
            Err(error) => {
                return Ok(WorkermanPage::unavailable(format!(
                    "{error}. Refresh the Workerman reference in the Python app, then retry."
                )));
            }
        };
        let state = vision_planners::native_state::load(&self.root)
            .map_err(|error| format!("planner state: {error}"))?;
        let has_state = state.is_some();
        let cp_plan = state
            .as_ref()
            .and_then(|state| state.get("cp_plan"))
            .filter(|plan| !plan.is_null());
        let (quotes, quote_note) = workerman_quotes(&self.history);
        let (report, cp_message) = if !has_state {
            (
                None,
                Some(
                    "No imported CP state. Import CP Intelligence state to model payback."
                        .to_owned(),
                ),
            )
        } else if let Some(plan) = cp_plan {
            let shape_ok = plan.get("cp").and_then(Value::as_i64).is_some()
                && plan.get("percent").and_then(Value::as_f64).is_some()
                && plan.get("target").and_then(Value::as_i64).is_some();
            if !shape_ok {
                (
                    None,
                    Some(
                        "Imported CP plan is invalid. Import CP Intelligence state again."
                            .to_owned(),
                    ),
                )
            } else {
                match vision_planners::cp::calculate(plan, &quotes) {
                    Ok(report) => (Some(report), None),
                    Err(error) => (
                        None,
                        Some(format!(
                            "Imported CP plan is invalid ({error}). Import CP Intelligence state again."
                        )),
                    ),
                }
            }
        } else {
            (
                None,
                Some(
                    "Imported planner state has no CP plan. Import CP Intelligence state to model payback."
                        .to_owned(),
                ),
            )
        };
        let mut rows = Vec::new();
        for job in reference
            .get("jobs")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let modeled = report
                .as_ref()
                .map(|report| vision_planners::workerman::model_job(job, report, &quotes, None));
            let (model, error) = match modeled {
                Some(Ok(model)) => (Some(model), None),
                Some(Err(error)) => (None, Some(format!("{error}"))),
                None => (None, cp_message.clone()),
            };
            rows.push(workerman_row(job, model.as_ref(), error));
        }
        let first = rows.first();
        let note = if cp_message.is_some() {
            cp_message
        } else {
            quote_note
        };
        let revision = reference
            .get("revision")
            .and_then(Value::as_str)
            .unwrap_or("");
        let fetched = reference.get("fetchedAt").and_then(Value::as_f64);
        let fetched_label = fetched
            .map(|value| format!("{value:.0}"))
            .unwrap_or_else(|| "unknown".to_owned());
        let basis = if revision.is_empty() {
            "Cached Workerman reference".to_owned()
        } else {
            format!(
                "Cached Workerman reference · revision {} · fetched {fetched_label}",
                &revision[..revision.len().min(8)]
            )
        };
        Ok(WorkermanPage::from_snapshot(&json!({
            "state": "ready",
            "revision": revision,
            "fetched_at": fetched,
            "cp": report.as_ref().and_then(|report| report.get("cp")),
            "target": report.as_ref().and_then(|report| report.get("target")),
            "payback": first.and_then(|row| row.get("break_even_days")),
            "daily": first.and_then(|row| row.get("effective_per_day")),
            "investment": first.and_then(|row| row.get("investment")),
            "eligible": first
                .and_then(|row| row.get("eligible"))
                .and_then(Value::as_bool)
                .unwrap_or(false),
            "status": first
                .and_then(|row| row.get("status"))
                .cloned()
                .unwrap_or_else(|| json!("No supported jobs in the cached reference.")),
            "basis": basis,
            "note": note,
            "rows": rows,
        })))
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

    /// Fetch live base quotes for the visible cached IDs and write them through
    /// the shared cache writer. The profile lock is taken only for the write, so
    /// a long provider lookup does not block the Python app. A failed lookup or
    /// a missing quote leaves the old cache and every unknown price untouched.
    fn refresh_market(&self, region: String, ids: Vec<i64>) -> std::result::Result<usize, String> {
        let region = region.trim().to_uppercase();
        if region != "NA" && region != "EU" {
            return Err("Choose NA or EU for market quotes".to_owned());
        }
        let mut ids = ids
            .into_iter()
            .filter(|id| (1..10_000_000).contains(id))
            .collect::<Vec<_>>();
        ids.sort_unstable();
        ids.dedup();
        if ids.is_empty() {
            return Ok(0);
        }
        if ids.len() > 512 {
            return Err("Live refresh supports up to 512 cached items".to_owned());
        }
        let quotes = market_refresh::fetch_quotes(&region, &ids)?;
        if quotes.is_empty() {
            return Ok(0);
        }
        let _lock = ProfileLock::acquire(&self.root).map_err(|_| {
            "Profile is in use by another app; close it and retry the live refresh.".to_owned()
        })?;
        market_refresh::store_quotes(&self.history, &region, &quotes)
    }
}

fn workerman_quotes(history: &Path) -> (vision_planners::loot::Quotes, Option<String>) {
    use vision_planners::loot::Quotes;
    if !history.is_file() {
        return (
            Quotes::default(),
            Some(
                "No profile ledger; modeled income stays unknown until cached quotes exist."
                    .to_owned(),
            ),
        );
    }
    let book = match vision_planners::price_book::PriceBook::open_readonly(history) {
        Ok(book) => book,
        Err(error) => {
            return (
                Quotes::default(),
                Some(format!(
                    "Quote cache unavailable: {error}; modeled income stays unknown."
                )),
            );
        }
    };
    match book.all(None) {
        Ok(quotes) => (quotes, None),
        Err(error) => (
            Quotes::default(),
            Some(format!(
                "Quote cache unavailable: {error}; modeled income stays unknown."
            )),
        ),
    }
}

fn workerman_row(job: &Value, model: Option<&Value>, error: Option<String>) -> Value {
    let object = job.as_object();
    let mut row = json!({
        "id": object.and_then(|job| job.get("id")).cloned().unwrap_or(Value::Null),
        "name": object.and_then(|job| job.get("name")).cloned().unwrap_or(Value::Null),
        "town": object.and_then(|job| job.get("town")).cloned().unwrap_or(Value::Null),
        "connection_cp": object.and_then(|job| job.get("connectionCp")).cloned().unwrap_or(Value::Null),
        "distance": object.and_then(|job| job.get("distance")).cloned().unwrap_or(Value::Null),
        "workload": object.and_then(|job| job.get("workload")).cloned().unwrap_or(Value::Null),
        "outputs": [],
        "cycle_minutes": Value::Null,
        "cycles_per_day": Value::Null,
        "gross_per_day": Value::Null,
        "net_per_day": Value::Null,
        "effective_per_day": Value::Null,
        "required_cp": Value::Null,
        "minimum_target": Value::Null,
        "eligible": false,
        "investment": Value::Null,
        "break_even_days": Value::Null,
        "status": Value::Null,
        "error": error,
    });
    let Some(model) = model else {
        return row;
    };
    let outputs = model
        .get("outputs")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .map(|output| {
                    json!({
                        "name": output.get("name").cloned().unwrap_or(Value::Null),
                        "per_day": output.get("perDay").cloned().unwrap_or(Value::Null),
                        "gross": output.get("gross").cloned().unwrap_or(Value::Null),
                    })
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    row["outputs"] = Value::Array(outputs);
    for (target, source) in [
        ("cycle_minutes", "cycleMinutes"),
        ("cycles_per_day", "cyclesPerDay"),
        ("gross_per_day", "grossPerDay"),
        ("net_per_day", "netPerDay"),
        ("effective_per_day", "effectivePerDay"),
        ("required_cp", "requiredCp"),
        ("minimum_target", "minimumTarget"),
        ("investment", "investment"),
        ("break_even_days", "breakEvenDays"),
        ("status", "status"),
    ] {
        if let Some(value) = model.get(source) {
            row[target] = value.clone();
        }
    }
    if let Some(value) = model.get("eligible") {
        row["eligible"] = value.clone();
    }
    row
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

/// Read the exact cached cash routes for the three CP byproducts. A missing
/// ledger is an unpriced profile, not an error. A present cache that cannot be
/// read is an error, and the page then keeps every price unknown instead of
/// using a partial quote set. No network request and no schema write happens.
fn cp_quotes(history: &Path) -> std::result::Result<BTreeMap<String, CpQuote>, String> {
    if !history.is_file() {
        return Ok(BTreeMap::new());
    }
    let book = vision_planners::price_book::PriceBook::open_readonly(history)
        .map_err(|error| format!("quote cache: {error}"))?;
    let quotes = book
        .all(None)
        .map_err(|error| format!("quote cache: {error}"))?;
    let mut priced = BTreeMap::new();
    for product in vision_planners::assets::cp()["products"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let Some(key) = product["key"].as_str().filter(|key| !key.is_empty()) else {
            continue;
        };
        let mut best: Option<CpQuote> = None;
        for reward in product["rewards"].as_array().into_iter().flatten() {
            let Some(reward) = reward.as_array() else {
                continue;
            };
            let Some(item) = reward.first().and_then(|value| value.as_str()) else {
                continue;
            };
            let Some(units) = reward.get(1).and_then(|value| value.as_i64()) else {
                continue;
            };
            if units <= 0 {
                continue;
            }
            let Some(quote) = quotes.get(item) else {
                continue;
            };
            let Some(unit_price) = quote
                .get("unit_price")
                .and_then(|value| value.as_i64())
                .filter(|price| (1..=1_000_000_000_000).contains(price))
            else {
                continue;
            };
            if quote.get("price_basis").and_then(|value| value.as_str()) == Some("npc_vendor") {
                continue;
            }
            let per_batch = unit_price as f64 * units as f64 * CP_SALE_RETENTION;
            if !per_batch.is_finite() || per_batch <= 0.0 {
                continue;
            }
            if best
                .as_ref()
                .is_some_and(|current| current.per_batch >= per_batch)
            {
                continue;
            }
            best = Some(CpQuote {
                per_batch,
                cash_route: item.to_owned(),
                source: quote
                    .get("source")
                    .and_then(|value| value.as_str())
                    .unwrap_or("Cached market quote")
                    .to_owned(),
                region: quote
                    .get("region")
                    .and_then(|value| value.as_str())
                    .unwrap_or("")
                    .to_owned(),
            });
        }
        if let Some(best) = best {
            priced.insert(key.to_owned(), best);
        }
    }
    Ok(priced)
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
    println!(
        "planner: local Big Drops, CP, Imperial, Market, Fairy, Gear and Workerman views; Market live refresh is explicit"
    );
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

    fn workerman_reference() -> serde_json::Value {
        serde_json::json!({
            "schema": 1,
            "source": "https://github.com/shrddr/workermanjs",
            "revision": "0123456789abcdef0123456789abcdef01234567",
            "fetchedAt": 1_700_000_000.0,
            "jobs": [{
                "id": "1",
                "name": "Wheat · Wheat",
                "town": "Velia",
                "townKey": "1",
                "connectionCp": 2,
                "path": ["1"],
                "distance": 180.0,
                "workload": 200.0,
                "samples": 10,
                "outputs": [{"id": "1", "name": "Wheat", "quantity": 2.0, "giant": 3.0}]
            }]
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
    fn the_source_prices_the_mixed_plan_from_cached_quotes() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("profile");
        std::fs::create_dir_all(&root).unwrap();
        let mut state = cp_state();
        state["cp_plan"]["counts"] = serde_json::json!({
            "catalyst": 750_000,
            "witch": 0,
            "leaf": 20
        });
        std::fs::write(
            vision_planners::native_state::path(&root),
            serde_json::to_string(&state).unwrap(),
        )
        .unwrap();
        let history = root.join("loot-history.sqlite3");
        let book = vision_planners::price_book::PriceBook::open(&history).unwrap();
        book.update_market(
            &serde_json::json!([
                {"name": "Powder of Darkness", "price": 100_000},
                {"name": "Beer", "price": 2_000},
                {"name": "Special Pepper Seed", "price": 5_000}
            ]),
            "NA",
            true,
        )
        .unwrap();
        let source = ProfilePlanner::new(root.clone(), history);
        let page = source.cp().unwrap();
        assert!(page.state.is_ready());
        assert_eq!(page.quote_region.as_deref(), Some("NA"));
        assert!(page.quote_error.is_none());
        assert_eq!(
            page.counts[0].quote.as_ref().unwrap().cash_route,
            "Powder of Darkness"
        );
        assert_eq!(
            page.counts[0].quote.as_ref().unwrap().per_batch,
            100_000.0 * 200.0 * CP_SALE_RETENTION
        );
        assert_eq!(
            page.counts[2].quote.as_ref().unwrap().per_batch,
            5_000.0 * 4.0 * CP_SALE_RETENTION
        );
        assert_eq!(
            page.counts[0].market_value,
            Some(75_000.0 * 100_000.0 * 200.0 * CP_SALE_RETENTION)
        );
        assert_eq!(
            page.counts[2].market_value,
            Some(1.0 * 5_000.0 * 4.0 * CP_SALE_RETENTION)
        );
        let plan = page.mixed_plan().unwrap();
        assert!(plan.counts_complete);
        assert!(plan.economic_order);
        assert!(plan.cash_value.is_some());
        assert_eq!(plan.short_batches, Some(0));
        assert_eq!(plan.rows[0].key, "leaf");
        assert_eq!(plan.rows[2].key, "catalyst");
        assert_eq!(
            plan.rows[0].batches, 1,
            "the cheapest whole batch is spent first"
        );
        assert_eq!(plan.rows[2].batches, plan.required_batches - 1);
        assert_eq!(
            page.payback().expect("the target plan payback").cash_value,
            plan.cash_value
        );
        assert!(
            page.quote_note().contains("NA"),
            "the header names the cached region"
        );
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

    #[test]
    fn fairy_without_a_ledger_shows_the_catalog_and_says_finds_are_empty() {
        let folder = tempfile::tempdir().unwrap();
        let history = folder.path().join("missing.sqlite3");
        let source = ProfilePlanner::new(folder.path().to_path_buf(), history.clone());
        let page = source.fairy().unwrap();
        assert!(page.state.is_ready());
        assert_eq!(page.treasures.len(), 12);
        assert!(page.parts_count() >= 48);
        assert!(page.recorded.is_empty());
        assert!(
            page.recorded_note
                .as_deref()
                .is_some_and(|note| note.contains("No profile ledger"))
        );
        assert!(!history.exists(), "a catalog read must not create a ledger");
    }

    #[test]
    fn fairy_counts_only_recorded_treasure_family_finds() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().to_path_buf();
        let history = root.join("loot-history.sqlite3");
        {
            let mut store = vision_store::Store::open(&history).unwrap();
            for (item, quantity) in [
                ("Archaeologist's Map Piece", 2),
                ("Archaeologist's Map Piece", 1),
                ("Black Stone", 9),
            ] {
                store
                    .add(
                        item,
                        quantity,
                        "OCR",
                        "s1",
                        "Drop",
                        Some("2026-12-09T10:00:00+00:00"),
                    )
                    .unwrap();
            }
        }
        let source = ProfilePlanner::new(root, history);
        let page = source.fairy().unwrap();
        assert!(page.state.is_ready());
        assert_eq!(page.recorded.len(), 1);
        assert_eq!(page.recorded[0].item, "Archaeologist's Map Piece");
        assert_eq!(page.recorded[0].quantity, 3);
        assert_eq!(page.recorded_units(), 3);
        assert!(page.recorded_note.is_none());
        assert!(page.basis.contains("1 recorded treasure families"));
    }

    #[test]
    fn workerman_reads_the_cached_reference_and_keeps_unpriced_income_unknown() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("profile");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            vision_planners::workerman::reference_path(&root),
            serde_json::to_string(&workerman_reference()).unwrap(),
        )
        .unwrap();
        std::fs::write(
            vision_planners::native_state::path(&root),
            serde_json::to_string(&cp_state()).unwrap(),
        )
        .unwrap();
        let history = root.join("loot-history.sqlite3");
        let source = ProfilePlanner::new(root.clone(), history.clone());
        let page = source.workerman().unwrap();
        assert!(page.state.is_ready());
        assert_eq!(page.cp, Some(490));
        assert_eq!(page.target, Some(500));
        assert_eq!(page.rows.len(), 1);
        let row = &page.rows[0];
        assert_eq!(row.name, "Wheat · Wheat");
        assert_eq!(row.town, "Velia");
        assert_eq!(row.connection_cp, Some(2));
        assert_eq!(row.effective_per_day, None);
        assert_eq!(row.break_even_days, None);
        assert_eq!(row.error, None);
        assert_eq!(page.priced_count(), 0);
        assert!(
            page.note
                .as_deref()
                .is_some_and(|note| note.contains("No profile ledger"))
        );
        assert!(
            !history.exists(),
            "a Workerman read must not create the ledger"
        );
    }

    #[test]
    fn workerman_without_a_cached_reference_is_unavailable() {
        let folder = tempfile::tempdir().unwrap();
        let source = ProfilePlanner::new(
            folder.path().to_path_buf(),
            folder.path().join("missing.sqlite3"),
        );
        let page = source.workerman().unwrap();
        assert!(matches!(
            page.state,
            vision_ui::planner::PageState::Unavailable(_)
        ));
    }

    #[test]
    fn workerman_without_imported_cp_marks_each_job_unknown() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("profile");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            vision_planners::workerman::reference_path(&root),
            serde_json::to_string(&workerman_reference()).unwrap(),
        )
        .unwrap();
        let source = ProfilePlanner::new(root.clone(), root.join("loot-history.sqlite3"));
        let page = source.workerman().unwrap();
        assert!(page.state.is_ready());
        assert_eq!(page.rows.len(), 1);
        assert!(
            page.rows[0]
                .error
                .as_deref()
                .is_some_and(|error| error.contains("Import CP Intelligence state"))
        );
        assert_eq!(page.rows[0].effective_per_day, None);
        assert!(
            page.note
                .as_deref()
                .is_some_and(|note| note.contains("No imported CP state"))
        );
    }

    #[test]
    fn workerman_with_unreadable_planner_state_is_an_error() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("profile");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            vision_planners::workerman::reference_path(&root),
            serde_json::to_string(&workerman_reference()).unwrap(),
        )
        .unwrap();
        std::fs::write(vision_planners::native_state::path(&root), "{not json").unwrap();
        let source = ProfilePlanner::new(root.clone(), root.join("loot-history.sqlite3"));
        let error = source.workerman().unwrap_err();
        assert!(error.contains("planner state"), "{error}");
    }

    #[test]
    fn workerman_with_an_invalid_cp_plan_does_not_use_defaults() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("profile");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            vision_planners::workerman::reference_path(&root),
            serde_json::to_string(&workerman_reference()).unwrap(),
        )
        .unwrap();
        let mut state = cp_state();
        state["cp_plan"]["cp"] = serde_json::json!(999);
        std::fs::write(
            vision_planners::native_state::path(&root),
            serde_json::to_string(&state).unwrap(),
        )
        .unwrap();
        let source = ProfilePlanner::new(root.clone(), root.join("loot-history.sqlite3"));
        let page = source.workerman().unwrap();
        assert!(page.state.is_ready());
        assert_eq!(page.cp, None);
        assert_eq!(page.target, None);
        assert_eq!(page.rows.len(), 1);
        assert!(
            page.rows[0]
                .error
                .as_deref()
                .is_some_and(|error| error.contains("invalid"))
        );
        assert_eq!(page.rows[0].effective_per_day, None);
        assert!(
            page.note
                .as_deref()
                .is_some_and(|note| note.contains("invalid"))
        );
    }

    #[test]
    fn workerman_with_an_invalid_cache_is_unavailable() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("profile");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            vision_planners::workerman::reference_path(&root),
            "{not json",
        )
        .unwrap();
        let source = ProfilePlanner::new(root.clone(), root.join("loot-history.sqlite3"));
        let page = source.workerman().unwrap();
        assert!(matches!(
            page.state,
            vision_ui::planner::PageState::Unavailable(_)
        ));
    }
}
