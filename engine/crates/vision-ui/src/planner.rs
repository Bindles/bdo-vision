//! Shared native planner host and its views.
//!
//! The host owns navigation, focus, selection and scrolling. A [`PlannerSource`]
//! supplies one [`PlannerPage`] per view; the window never opens SQLite or reads
//! a profile. A view displays only values that its source supplies. The CP view
//! also holds local target and count inputs: they change only the loaded page and
//! never write a profile. A missing value, time, count, price or ledger stays
//! visibly unknown and never becomes a zero.

use crate::UiError;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

mod gear_view;
mod home_view;
mod workerman_view;
pub use gear_view::{GearBuild, GearItem, GearPage, slot_label};
pub use home_view::{
    HomeCaptureClock, HomeDetailLine, HomeMilestone, HomePage, HomeReaderHealth, HomeSession,
    HomeTone, HomeTotals, format_duration,
};
pub use workerman_view::{WorkermanPage, WorkermanRow};

/// The planner view that has a native renderer. Each new view also needs its
/// page type, source method, layout and paint branch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlannerSection {
    Home,
    BigDrops,
    Cp,
    Imperial,
    Market,
    Fairy,
    Gear,
    Workerman,
}

impl PlannerSection {
    pub const ALL: [Self; 8] = [
        Self::Home,
        Self::BigDrops,
        Self::Cp,
        Self::Imperial,
        Self::Market,
        Self::Fairy,
        Self::Gear,
        Self::Workerman,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Home => "Home",
            Self::BigDrops => "Big Drops",
            Self::Cp => "CP Intelligence",
            Self::Imperial => "Imperial",
            Self::Market => "Market",
            Self::Fairy => "Fairy Codex",
            Self::Gear => "Gear Studio",
            Self::Workerman => "Workerman",
        }
    }

    pub fn index(self) -> usize {
        match self {
            Self::Home => 0,
            Self::BigDrops => 1,
            Self::Cp => 2,
            Self::Imperial => 3,
            Self::Market => 4,
            Self::Fairy => 5,
            Self::Gear => 6,
            Self::Workerman => 7,
        }
    }

    /// Move one view, clamped to the ends. The host has no wrap-around.
    pub fn next(self, delta: isize) -> Self {
        let index = (self.index() as isize + delta).clamp(0, Self::ALL.len() as isize - 1);
        Self::ALL[index as usize]
    }
}

/// The load state of one planner page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageState {
    Loading,
    Ready,
    Unavailable(String),
}

impl PageState {
    pub fn is_ready(&self) -> bool {
        matches!(self, Self::Ready)
    }
}

/// One accepted journal entry. Prices are whole silver or absent; a non-whole
/// or non-finite value is treated as unknown rather than rounded.
#[derive(Debug, Clone, PartialEq)]
pub struct BigDropRow {
    pub id: i64,
    pub at: String,
    pub item: String,
    pub quantity: i64,
    pub category: String,
    pub detail: String,
    pub source: String,
    pub session_id: Option<String>,
    pub observed_seconds: Option<f64>,
    pub unit_price: Option<i64>,
    pub value: Option<i64>,
    pub price_source: String,
    pub lifetime_units: Option<i64>,
}

/// One retrospective heat rating. `score` is 0–100 and describes recorded
/// outcomes only; `on_fire` never claims that future drop odds changed.
#[derive(Debug, Clone, PartialEq)]
pub struct BigDropHeat {
    pub title: String,
    pub score: i64,
    pub ratio: Option<f64>,
    pub basis: String,
    pub note: String,
    pub message: String,
    pub on_fire: bool,
}

/// The prior same-spot sample behind a heat rating. All three values stay
/// measured; zero runs is an empty sample, not a global rate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BigDropBaseline {
    pub runs: i64,
    pub seconds: f64,
    pub hits: i64,
}

/// One personal-rarity row. A personal pace is present only after the Python
/// sample gates: at least 3 eligible runs, 2 observed hours and 3 events. Only
/// the fields the shelf shows are parsed; the snapshot may carry more context.
#[derive(Debug, Clone, PartialEq)]
pub struct BigDropComparison {
    pub item: String,
    pub lifetime_units: i64,
    pub personal_hours_per_event: Option<f64>,
    pub sample_events: i64,
}

/// The read-only Big Drops page. `entries` stays in the journal's order, which
/// is newest first. `latest` comes from the same journal contract, so the
/// summary does not depend on that order. Heat and comparisons are absent on a
/// journal-only fixture and required by [`BigDropsPage::from_snapshot`].
#[derive(Debug, Clone, PartialEq)]
pub struct BigDropsPage {
    pub state: PageState,
    pub entries: Vec<BigDropRow>,
    pub latest: Option<BigDropRow>,
    pub lifetime_events: Option<i64>,
    pub lifetime_units: Option<i64>,
    pub basis: String,
    pub heat: Option<BigDropHeat>,
    pub baseline: Option<BigDropBaseline>,
    pub comparisons: Vec<BigDropComparison>,
    pub session_id: Option<String>,
    pub observed_seconds: Option<f64>,
    pub current_events: Option<i64>,
    pub current_units: Option<i64>,
}

impl Default for BigDropsPage {
    fn default() -> Self {
        Self::loading()
    }
}

impl BigDropsPage {
    pub fn loading() -> Self {
        Self {
            state: PageState::Loading,
            entries: Vec::new(),
            latest: None,
            lifetime_events: None,
            lifetime_units: None,
            basis: String::new(),
            heat: None,
            baseline: None,
            comparisons: Vec::new(),
            session_id: None,
            observed_seconds: None,
            current_events: None,
            current_units: None,
        }
    }

    pub fn unavailable(message: impl Into<String>) -> Self {
        Self {
            state: PageState::Unavailable(message.into()),
            entries: Vec::new(),
            latest: None,
            lifetime_events: None,
            lifetime_units: None,
            basis: String::new(),
            heat: None,
            baseline: None,
            comparisons: Vec::new(),
            session_id: None,
            observed_seconds: None,
            current_events: None,
            current_units: None,
        }
    }

    /// Parse the exact object returned by `vision_planners::big_drops::journal`.
    /// A malformed contract is an error so the view can say unavailable instead
    /// of presenting a partial journal as complete.
    pub fn from_journal(value: &Value) -> Result<Self, String> {
        let object = value
            .as_object()
            .ok_or_else(|| "the journal is not an object".to_owned())?;
        let entries = object
            .get("entries")
            .and_then(Value::as_array)
            .ok_or_else(|| "the journal entries are missing".to_owned())?;
        let lifetime_events = required_i64(object, "lifetime_events")?;
        let lifetime_units = required_i64(object, "lifetime_units")?;
        let basis = required_text(object, "basis")?;
        let mut rows = Vec::with_capacity(entries.len());
        for (index, entry) in entries.iter().enumerate() {
            rows.push(
                BigDropRow::from_json(entry).map_err(|error| format!("entry {index}: {error}"))?,
            );
        }
        let latest = match object.get("latest") {
            Some(Value::Null) if rows.is_empty() => None,
            Some(Value::Null) => return Err("latest is null but entries are not empty".to_owned()),
            Some(value) => {
                Some(BigDropRow::from_json(value).map_err(|error| format!("latest: {error}"))?)
            }
            None => return Err("latest is missing".to_owned()),
        };
        Ok(Self {
            state: PageState::Ready,
            entries: rows,
            latest,
            lifetime_events: Some(lifetime_events),
            lifetime_units: Some(lifetime_units),
            basis,
            heat: None,
            baseline: None,
            comparisons: Vec::new(),
            session_id: None,
            observed_seconds: None,
            current_events: None,
            current_units: None,
        })
    }

    /// Parse the full read-only snapshot. The journal contract is unchanged;
    /// heat, baseline and comparisons are required here, so a partial response
    /// says unavailable instead of drawing a default `SPARK` as measured data.
    pub fn from_snapshot(value: &Value) -> Result<Self, String> {
        let mut page = Self::from_journal(value)?;
        let object = value
            .as_object()
            .ok_or_else(|| "the snapshot is not an object".to_owned())?;
        page.heat = Some(BigDropHeat::from_json(
            object
                .get("heat")
                .ok_or_else(|| "heat is missing".to_owned())?,
        )?);
        page.baseline = Some(BigDropBaseline::from_json(
            object
                .get("baseline")
                .ok_or_else(|| "baseline is missing".to_owned())?,
        )?);
        let comparisons = object
            .get("comparisons")
            .and_then(Value::as_array)
            .ok_or_else(|| "comparisons are missing".to_owned())?;
        page.comparisons = comparisons
            .iter()
            .enumerate()
            .map(|(index, row)| {
                BigDropComparison::from_json(row)
                    .map_err(|error| format!("comparison {index}: {error}"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        page.session_id = optional_text(object, "session_id");
        page.observed_seconds = optional_measure(object, "observed_seconds");
        page.current_events = optional_count(object, "current_events");
        page.current_units = optional_count(object, "current_units");
        Ok(page)
    }

    pub fn latest(&self) -> Option<&BigDropRow> {
        self.latest.as_ref()
    }

    /// Owned trophies first, then observed catalog samples. No row without a
    /// measured personal sample can look like a global rarity rank.
    pub fn rarity_rows(&self, limit: usize) -> Vec<&BigDropComparison> {
        let mut rows: Vec<&BigDropComparison> = self
            .comparisons
            .iter()
            .filter(|row| row.lifetime_units > 0 || row.personal_hours_per_event.is_some())
            .collect();
        rows.sort_by_key(|row| row.lifetime_units == 0);
        rows.truncate(limit);
        rows
    }
}

impl BigDropHeat {
    fn from_json(value: &Value) -> Result<Self, String> {
        let object = value
            .as_object()
            .ok_or_else(|| "heat is not an object".to_owned())?;
        let score = required_i64(object, "score")?;
        if !(0..=100).contains(&score) {
            return Err("heat score is outside 0–100".to_owned());
        }
        Ok(Self {
            title: required_text(object, "title")?,
            score,
            ratio: optional_measure(object, "ratio"),
            basis: required_text(object, "basis")?,
            note: required_text(object, "note")?,
            message: required_text(object, "message")?,
            on_fire: object
                .get("on_fire")
                .and_then(Value::as_bool)
                .ok_or_else(|| "on_fire is missing".to_owned())?,
        })
    }
}

impl BigDropBaseline {
    fn from_json(value: &Value) -> Result<Self, String> {
        let object = value
            .as_object()
            .ok_or_else(|| "baseline is not an object".to_owned())?;
        Ok(Self {
            runs: required_i64(object, "runs")?,
            seconds: required_measure(object, "seconds")?,
            hits: required_i64(object, "hits")?,
        })
    }
}

impl BigDropComparison {
    fn from_json(value: &Value) -> Result<Self, String> {
        let object = value
            .as_object()
            .ok_or_else(|| "the comparison is not an object".to_owned())?;
        Ok(Self {
            item: required_text(object, "item")?,
            lifetime_units: required_i64(object, "lifetime_units")?,
            personal_hours_per_event: optional_measure(object, "personal_hours_per_event"),
            sample_events: required_i64(object, "sample_events")?,
        })
    }
}

/// A non-negative finite measurement. Zero is a real measurement for elapsed
/// seconds; an absent or invalid value stays `None`.
fn optional_measure(object: &Map<String, Value>, field: &str) -> Option<f64> {
    object
        .get(field)
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite() && *value >= 0.0)
}

fn required_measure(object: &Map<String, Value>, field: &str) -> Result<f64, String> {
    optional_measure(object, field).ok_or_else(|| format!("{field} is missing"))
}

fn optional_count(object: &Map<String, Value>, field: &str) -> Option<i64> {
    object
        .get(field)
        .and_then(Value::as_i64)
        .filter(|value| *value >= 0)
}

impl BigDropRow {
    fn from_json(value: &Value) -> Result<Self, String> {
        let object = value
            .as_object()
            .ok_or_else(|| "the entry is not an object".to_owned())?;
        let id = required_i64(object, "id")?;
        let at = required_text(object, "at")?;
        let item = required_text(object, "item")?;
        let quantity = required_i64(object, "quantity")?;
        let category = required_text(object, "category")?;
        let detail = required_text(object, "detail")?;
        let source = required_text(object, "source")?;
        let price_source = required_text(object, "price_source")?;
        Ok(Self {
            id,
            at,
            item,
            quantity,
            category,
            detail,
            source,
            session_id: optional_text(object, "session_id"),
            observed_seconds: object
                .get("observed_seconds")
                .and_then(Value::as_f64)
                .filter(|seconds| seconds.is_finite() && *seconds >= 0.0),
            unit_price: silver(object.get("unit_price")),
            value: silver(object.get("value")),
            price_source,
            lifetime_units: object
                .get("lifetime_units")
                .and_then(Value::as_i64)
                .filter(|units| *units >= 0),
        })
    }
}

/// One Cached Central Market row. `price` and `stock` are independent: a
/// catalog item without a quote keeps both absent, and a quote without stock
/// keeps only stock absent. `id` is absent when the cache has no exact catalog
/// identity for the quote name.
#[derive(Debug, Clone, PartialEq)]
pub struct MarketItem {
    pub id: Option<i64>,
    pub name: String,
    pub category: Option<i64>,
    pub price: Option<i64>,
    pub stock: Option<i64>,
    pub daily_volume: Option<f64>,
    pub updated_at: Option<String>,
    pub source: String,
    pub basis: String,
}

impl MarketItem {
    fn from_json(value: &Value) -> Result<Self, String> {
        let name = text(value, "name")?;
        if name.trim().is_empty() {
            return Err("market item name is empty".to_owned());
        }
        let id = whole(value.get("id")).filter(|id| *id > 0);
        let price =
            whole(value.get("price")).filter(|price| (1..=1_000_000_000_000).contains(price));
        let stock = whole(value.get("stock")).filter(|stock| *stock >= 0);
        let daily_volume = number(value.get("daily_volume")).filter(|volume| *volume >= 0.0);
        Ok(Self {
            id,
            name,
            category: whole(value.get("category")),
            price,
            stock,
            daily_volume,
            updated_at: optional_text(
                value
                    .as_object()
                    .ok_or_else(|| "market item is not an object".to_owned())?,
                "updated_at",
            ),
            source: value
                .get("source")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|source| !source.is_empty())
                .unwrap_or("No cached quote")
                .to_owned(),
            basis: value
                .get("basis")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|basis| !basis.is_empty())
                .unwrap_or("unpriced")
                .to_owned(),
        })
    }

    pub fn is_priced(&self) -> bool {
        self.price.is_some()
    }
}

/// The read-only cached market view. `region` is the displayed cache region;
/// `saved_region` is the profile's active region and can differ when the user
/// browses the other region. Switching region never changes `saved_region`.
#[derive(Debug, Clone, PartialEq)]
pub struct MarketPage {
    pub state: PageState,
    pub region: Option<String>,
    pub saved_region: Option<String>,
    pub rows: Vec<MarketItem>,
    pub basis: String,
    /// Last live-refresh status. It is shown in the footer and cleared by the
    /// next cache read, so a stale success or error never hides a new load.
    pub live_note: Option<String>,
}

impl Default for MarketPage {
    fn default() -> Self {
        Self::loading()
    }
}

impl MarketPage {
    pub fn loading() -> Self {
        Self {
            state: PageState::Loading,
            region: None,
            saved_region: None,
            rows: Vec::new(),
            basis: String::new(),
            live_note: None,
        }
    }

    pub fn unavailable(message: impl Into<String>) -> Self {
        let mut page = Self::loading();
        page.state = PageState::Unavailable(message.into());
        page
    }

    /// Build the page from the exact rows returned by `PriceBook::market_rows`.
    /// An empty region is ready and says so; it is not an error and never gains
    /// invented quotes.
    pub fn from_rows(
        saved_region: Option<String>,
        region: String,
        rows: &Value,
    ) -> Result<Self, String> {
        let region = region.trim().to_uppercase();
        if region != "NA" && region != "EU" {
            return Err("Unknown market region".to_owned());
        }
        let list = rows
            .as_array()
            .ok_or_else(|| "market rows are not an array".to_owned())?;
        let mut items = Vec::with_capacity(list.len());
        for (index, row) in list.iter().enumerate() {
            items
                .push(MarketItem::from_json(row).map_err(|error| format!("row {index}: {error}"))?);
        }
        items.sort_by(|left, right| {
            left.name
                .to_lowercase()
                .cmp(&right.name.to_lowercase())
                .then_with(|| left.id.cmp(&right.id))
        });
        let priced = items.iter().filter(|item| item.is_priced()).count();
        let basis = if items.is_empty() {
            format!(
                "No cached {region} items. Refresh quotes from Arsha or reload after the browser writes them."
            )
        } else {
            format!(
                "{priced} priced · {} unknown-price · cached {region} rows.",
                items.len() - priced
            )
        };
        Ok(Self {
            state: PageState::Ready,
            region: Some(region),
            saved_region: saved_region.map(|region| region.trim().to_uppercase()),
            rows: items,
            basis,
            live_note: None,
        })
    }

    pub fn priced_count(&self) -> usize {
        self.rows.iter().filter(|row| row.is_priced()).count()
    }

    pub fn unknown_count(&self) -> usize {
        self.rows.len().saturating_sub(self.priced_count())
    }

    pub fn quote_note(&self) -> String {
        match (&self.saved_region, &self.region) {
            (Some(saved), Some(region)) if saved != region => format!(
                "Showing cached {region}; the profile's saved region is {saved}. Region browsing does not change the profile."
            ),
            (Some(region), _) => {
                format!("Cached {region} market rows · reload reads SQLite only.")
            }
            (None, Some(region)) => format!("No saved region · showing cached {region} rows."),
            _ => "Select NA or EU to read a cached region.".to_owned(),
        }
    }

    /// Short header badge. It names the displayed cache and, when they differ,
    /// the saved region without repeating the full quote note over the controls.
    pub fn header_badge(&self) -> String {
        match (&self.region, &self.saved_region) {
            (Some(region), Some(saved)) if region != saved => {
                format!("{region} · SAVED {saved}")
            }
            (Some(region), _) => format!("{region} CACHE"),
            (None, _) => "NO CACHE".to_owned(),
        }
    }
}

/// One component of a Fairy Codex treasure. `place` is the exact source text
/// from the bundled catalog; an empty string means the catalog did not name one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FairyPart {
    pub name: String,
    pub place: String,
    pub rarity: String,
    pub kind: String,
}

/// One bundled Fairy Codex treasure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FairyTreasure {
    pub id: String,
    pub name: String,
    pub rarity: String,
    pub tag: String,
    pub benefit: String,
    pub description: String,
    pub parts: Vec<FairyPart>,
}

/// One recorded treasure-family find. This is an observation from accepted
/// loot, never a verified collection or ownership claim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FairyFind {
    pub item: String,
    pub quantity: i64,
}

/// The read-only Fairy Codex desk. The catalog is bundled and always shown;
/// `recorded` comes only from the profile's accepted loot. A missing or
/// unreadable ledger leaves the finds empty with a visible note, not zeros that
/// look like measured history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FairyPage {
    pub state: PageState,
    pub treasures: Vec<FairyTreasure>,
    pub recorded: Vec<FairyFind>,
    pub recorded_note: Option<String>,
    pub basis: String,
}

impl Default for FairyPage {
    fn default() -> Self {
        Self::loading()
    }
}

impl FairyPage {
    pub fn loading() -> Self {
        Self {
            state: PageState::Loading,
            treasures: Vec::new(),
            recorded: Vec::new(),
            recorded_note: None,
            basis: String::new(),
        }
    }

    pub fn unavailable(message: impl Into<String>) -> Self {
        Self {
            state: PageState::Unavailable(message.into()),
            treasures: Vec::new(),
            recorded: Vec::new(),
            recorded_note: None,
            basis: String::new(),
        }
    }

    /// Parse the bundled catalog and the already-filtered recorded finds. A
    /// malformed treasure is an error, so the desk never presents a partial
    /// catalog as complete. Malformed individual parts are skipped because they
    /// cannot carry a name; every accepted treasure keeps its own row.
    pub fn from_catalog(
        catalog: &Value,
        recorded: Vec<FairyFind>,
        recorded_note: Option<String>,
    ) -> Result<Self, String> {
        let rows = catalog
            .as_array()
            .ok_or_else(|| "Fairy catalog is not an array".to_owned())?;
        let mut treasures = Vec::with_capacity(rows.len());
        for (index, row) in rows.iter().enumerate() {
            let object = row
                .as_object()
                .ok_or_else(|| format!("treasure {index} is not an object"))?;
            let id = object
                .get("id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .ok_or_else(|| format!("treasure {index} has no id"))?;
            let name = object
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .ok_or_else(|| format!("treasure {index} has no name"))?;
            let mut parts = Vec::new();
            for part in object
                .get("parts")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let (name, place, rarity, kind) = match part {
                    Value::Array(values) => (
                        values.get(1).and_then(Value::as_str).unwrap_or_default(),
                        values.get(2).and_then(Value::as_str).unwrap_or_default(),
                        values.get(3).and_then(Value::as_str).unwrap_or_default(),
                        values.get(4).and_then(Value::as_str).unwrap_or_default(),
                    ),
                    Value::Object(object) => (
                        object
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or_default(),
                        object
                            .get("place")
                            .or_else(|| object.get("source"))
                            .and_then(Value::as_str)
                            .unwrap_or_default(),
                        object
                            .get("rarity")
                            .and_then(Value::as_str)
                            .unwrap_or_default(),
                        object
                            .get("kind")
                            .and_then(Value::as_str)
                            .unwrap_or_default(),
                    ),
                    _ => continue,
                };
                if name.trim().is_empty() {
                    continue;
                }
                parts.push(FairyPart {
                    name: name.trim().to_owned(),
                    place: place.trim().to_owned(),
                    rarity: rarity.trim().to_owned(),
                    kind: kind.trim().to_owned(),
                });
            }
            treasures.push(FairyTreasure {
                id: id.to_owned(),
                name: name.to_owned(),
                rarity: object
                    .get("rarity")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim()
                    .to_owned(),
                tag: object
                    .get("tag")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim()
                    .to_owned(),
                benefit: object
                    .get("benefit")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim()
                    .to_owned(),
                description: object
                    .get("desc")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim()
                    .to_owned(),
                parts,
            });
        }
        if treasures.is_empty() {
            return Err("Fairy catalog has no treasures".to_owned());
        }
        let mut clean = Vec::with_capacity(recorded.len());
        for find in recorded {
            if find.quantity <= 0 || find.item.trim().is_empty() {
                continue;
            }
            clean.push(FairyFind {
                item: find.item.trim().to_owned(),
                quantity: find.quantity,
            });
        }
        let basis = format!(
            "{} bundled treasures · {} recorded treasure families.",
            treasures.len(),
            clean.len()
        );
        Ok(Self {
            state: PageState::Ready,
            treasures,
            recorded: clean,
            recorded_note,
            basis,
        })
    }

    pub fn parts_count(&self) -> usize {
        self.treasures.iter().map(|row| row.parts.len()).sum()
    }

    pub fn recorded_units(&self) -> i64 {
        self.recorded
            .iter()
            .fold(0i64, |total, find| total.saturating_add(find.quantity))
    }
}

/// The Imperial craft type shown by the native view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImperialKind {
    Cooking,
    Alchemy,
}

impl ImperialKind {
    pub fn key(self) -> &'static str {
        match self {
            Self::Cooking => "cooking",
            Self::Alchemy => "alchemy",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Cooking => "Cooking",
            Self::Alchemy => "Alchemy",
        }
    }
}

/// The profit column used to order the native Imperial table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImperialSort {
    Buy,
    Craft,
}

impl ImperialSort {
    pub fn label(self) -> &'static str {
        match self {
            Self::Buy => "Buy profit",
            Self::Craft => "Craft profit",
        }
    }

    fn toggle(self) -> Self {
        match self {
            Self::Buy => Self::Craft,
            Self::Craft => Self::Buy,
        }
    }
}

/// One priced ingredient of an Imperial craft route.
#[derive(Debug, Clone, PartialEq)]
pub struct ImperialIngredient {
    pub name: String,
    pub quantity: i64,
    pub unit: Option<f64>,
    pub basis: String,
    pub stock: Option<f64>,
}

impl ImperialIngredient {
    fn from_json(value: &Value) -> Result<Self, String> {
        Ok(Self {
            name: text(value, "name")?,
            quantity: whole(value.get("quantity"))
                .ok_or_else(|| "ingredient quantity is missing".to_owned())?,
            unit: number(value.get("unit")),
            basis: value
                .get("basis")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .unwrap_or_else(|| "Unpriced".to_owned()),
            stock: number(value.get("stock")),
        })
    }
}

/// One Imperial ranking row. `boxes` is the whole daily allowance used for the
/// comparison; `cost` and `profit` are for that whole run, never one box. An
/// unpriced input keeps both null, and unknown stock never becomes zero.
#[derive(Debug, Clone, PartialEq)]
pub struct ImperialOption {
    pub box_id: i64,
    pub box_recipe_id: String,
    pub name: String,
    pub box_name: String,
    pub quantity: i64,
    pub boxes: i64,
    pub payout: f64,
    pub cost: Option<f64>,
    pub profit: Option<f64>,
    pub stock: Option<f64>,
    pub in_stock: bool,
    pub recipe_id: Option<String>,
    pub runs: Option<i64>,
    pub surplus: Option<f64>,
    pub ingredients: Vec<ImperialIngredient>,
}

impl ImperialOption {
    fn from_json(value: &Value) -> Result<Self, String> {
        let box_id = whole(value.get("boxId")).ok_or_else(|| "box id is missing".to_owned())?;
        let boxes = whole(value.get("boxes"))
            .filter(|boxes| *boxes > 0)
            .ok_or_else(|| "box count is missing".to_owned())?;
        let ingredients = value
            .get("ingredients")
            .and_then(Value::as_array)
            .map(|rows| {
                rows.iter()
                    .enumerate()
                    .map(|(index, row)| {
                        ImperialIngredient::from_json(row)
                            .map_err(|error| format!("ingredient {index}: {error}"))
                    })
                    .collect::<Result<Vec<_>, _>>()
            })
            .transpose()?
            .unwrap_or_default();
        Ok(Self {
            box_id,
            box_recipe_id: text(value, "boxRecipeId")?,
            name: text(value, "name")?,
            box_name: text(value, "boxName")?,
            quantity: whole(value.get("quantity"))
                .ok_or_else(|| "required quantity is missing".to_owned())?,
            boxes,
            payout: number(value.get("payout")).ok_or_else(|| "payout is missing".to_owned())?,
            cost: number(value.get("cost")),
            profit: number(value.get("profit")),
            stock: number(value.get("stock")),
            in_stock: value.get("inStock").and_then(Value::as_bool) == Some(true),
            recipe_id: value
                .get("recipeId")
                .and_then(Value::as_str)
                .map(str::to_owned),
            runs: whole(value.get("runs")),
            surplus: number(value.get("surplus")),
            ingredients,
        })
    }

    /// One box of this run. A null cost stays unpriced instead of zero.
    pub fn cost_per_box(&self) -> Option<f64> {
        self.cost
            .map(|cost| cost / self.boxes.max(1) as f64)
            .filter(|value| value.is_finite())
    }

    pub fn profit_per_box(&self) -> Option<f64> {
        self.profit
            .map(|profit| profit / self.boxes.max(1) as f64)
            .filter(|value| value.is_finite())
    }
}

/// The exact ranking arrays returned for one craft type.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ImperialKindReport {
    pub buy: Vec<ImperialOption>,
    pub craft: Vec<ImperialOption>,
    pub craft_in_stock: Vec<ImperialOption>,
}

impl ImperialKindReport {
    fn from_json(value: &Value, kind: ImperialKind) -> Result<Self, String> {
        let object = value
            .get(kind.key())
            .and_then(Value::as_object)
            .ok_or_else(|| format!("the {} rankings are missing", kind.key()))?;
        let rows = |mode: &str| -> Result<Vec<ImperialOption>, String> {
            let list = object
                .get(mode)
                .and_then(Value::as_array)
                .ok_or_else(|| format!("the {} {mode} rankings are missing", kind.key()))?;
            list.iter()
                .enumerate()
                .map(|(index, row)| {
                    ImperialOption::from_json(row)
                        .map_err(|error| format!("{} {mode} row {index}: {error}", kind.key()))
                })
                .collect()
        };
        Ok(Self {
            buy: rows("buy")?,
            craft: rows("craft")?,
            craft_in_stock: rows("craftInStock")?,
        })
    }
}

/// One table row: the same box bought or crafted. Either side can be absent
/// when the catalog has no complete route.
#[derive(Debug, Clone, PartialEq)]
pub struct ImperialRow {
    pub buy: Option<ImperialOption>,
    pub craft: Option<ImperialOption>,
}

impl ImperialRow {
    pub fn box_id(&self) -> Option<i64> {
        self.buy
            .as_ref()
            .or(self.craft.as_ref())
            .map(|row| row.box_id)
    }

    pub fn box_recipe_id(&self) -> &str {
        self.buy
            .as_ref()
            .or(self.craft.as_ref())
            .map(|row| row.box_recipe_id.as_str())
            .unwrap_or("")
    }

    pub fn name(&self) -> &str {
        self.buy
            .as_ref()
            .or(self.craft.as_ref())
            .map(|row| row.name.as_str())
            .unwrap_or("")
    }

    pub fn box_name(&self) -> &str {
        self.buy
            .as_ref()
            .or(self.craft.as_ref())
            .map(|row| row.box_name.as_str())
            .unwrap_or("")
    }

    pub fn profit(&self, sort: ImperialSort) -> Option<f64> {
        match sort {
            ImperialSort::Buy => self.buy.as_ref().and_then(|row| row.profit),
            ImperialSort::Craft => self.craft.as_ref().and_then(|row| row.profit),
        }
    }
}

/// The local draft for the Imperial mastery field. It mirrors the CP numeric
/// draft: the first digit replaces the old value, and an out-of-range draft is
/// visible but never applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImperialEdit {
    pub text: String,
    pub caret: usize,
    pub fresh: bool,
    pub rejected: bool,
}

/// The Imperial comparison page. It holds both craft-type reports and filters
/// them locally, so changing type, Guru-only or sort never reads a file again.
/// `rank_boxes` is at least one for per-box math; `daily_boxes` stays unknown
/// without an imported CP and can be zero. `actual_deliveries` is always
/// unknown today because no delivery ledger is recorded.
#[derive(Debug, Clone, PartialEq)]
pub struct ImperialPage {
    pub state: PageState,
    pub kind: ImperialKind,
    pub guru_only: bool,
    pub sort: ImperialSort,
    pub mastery: i64,
    pub cp: Option<i64>,
    pub rank_boxes: i64,
    pub daily_boxes: Option<i64>,
    pub reports: [ImperialKindReport; 2],
    pub rows: Vec<ImperialRow>,
    pub quote_region: Option<String>,
    pub quote_count: usize,
    pub quote_error: Option<String>,
    pub basis: String,
    pub actual_deliveries: Option<i64>,
    pub edit: Option<ImperialEdit>,
}

impl Default for ImperialPage {
    fn default() -> Self {
        Self::loading()
    }
}

impl ImperialPage {
    pub fn loading() -> Self {
        Self {
            state: PageState::Loading,
            kind: ImperialKind::Cooking,
            guru_only: false,
            sort: ImperialSort::Buy,
            mastery: 0,
            cp: None,
            rank_boxes: 1,
            daily_boxes: None,
            reports: Default::default(),
            rows: Vec::new(),
            quote_region: None,
            quote_count: 0,
            quote_error: None,
            basis: String::new(),
            actual_deliveries: None,
            edit: None,
        }
    }

    pub fn unavailable(message: impl Into<String>) -> Self {
        let mut page = Self::loading();
        page.state = PageState::Unavailable(message.into());
        page
    }

    /// Header badge for the cached quote state. The region is named only when
    /// at least one exact cached quote priced this page.
    pub fn quote_badge(&self) -> String {
        if self.quote_error.is_some() {
            "CACHE ERROR".to_owned()
        } else if self.quote_count == 0 {
            "NO QUOTES".to_owned()
        } else {
            self.quote_region
                .as_deref()
                .map(|region| format!("CACHED · {region}"))
                .unwrap_or_else(|| "CACHED PRICES".to_owned())
        }
    }

    /// Build a ready page from the two exact `imperial_ranks` objects. `cp` is
    /// the imported total CP; `None` keeps daily totals unknown. The mastery is
    /// the value the caller used for both reports.
    pub fn from_ranks(
        cooking: &Value,
        alchemy: &Value,
        mastery: i64,
        cp: Option<i64>,
        quote_region: Option<String>,
        quote_count: usize,
        quote_error: Option<String>,
    ) -> Result<Self, String> {
        if !(0..=3000).contains(&mastery) {
            return Err("Mastery must be 0–3,000".to_owned());
        }
        let cp = cp.filter(|cp| (0..=3000).contains(cp));
        let daily_boxes = cp.map(|cp| cp / 2);
        let rank_boxes = daily_boxes.unwrap_or(0).max(1);
        let reports = [
            ImperialKindReport::from_json(cooking, ImperialKind::Cooking)?,
            ImperialKindReport::from_json(alchemy, ImperialKind::Alchemy)?,
        ];
        let basis = if quote_error.is_some() {
            "Price cache unreadable; market costs stay unknown. NPC purchases may still price some crafts. Potential daily totals are not actual deliveries.".to_owned()
        } else if quote_count == 0 {
            "No cached exact market quotes; bought boxes stay unknown. NPC purchases may price some crafts. Potential daily totals are not actual deliveries.".to_owned()
        } else {
            let region = quote_region
                .as_deref()
                .map(|region| format!("{region} "))
                .unwrap_or_default();
            format!(
                "{quote_count} cached {region}exact item quotes · potential daily totals, not actual deliveries."
            )
        };
        let mut page = Self {
            state: PageState::Ready,
            kind: ImperialKind::Cooking,
            guru_only: false,
            sort: ImperialSort::Buy,
            mastery,
            cp,
            rank_boxes,
            daily_boxes,
            reports,
            rows: Vec::new(),
            quote_region,
            quote_count,
            quote_error,
            basis,
            actual_deliveries: None,
            edit: None,
        };
        page.rebuild();
        Ok(page)
    }

    fn report(&self) -> &ImperialKindReport {
        &self.reports[self.kind.index()]
    }

    fn rebuild(&mut self) {
        let report = self.report();
        let mut rows: BTreeMap<String, ImperialRow> = BTreeMap::new();
        for row in &report.buy {
            if !self.passes_guru(row) {
                continue;
            }
            rows.entry(row.box_recipe_id.clone())
                .or_insert(ImperialRow {
                    buy: None,
                    craft: None,
                })
                .buy = Some(row.clone());
        }
        for row in &report.craft {
            if !self.passes_guru(row) {
                continue;
            }
            rows.entry(row.box_recipe_id.clone())
                .or_insert(ImperialRow {
                    buy: None,
                    craft: None,
                })
                .craft = Some(row.clone());
        }
        let sort = self.sort;
        self.rows = rows.into_values().collect();
        self.rows.sort_by(|left, right| {
            let left_profit = left.profit(sort);
            let right_profit = right.profit(sort);
            let by_name = left.name().cmp(right.name());
            match (left_profit, right_profit) {
                (Some(left), Some(right)) => right.total_cmp(&left).then(by_name),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => by_name,
            }
        });
    }

    fn passes_guru(&self, row: &ImperialOption) -> bool {
        !self.guru_only || matches!(row.box_id, 9856 | 9871)
    }

    pub fn set_kind(&mut self, kind: ImperialKind) -> bool {
        if self.kind == kind {
            return false;
        }
        self.kind = kind;
        self.edit = None;
        self.rebuild();
        true
    }

    pub fn toggle_guru(&mut self) -> bool {
        self.guru_only = !self.guru_only;
        self.edit = None;
        self.rebuild();
        true
    }

    pub fn toggle_sort(&mut self) -> bool {
        self.sort = self.sort.toggle();
        self.rebuild();
        true
    }

    /// Reapply the host's remembered filters after a fresh background load.
    pub fn set_filters(&mut self, kind: ImperialKind, guru_only: bool, sort: ImperialSort) {
        self.kind = kind;
        self.guru_only = guru_only;
        self.sort = sort;
        self.rebuild();
    }

    fn best_of<'a>(
        &self,
        rows: &'a [ImperialOption],
        require_stock: bool,
    ) -> Option<&'a ImperialOption> {
        rows.iter()
            .filter(|row| self.passes_guru(row))
            .filter(|row| row.profit.is_some() && (!require_stock || row.in_stock))
            .max_by(|left, right| {
                left.profit
                    .unwrap_or(f64::NEG_INFINITY)
                    .total_cmp(&right.profit.unwrap_or(f64::NEG_INFINITY))
                    .then_with(|| right.name.cmp(&left.name))
            })
    }

    pub fn best_buy(&self) -> Option<&ImperialOption> {
        self.best_of(&self.report().buy, false)
    }

    pub fn best_buy_in_stock(&self) -> Option<&ImperialOption> {
        self.best_of(&self.report().buy, true)
    }

    pub fn best_craft(&self) -> Option<&ImperialOption> {
        self.best_of(&self.report().craft, false)
    }

    pub fn best_craft_in_stock(&self) -> Option<&ImperialOption> {
        self.best_of(&self.report().craft_in_stock, false)
    }

    /// The whole-run profit at the possible daily box limit. A missing CP keeps
    /// this unknown; it never falls back to one box and calls it daily.
    pub fn potential_total(&self, option: &ImperialOption) -> Option<f64> {
        let profit = option.profit?;
        let boxes = self.daily_boxes?;
        if option.boxes <= 0 {
            return None;
        }
        Some(profit * boxes as f64 / option.boxes as f64)
    }

    /// Actual deliveries are not recorded by this app. Keeping this explicit
    /// stops a potential maximum from reading as consumed deliveries.
    pub fn actual_delivery_note(&self) -> &'static str {
        match self.actual_deliveries {
            Some(_) => "recorded",
            None => "Not recorded",
        }
    }

    pub fn accepts_mastery(&self) -> bool {
        self.state.is_ready()
    }

    pub fn begin_edit(&mut self) -> bool {
        if !self.accepts_mastery() {
            return false;
        }
        let text = self.mastery.to_string();
        self.edit = Some(ImperialEdit {
            text,
            caret: self.mastery.to_string().len(),
            fresh: true,
            rejected: false,
        });
        true
    }

    pub fn cancel_edit(&mut self) {
        self.edit = None;
    }

    pub fn type_digit(&mut self, digit: char) -> bool {
        if !digit.is_ascii_digit() {
            return false;
        }
        let Some(edit) = self.edit.as_mut() else {
            return false;
        };
        if edit.fresh {
            edit.text.clear();
            edit.caret = 0;
            edit.fresh = false;
        }
        if edit.text.len() >= 4 {
            edit.rejected = true;
            return false;
        }
        edit.text.insert(edit.caret, digit);
        edit.caret += 1;
        edit.rejected = edit
            .text
            .parse::<i64>()
            .ok()
            .is_none_or(|value| !(0..=3000).contains(&value));
        true
    }

    pub fn backspace(&mut self) -> bool {
        let Some(edit) = self.edit.as_mut() else {
            return false;
        };
        if edit.fresh {
            edit.text.clear();
            edit.caret = 0;
        } else if edit.caret > 0 {
            edit.caret -= 1;
            edit.text.remove(edit.caret);
        } else {
            return false;
        }
        edit.fresh = false;
        edit.rejected = false;
        true
    }

    pub fn delete(&mut self) -> bool {
        let Some(edit) = self.edit.as_mut() else {
            return false;
        };
        if edit.fresh {
            edit.text.clear();
            edit.caret = 0;
        } else if edit.caret < edit.text.len() {
            edit.text.remove(edit.caret);
        } else {
            return false;
        }
        edit.fresh = false;
        edit.rejected = false;
        true
    }

    pub fn move_caret(&mut self, delta: isize) -> bool {
        let Some(edit) = self.edit.as_mut() else {
            return false;
        };
        edit.fresh = false;
        let next = (edit.caret as isize + delta).clamp(0, edit.text.len() as isize) as usize;
        if next == edit.caret {
            return false;
        }
        edit.caret = next;
        true
    }

    pub fn caret_home(&mut self) -> bool {
        let Some(edit) = self.edit.as_mut() else {
            return false;
        };
        edit.fresh = false;
        if edit.caret == 0 {
            return false;
        }
        edit.caret = 0;
        true
    }

    pub fn caret_end(&mut self) -> bool {
        let Some(edit) = self.edit.as_mut() else {
            return false;
        };
        edit.fresh = false;
        if edit.caret == edit.text.len() {
            return false;
        }
        edit.caret = edit.text.len();
        true
    }

    /// Apply a mastery draft. Empty or out-of-range text is dropped and leaves
    /// the old value unchanged. `None` means no draft was active.
    pub fn commit_edit(&mut self) -> Option<bool> {
        let edit = self.edit.as_ref()?;
        let text = edit.text.clone();
        self.edit = None;
        if text.is_empty() {
            return Some(false);
        }
        let Ok(value) = text.parse::<i64>() else {
            return Some(false);
        };
        if !(0..=3000).contains(&value) || value == self.mastery {
            return Some(false);
        }
        self.mastery = value;
        Some(true)
    }
}

impl ImperialKind {
    fn index(self) -> usize {
        match self {
            Self::Cooking => 0,
            Self::Alchemy => 1,
        }
    }
}

fn text(value: &Value, field: &str) -> Result<String, String> {
    value
        .get(field)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| format!("{field} is missing"))
}

fn number(value: Option<&Value>) -> Option<f64> {
    value
        .filter(|value| !value.is_boolean())
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite())
}

fn whole(value: Option<&Value>) -> Option<i64> {
    let value = value?;
    if let Some(number) = value.as_i64() {
        return Some(number);
    }
    value
        .as_f64()
        .filter(|number| {
            number.is_finite()
                && number.fract() == 0.0
                && *number >= -9_007_199_254_740_992.0
                && *number <= 9_007_199_254_740_992.0
        })
        .map(|number| number as i64)
}

/// One editable CP field. `Target` is the global CP target; `Count(index)` is
/// one known byproduct row. The page owns the draft and the effective value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CpField {
    Target,
    Count(usize),
}

impl CpField {
    /// The same bounds as the browser input and the CP domain validator.
    pub fn max(self) -> i64 {
        match self {
            Self::Target => 600,
            Self::Count(_) => 1_000_000_000,
        }
    }

    fn max_digits(self) -> usize {
        match self {
            Self::Target => 3,
            Self::Count(_) => 10,
        }
    }
}

/// The active text draft for one CP field. `fresh` is true until the first
/// number key, so typing replaces the prefilled value instead of appending to
/// it. `rejected` marks a draft outside the field bounds; it is repainted in a
/// warning color and never applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CpEdit {
    pub field: CpField,
    pub text: String,
    /// Byte index into `text`. Digits are ASCII, so this is also the char index.
    pub caret: usize,
    pub fresh: bool,
    pub rejected: bool,
}

/// One cached market cash route for a product. `per_batch` is the net silver
/// from one whole byproduct exchange after the model's sale retention. A
/// missing or invalid quote leaves this `None`, so every dependent value stays
/// unknown instead of becoming zero.
#[derive(Debug, Clone, PartialEq)]
pub struct CpQuote {
    pub per_batch: f64,
    pub cash_route: String,
    pub source: String,
    pub region: String,
}

/// One byproduct count. `quantity` is the effective value, absent when the
/// import has no usable number and the user has not entered one. `imported`
/// keeps the value from `planner-state.json` so the view can show both and say
/// when an edit is not saved. `market_value` is the cash from that row's known
/// complete batches at its cached quote; unknown stock or price stays `None`.
#[derive(Debug, Clone, PartialEq)]
pub struct CpCount {
    pub key: String,
    pub name: String,
    pub quantity: Option<i64>,
    pub imported: Option<i64>,
    pub batch: Option<i64>,
    pub batches: Option<i64>,
    pub leftover: Option<i64>,
    pub market_value: Option<f64>,
    /// The selected cached cash route. It is absent when the cache has no
    /// usable quote for this product.
    pub quote: Option<CpQuote>,
    /// Exchange EXP for one batch. The target plan uses whole 900-XP bundles;
    /// an unknown product keeps this absent and its plan cells unknown.
    pub xp: Option<i64>,
}

impl CpCount {
    fn imported(product: &CpProduct, quantity: Option<i64>) -> Self {
        let mut row = Self {
            key: product.key.clone(),
            name: product.name.clone(),
            quantity,
            imported: quantity,
            batch: product.batch,
            batches: None,
            leftover: None,
            market_value: None,
            quote: None,
            xp: Some(product.xp),
        };
        row.set_quantity(quantity);
        row
    }

    fn unknown(key: &str, quantity: Option<i64>) -> Self {
        Self {
            key: key.to_owned(),
            name: key.to_owned(),
            quantity,
            imported: quantity,
            batch: None,
            batches: None,
            leftover: None,
            market_value: None,
            quote: None,
            xp: None,
        }
    }

    fn set_quantity(&mut self, quantity: Option<i64>) {
        self.quantity = quantity;
        let split = match (quantity, self.batch) {
            (Some(quantity), Some(batch)) => (Some(quantity / batch), Some(quantity % batch)),
            _ => (None, None),
        };
        self.batches = split.0;
        self.leftover = split.1;
        self.market_value = match (self.quote.as_ref(), self.batches) {
            (Some(quote), Some(batches)) => {
                let value = batches as f64 * quote.per_batch;
                (value.is_finite() && value >= 0.0).then_some(value)
            }
            _ => None,
        };
    }
}

/// One display product supplied by the planner source. The host owns the
/// assets, so the UI never reads the CP catalog or a profile by itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CpProduct {
    pub key: String,
    pub name: String,
    pub batch: Option<i64>,
    /// Exchange EXP for one batch. The domain catalog uses 900.
    pub xp: i64,
}

/// One product's single-product target route. Every field counts whole
/// exchange bundles; the route does not claim that the owned stock covers it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpRoute {
    pub batches: i64,
    pub items: i64,
    pub exchange_xp: i64,
}

/// The cash and payback view for the target mix. A priced plan can show its
/// opportunity cost; without an income plan break-even stays unknown. `None`
/// is never zero, and a zero-cost plan is known rather than unpriced.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CpPayback {
    pub cash_value: Option<f64>,
    pub break_even_days: Option<f64>,
}

/// One product's share of the mixed target plan. Every count is a whole
/// exchange batch. `cash_value` covers only this allocation, not all owned
/// stock, and stays absent when the allocated batch has no quote.
#[derive(Debug, Clone, PartialEq)]
pub struct CpAllocationRow {
    pub key: String,
    pub name: String,
    pub batches: i64,
    pub items: i64,
    pub cash_value: Option<f64>,
}

/// The owned mixed plan for the current target. Batches are always whole. When
/// every owned batch has a quote, products are spent from the lowest cash value
/// per 900 EXP first. Unknown stock or price removes that economic-order claim,
/// and a plan cost is withheld rather than counting an unpriced batch at zero.
#[derive(Debug, Clone, PartialEq)]
pub struct CpMixedPlan {
    pub rows: Vec<CpAllocationRow>,
    pub batches: i64,
    pub items: i64,
    pub exchange_xp: i64,
    pub required_batches: i64,
    /// Exact only when every catalog count is known. Unknown stock stays
    /// absent, never a fabricated shortage.
    pub short_batches: Option<i64>,
    pub cash_value: Option<f64>,
    /// True only when every product with owned batches has a usable quote.
    pub economic_order: bool,
    /// True when every catalog count has a usable number.
    pub counts_complete: bool,
}

/// Stock cover for one product's single-product target route. `used` is the
/// owned stock the route would spend, `shortage` is still missing and `spare`
/// stays for cash or another route. `percent` is the whole-number share of the
/// required items that the owned count covers (100 when nothing is required).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpStockCover {
    pub required: i64,
    pub owned: i64,
    pub used: i64,
    pub shortage: i64,
    pub spare: i64,
    pub percent: i64,
}

/// The CP page built from the imported `vision-cp-plan-v1` value, cached cash
/// routes supplied by the host, plus local target and byproduct inputs. Edits
/// stay in this page; no profile write or quote lookup happens here.
#[derive(Debug, Clone, PartialEq)]
pub struct CpPage {
    pub state: PageState,
    pub cp: Option<i64>,
    pub percent: Option<f64>,
    pub target: Option<i64>,
    /// The target from the import, kept so the view can show what changed.
    pub imported_target: Option<i64>,
    /// The browser marks its default 490 CP / 750K catalyst view as an example.
    pub example: bool,
    /// Known catalog products come first and are editable. Unknown imported
    /// keys follow and stay read-only.
    pub counts: Vec<CpCount>,
    /// How many leading `counts` rows have a catalog product and an input field.
    pub input_count: usize,
    pub edit: Option<CpEdit>,
    /// Exchange EXP needed per CP, indexed by CP. Empty when the source did not
    /// supply an exact curve; the required-quantity cells then stay unknown.
    pub curve: Vec<i64>,
    pub imported_at: String,
    pub basis: String,
    /// The active region of the cached quotes that priced this page, when at
    /// least one usable quote exists.
    pub quote_region: Option<String>,
    /// A read error from the local quote cache. The CP plan stays readable and
    /// every price stays unknown; this is not a zero-price state.
    pub quote_error: Option<String>,
}

impl Default for CpPage {
    fn default() -> Self {
        Self::loading()
    }
}

impl CpPage {
    pub fn loading() -> Self {
        Self {
            state: PageState::Loading,
            cp: None,
            percent: None,
            target: None,
            imported_target: None,
            example: false,
            counts: Vec::new(),
            input_count: 0,
            edit: None,
            curve: Vec::new(),
            imported_at: String::new(),
            basis: String::new(),
            quote_region: None,
            quote_error: None,
        }
    }

    pub fn unavailable(message: impl Into<String>) -> Self {
        Self {
            state: PageState::Unavailable(message.into()),
            cp: None,
            percent: None,
            target: None,
            imported_target: None,
            example: false,
            counts: Vec::new(),
            input_count: 0,
            edit: None,
            curve: Vec::new(),
            imported_at: String::new(),
            basis: String::new(),
            quote_region: None,
            quote_error: None,
        }
    }

    /// Read the full `planner-state.json` object. A missing CP plan is an
    /// unavailable page, not an empty ready page. Only counts and target are
    /// imported; no price is assumed for a count. The host may attach cached
    /// quotes afterwards. Every catalog product gets a row and an input, so a
    /// missing count stays visibly unknown instead of disappearing.
    pub fn from_state(state: &Value, products: &[CpProduct]) -> Self {
        Self::from_state_with_curve(state, products, &[])
    }

    /// Build a page with the exact exchange curve. Without a curve the page is
    /// still readable, but every required-quantity cell stays unknown.
    pub fn from_state_with_curve(state: &Value, products: &[CpProduct], curve: &[i64]) -> Self {
        let Some(object) = state.as_object() else {
            return Self::unavailable("The planner state is not an object.");
        };
        let imported_at = object
            .get("imported_at")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .unwrap_or("Not recorded")
            .to_owned();
        let Some(value) = object.get("cp_plan") else {
            return Self::unavailable(
                "No CP plan is in this import. Save a CP scenario, export native state, then import it again.",
            );
        };
        let Some(plan) = value.as_object() else {
            return Self::unavailable("The imported CP plan is not an object.");
        };
        match Self::from_plan(plan, imported_at, products, curve) {
            Ok(page) => page,
            Err(error) => Self::unavailable(error),
        }
    }

    fn from_plan(
        plan: &Map<String, Value>,
        imported_at: String,
        products: &[CpProduct],
        curve: &[i64],
    ) -> Result<Self, String> {
        let values = plan
            .get("counts")
            .and_then(Value::as_object)
            .ok_or_else(|| "The imported CP plan has no byproduct counts.".to_owned())?;
        let mut counts = Vec::new();
        let mut seen = HashSet::new();
        for product in products {
            seen.insert(product.key.as_str());
            let quantity = values.get(&product.key).and_then(whole_count);
            counts.push(CpCount::imported(product, quantity));
        }
        let mut extra: Vec<&String> = values
            .keys()
            .filter(|key| !seen.contains(key.as_str()))
            .collect();
        extra.sort();
        for key in extra {
            if let Some(quantity) = values.get(key).and_then(whole_count) {
                counts.push(CpCount::unknown(key, Some(quantity)));
            }
        }
        let example = plan
            .get("example")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let target = whole_between(plan.get("target"), 0, 600);
        Ok(Self {
            state: PageState::Ready,
            cp: whole_between(plan.get("cp"), 0, 600),
            percent: plan
                .get("percent")
                .and_then(Value::as_f64)
                .filter(|value| value.is_finite() && (0.0..=100.0).contains(value)),
            target,
            imported_target: target,
            example,
            counts,
            input_count: products.len().min(CP_COUNT_INPUTS),
            edit: None,
            curve: curve.to_vec(),
            imported_at,
            basis: if example {
                "Imported CP example; counts and target only."
            } else {
                "Imported CP plan: CP, target and byproduct counts."
            }
            .to_owned(),
            quote_region: None,
            quote_error: None,
        })
    }

    /// Attach cached cash routes supplied by the host. The UI never reads the
    /// quote cache itself. A missing key leaves that product unpriced; a bad
    /// quote is rejected by the host and never reaches this point.
    pub fn apply_quotes(&mut self, quotes: BTreeMap<String, CpQuote>) {
        self.quote_error = None;
        self.quote_region = quotes
            .values()
            .map(|quote| quote.region.trim())
            .find(|region| !region.is_empty())
            .map(str::to_owned);
        for row in &mut self.counts {
            row.quote = quotes.get(&row.key).cloned();
            row.set_quantity(row.quantity);
        }
    }

    /// Keep the CP plan visible when the quote cache cannot be read. No partial
    /// or unpriced value is presented as a complete cash total.
    pub fn set_quote_error(&mut self, message: impl Into<String>) {
        self.quote_error = Some(message.into());
        self.quote_region = None;
        for row in &mut self.counts {
            row.quote = None;
            row.set_quantity(row.quantity);
        }
    }

    /// One line for the header. It names the cached region or the reason prices
    /// are unknown; it never presents an unpriced row as zero.
    pub fn quote_note(&self) -> String {
        if self.quote_error.is_some() {
            "Price cache unreadable; value and cash stay unknown.".to_owned()
        } else if let Some(region) = &self.quote_region {
            format!("Cached {region} market quotes · 84.5% sale retention.")
        } else {
            "No cached market quotes; value and cash stay unknown.".to_owned()
        }
    }

    /// CP still needed for the current target. A missing CP or target stays
    /// unknown; a reached target is zero.
    pub fn remaining(&self) -> Option<i64> {
        match (self.cp, self.target) {
            (Some(cp), Some(target)) => Some((target - cp).max(0)),
            _ => None,
        }
    }

    /// True when the page has an exact curve and every catalog product uses the
    /// 900-XP exchange bundle. Unknown imported keys do not veto the plan.
    fn plan_supported(&self) -> bool {
        !self.curve.is_empty()
            && self.curve.iter().all(|xp| *xp > 0)
            && self
                .counts
                .iter()
                .filter_map(|row| row.xp)
                .all(|xp| xp == CP_BATCH_XP as i64)
    }

    /// Prefix sums of exchange EXP, so a target and a fractional current CP can
    /// be compared without inventing a value. The result has one extra entry.
    fn xp_starts(&self) -> Option<Vec<f64>> {
        let mut starts = Vec::with_capacity(self.curve.len() + 1);
        starts.push(0.0);
        for xp in &self.curve {
            starts.push(starts.last()? + *xp as f64);
        }
        Some(starts)
    }

    /// Exchange EXP from the current CP to the target, after the progress made
    /// inside the current CP level. Missing inputs or a missing curve stay
    /// unknown; a reached target is zero.
    pub fn required_xp(&self) -> Option<f64> {
        if !self.plan_supported() {
            return None;
        }
        let cp = self.cp?;
        let percent = self.percent?;
        let target = self.target?;
        if target <= cp {
            return Some(0.0);
        }
        let target = usize::try_from(target).ok()?;
        let cp = usize::try_from(cp).ok()?;
        if target > self.curve.len() || cp >= self.curve.len() {
            return None;
        }
        let starts = self.xp_starts()?;
        let need = starts[target] - starts[cp] - self.curve[cp] as f64 * percent / 100.0;
        Some(need.max(0.0))
    }

    /// Whole 900-XP bundles needed for the target. Rounded up, because the
    /// exchange only takes whole bundles.
    pub fn required_batches(&self) -> Option<i64> {
        let need = self.required_xp()?;
        Some(((need - 1e-7).max(0.0) / CP_BATCH_XP).ceil() as i64)
    }

    /// Whole bundles, items and exchange EXP for one product's single-product
    /// route. Missing batch size, a non-900-XP product or an unavailable plan
    /// stays unknown.
    pub fn route(&self, row: &CpCount) -> Option<CpRoute> {
        if row.xp != Some(CP_BATCH_XP as i64) {
            return None;
        }
        let batches = self.required_batches()?;
        let items = batches.checked_mul(row.batch?)?;
        let exchange_xp = batches.checked_mul(CP_BATCH_XP as i64)?;
        Some(CpRoute {
            batches,
            items,
            exchange_xp,
        })
    }

    /// Items of one product for the single-product target route. Missing batch
    /// size, a non-900-XP product or an unavailable plan stays unknown.
    pub fn required_items(&self, row: &CpCount) -> Option<i64> {
        Some(self.route(row)?.items)
    }

    /// The owned mixed plan for the target. Products with a known cached cash
    /// route are spent cheapest first; without complete prices the catalog
    /// order is used and no lowest-cost claim is made. Unknown counts spend
    /// nothing but make the plan incomplete, so its full cost and shortage stay
    /// unknown. A reached target is a known zero-batch plan.
    pub fn mixed_plan(&self) -> Option<CpMixedPlan> {
        if !self.plan_supported()
            || self
                .counts
                .iter()
                .filter(|row| row.xp.is_some())
                .any(|row| row.batch.is_none())
        {
            return None;
        }
        let required_batches = self.required_batches()?;
        let mut indexes: Vec<usize> = self
            .counts
            .iter()
            .enumerate()
            .filter(|(_, row)| row.batch.is_some() && row.xp == Some(CP_BATCH_XP as i64))
            .map(|(index, _)| index)
            .collect();
        if indexes.is_empty() {
            return None;
        }
        let counts_complete = indexes
            .iter()
            .all(|index| self.counts[*index].quantity.is_some());
        let economic_order = counts_complete
            && indexes
                .iter()
                .filter(|index| self.counts[**index].batches.unwrap_or(0) > 0)
                .all(|index| self.counts[*index].quote.is_some());
        if economic_order {
            indexes.sort_by(|left, right| {
                let left = &self.counts[*left];
                let right = &self.counts[*right];
                let left_price = left
                    .quote
                    .as_ref()
                    .map(|quote| quote.per_batch)
                    .unwrap_or(0.0);
                let right_price = right
                    .quote
                    .as_ref()
                    .map(|quote| quote.per_batch)
                    .unwrap_or(0.0);
                left_price
                    .total_cmp(&right_price)
                    .then_with(|| left.key.cmp(&right.key))
            });
        }
        let mut remaining = required_batches;
        let mut rows = Vec::with_capacity(indexes.len());
        for index in indexes {
            let row = &self.counts[index];
            let available = row.batches.unwrap_or(0).max(0);
            let batches = remaining.min(available);
            remaining -= batches;
            let items = batches.saturating_mul(row.batch.unwrap_or(0));
            let cash_value = if batches == 0 {
                Some(0.0)
            } else {
                row.quote
                    .as_ref()
                    .map(|quote| batches as f64 * quote.per_batch)
                    .filter(|value| value.is_finite() && *value >= 0.0)
            };
            rows.push(CpAllocationRow {
                key: row.key.clone(),
                name: row.name.clone(),
                batches,
                items,
                cash_value,
            });
        }
        let batches: i64 = rows.iter().map(|row| row.batches).sum();
        let items: i64 = rows.iter().map(|row| row.items).sum();
        let cash_value = if required_batches == 0 {
            Some(0.0)
        } else if !counts_complete {
            None
        } else {
            let mut total = 0.0;
            let mut complete = true;
            for row in &rows {
                if row.batches == 0 {
                    continue;
                }
                match row.cash_value {
                    Some(value) => total += value,
                    None => complete = false,
                }
            }
            complete.then_some(total)
        };
        Some(CpMixedPlan {
            rows,
            batches,
            items,
            exchange_xp: batches.saturating_mul(CP_BATCH_XP as i64),
            required_batches,
            short_batches: counts_complete
                .then_some(required_batches.saturating_sub(batches).max(0)),
            cash_value,
            economic_order,
            counts_complete,
        })
    }

    /// Why the mixed plan is unavailable. It names the first missing input, so a
    /// count edit is not blamed for an absent curve or target.
    pub fn mixed_hint(&self) -> &'static str {
        if self.curve.is_empty() {
            "The exact CP curve is unavailable."
        } else if self.required_xp().is_none() {
            "Set CP, percent and target to see the mixed plan."
        } else if self
            .counts
            .iter()
            .filter(|row| row.xp.is_some())
            .any(|row| row.batch.is_none())
        {
            "A catalog product has no batch size."
        } else if !self
            .counts
            .iter()
            .any(|row| row.batch.is_some() && row.xp == Some(CP_BATCH_XP as i64))
        {
            "No catalog byproduct has a 900-XP exchange plan."
        } else if !self.plan_supported() {
            "A product has no 900-XP bundle plan."
        } else {
            "Mixed plan is unavailable."
        }
    }

    /// Cash and payback for the target mix. The cash value is the modeled
    /// opportunity cost of the allocated whole batches, not the value of all
    /// owned stock. Without an income plan a positive cost has no break-even;
    /// a zero-cost plan needs no recovery.
    pub fn payback(&self) -> Option<CpPayback> {
        let plan = self.mixed_plan()?;
        Some(CpPayback {
            cash_value: plan.cash_value,
            break_even_days: (plan.cash_value == Some(0.0)).then_some(0.0),
        })
    }

    /// Why the selected row has no route panel. Route quantities need a target
    /// plan and a whole 900-XP batch, but do not need the owned count.
    pub fn route_hint(&self, row: &CpCount, index: usize) -> &'static str {
        if index >= self.input_count {
            "This imported key has no catalog route."
        } else if row.xp != Some(CP_BATCH_XP as i64) {
            "This product has no 900-XP bundle plan."
        } else if self.curve.is_empty() {
            "The exact CP curve is unavailable."
        } else if self.required_xp().is_none() {
            "Set CP, percent and target to see the route."
        } else if row.batch.is_none() {
            "This product has no batch size."
        } else {
            "Route is unavailable."
        }
    }

    /// Progress from 0 CP to the target, including the fraction of the current
    /// CP level. Missing CP, progress or target stays unknown; a reached or
    /// passed target is 1.0.
    pub fn target_progress(&self) -> Option<f64> {
        let cp = self.cp?;
        let percent = self.percent?;
        let target = self.target?;
        if target <= cp {
            return Some(1.0);
        }
        let current = cp as f64 + percent / 100.0;
        Some((current / target as f64).clamp(0.0, 1.0))
    }

    /// Split one product's stock into used, short and spare parts for the pie.
    /// The percentage rounds down, so a short stock never shows 100 %. A
    /// missing count, curve or batch stays unknown.
    pub fn stock_cover(&self, row: &CpCount) -> Option<CpStockCover> {
        let required = self.required_items(row)?;
        let owned = row.quantity?;
        let used = owned.min(required);
        let shortage = required.saturating_sub(owned).max(0);
        let spare = owned.saturating_sub(required).max(0);
        let percent = if required == 0 {
            100
        } else {
            used.saturating_mul(100) / required
        };
        Some(CpStockCover {
            required,
            owned,
            used,
            shortage,
            spare,
            percent,
        })
    }

    /// Whole items still missing after the owned count. A missing owned count
    /// stays unknown, never a full shortage.
    pub fn shortage(&self, row: &CpCount) -> Option<i64> {
        Some(self.stock_cover(row)?.shortage)
    }

    /// Owned items beyond the single-product target route. A missing owned
    /// count stays unknown, never zero.
    pub fn leftover(&self, row: &CpCount) -> Option<i64> {
        Some(self.stock_cover(row)?.spare)
    }

    /// Why the selected row has no stock-cover pie. The order matters: a
    /// read-only imported key has no input even when its count is known, and a
    /// missing plan is not fixed by typing a count.
    pub fn stock_cover_hint(&self, row: &CpCount, index: usize) -> &'static str {
        if index >= self.input_count {
            "This imported key is read-only; no count input exists."
        } else if row.xp != Some(CP_BATCH_XP as i64) {
            "This product has no 900-XP bundle plan."
        } else if self.curve.is_empty() {
            "The exact CP curve is unavailable."
        } else if self.required_xp().is_none() {
            "Set CP, percent and target to see stock cover."
        } else if row.batch.is_none() {
            "This product has no batch size."
        } else if row.quantity.is_none() {
            "Enter this count to see stock cover."
        } else {
            "Stock cover is unavailable."
        }
    }

    /// True when a target or byproduct input differs from the import. Unchanged
    /// extras do not count, because they have no input.
    pub fn is_edited(&self) -> bool {
        self.target != self.imported_target
            || self
                .counts
                .iter()
                .take(self.input_count)
                .any(|row| row.quantity != row.imported)
    }

    /// A field exists only for a ready page. Count inputs cover the leading
    /// catalog rows; unknown imported keys keep their read-only table rows.
    pub fn accepts(&self, field: CpField) -> bool {
        self.state.is_ready()
            && match field {
                CpField::Target => true,
                CpField::Count(index) => index < self.input_count && index < self.counts.len(),
            }
    }

    pub fn value(&self, field: CpField) -> Option<i64> {
        match field {
            CpField::Target => self.target,
            CpField::Count(index) => self.counts.get(index).and_then(|row| row.quantity),
        }
    }

    /// Start a draft for one field. The draft starts with the effective value
    /// and the first number key replaces it.
    pub fn begin_edit(&mut self, field: CpField) -> bool {
        if !self.accepts(field) {
            return false;
        }
        let text = self
            .value(field)
            .map(|value| value.to_string())
            .unwrap_or_default();
        self.edit = Some(CpEdit {
            field,
            caret: text.len(),
            text,
            fresh: true,
            rejected: false,
        });
        true
    }

    pub fn cancel_edit(&mut self) {
        self.edit = None;
    }

    /// Insert one digit at the caret. The first digit replaces a prefilled
    /// value. A draft that would exceed the field maximum stays visible in the
    /// warning color and cannot be applied.
    pub fn type_digit(&mut self, digit: char) -> bool {
        if !digit.is_ascii_digit() {
            return false;
        }
        let Some(edit) = self.edit.as_mut() else {
            return false;
        };
        if edit.fresh {
            edit.text.clear();
            edit.caret = 0;
            edit.fresh = false;
        }
        if edit.text.len() >= edit.field.max_digits() {
            edit.rejected = true;
            return false;
        }
        edit.text.insert(edit.caret, digit);
        edit.caret += 1;
        edit.rejected = edit
            .text
            .parse::<i64>()
            .ok()
            .is_none_or(|value| value > edit.field.max());
        true
    }

    pub fn backspace(&mut self) -> bool {
        let Some(edit) = self.edit.as_mut() else {
            return false;
        };
        if edit.fresh {
            edit.text.clear();
            edit.caret = 0;
        } else if edit.caret > 0 {
            edit.caret -= 1;
            edit.text.remove(edit.caret);
        } else {
            return false;
        }
        edit.fresh = false;
        edit.rejected = false;
        true
    }

    pub fn delete(&mut self) -> bool {
        let Some(edit) = self.edit.as_mut() else {
            return false;
        };
        if edit.fresh {
            edit.text.clear();
            edit.caret = 0;
        } else if edit.caret < edit.text.len() {
            edit.text.remove(edit.caret);
        } else {
            return false;
        }
        edit.fresh = false;
        edit.rejected = false;
        true
    }

    pub fn move_caret(&mut self, delta: isize) -> bool {
        let Some(edit) = self.edit.as_mut() else {
            return false;
        };
        edit.fresh = false;
        let next = (edit.caret as isize + delta).clamp(0, edit.text.len() as isize) as usize;
        if next == edit.caret {
            return false;
        }
        edit.caret = next;
        true
    }

    pub fn caret_home(&mut self) -> bool {
        let Some(edit) = self.edit.as_mut() else {
            return false;
        };
        edit.fresh = false;
        if edit.caret == 0 {
            return false;
        }
        edit.caret = 0;
        true
    }

    pub fn caret_end(&mut self) -> bool {
        let Some(edit) = self.edit.as_mut() else {
            return false;
        };
        edit.fresh = false;
        if edit.caret == edit.text.len() {
            return false;
        }
        edit.caret = edit.text.len();
        true
    }

    /// Apply the draft. Empty text means unknown. An out-of-range draft is
    /// dropped and leaves the effective value unchanged. `None` means that no
    /// edit was active.
    pub fn commit_edit(&mut self) -> Option<bool> {
        let edit = self.edit.as_ref()?;
        let field = edit.field;
        let text = edit.text.clone();
        let value = if text.is_empty() {
            None
        } else {
            match text.parse::<i64>() {
                Ok(value) if (0..=field.max()).contains(&value) => Some(value),
                _ => {
                    self.edit = None;
                    return Some(false);
                }
            }
        };
        self.edit = None;
        Some(self.apply(field, value))
    }

    /// Apply one preset target. The target is bounded by the same 0–600 limit
    /// as the numeric field.
    pub fn select_target(&mut self, target: i64) -> bool {
        if !self.state.is_ready() || !(0..=CpField::Target.max()).contains(&target) {
            return false;
        }
        self.edit = None;
        self.apply(CpField::Target, Some(target))
    }

    fn apply(&mut self, field: CpField, value: Option<i64>) -> bool {
        let changed = match field {
            CpField::Target => {
                if self.target == value {
                    false
                } else {
                    self.target = value;
                    true
                }
            }
            CpField::Count(index) => {
                let Some(row) = self.counts.get_mut(index) else {
                    return false;
                };
                if row.quantity == value {
                    false
                } else {
                    row.set_quantity(value);
                    true
                }
            }
        };
        if changed {
            // The browser clears its example label when a value is edited. A
            // locally edited scenario is not the built-in example or a saved
            // import, so the view must not present it as either.
            self.example = false;
        }
        changed
    }
}

fn whole_count(value: &Value) -> Option<i64> {
    let count = value.as_i64().or_else(|| {
        value
            .as_f64()
            .filter(|number| {
                number.is_finite()
                    && number.fract() == 0.0
                    && *number >= 0.0
                    && *number <= 9_007_199_254_740_992.0
            })
            .map(|number| number as i64)
    })?;
    (0..=1_000_000_000_000_000)
        .contains(&count)
        .then_some(count)
}

fn whole_between(value: Option<&Value>, low: i64, high: i64) -> Option<i64> {
    value
        .and_then(Value::as_i64)
        .filter(|value| (low..=high).contains(value))
}

/// One supplied page. The caller owns profile and asset access, so the UI
/// cannot open a database, read the CP catalog, capture pixels or write a file.
#[derive(Debug, Clone, PartialEq)]
pub enum PlannerPage {
    Home(Box<HomePage>),
    BigDrops(Box<BigDropsPage>),
    Cp(Box<CpPage>),
    Imperial(Box<ImperialPage>),
    Market(Box<MarketPage>),
    Fairy(Box<FairyPage>),
    Gear(Box<GearPage>),
    Workerman(Box<WorkermanPage>),
}

impl PlannerPage {
    pub fn loading(section: PlannerSection) -> Self {
        match section {
            PlannerSection::Home => Self::Home(Box::default()),
            PlannerSection::BigDrops => Self::BigDrops(Box::default()),
            PlannerSection::Cp => Self::Cp(Box::default()),
            PlannerSection::Imperial => Self::Imperial(Box::default()),
            PlannerSection::Market => Self::Market(Box::default()),
            PlannerSection::Fairy => Self::Fairy(Box::default()),
            PlannerSection::Gear => Self::Gear(Box::default()),
            PlannerSection::Workerman => Self::Workerman(Box::default()),
        }
    }

    pub fn unavailable(section: PlannerSection, message: impl Into<String>) -> Self {
        match section {
            PlannerSection::Home => Self::Home(Box::new(HomePage::unavailable(message))),
            PlannerSection::BigDrops => {
                Self::BigDrops(Box::new(BigDropsPage::unavailable(message)))
            }
            PlannerSection::Cp => Self::Cp(Box::new(CpPage::unavailable(message))),
            PlannerSection::Imperial => {
                Self::Imperial(Box::new(ImperialPage::unavailable(message)))
            }
            PlannerSection::Market => Self::Market(Box::new(MarketPage::unavailable(message))),
            PlannerSection::Fairy => Self::Fairy(Box::new(FairyPage::unavailable(message))),
            PlannerSection::Gear => Self::Gear(Box::new(GearPage::unavailable(message))),
            PlannerSection::Workerman => {
                Self::Workerman(Box::new(WorkermanPage::unavailable(message)))
            }
        }
    }

    pub fn state(&self) -> &PageState {
        match self {
            Self::Home(page) => &page.state,
            Self::BigDrops(page) => &page.state,
            Self::Cp(page) => &page.state,
            Self::Imperial(page) => &page.state,
            Self::Market(page) => &page.state,
            Self::Fairy(page) => &page.state,
            Self::Gear(page) => &page.state,
            Self::Workerman(page) => &page.state,
        }
    }

    pub fn is_ready(&self) -> bool {
        self.state().is_ready()
    }

    pub fn len(&self) -> usize {
        match self {
            Self::Home(page) => page.sessions.as_ref().map_or(0, Vec::len),
            Self::BigDrops(page) => page.entries.len(),
            Self::Cp(page) => page.counts.len(),
            Self::Imperial(page) => page.rows.len(),
            Self::Market(page) => page.rows.len(),
            Self::Fairy(page) => page.treasures.len(),
            Self::Gear(page) => page.builds.len(),
            Self::Workerman(page) => page.rows.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Compact summary for the diagnostic `--run-for-ms` page line. It reports
    /// the values that the active page draws; it is not a second UI contract.
    pub fn diagnostic_summary(&self) -> Value {
        let state = if self.is_ready() {
            "ready"
        } else {
            "unavailable"
        };
        match self {
            Self::Home(page) => json!({
                "view": "home",
                "state": state,
                "ledger": page.ledger_state,
                "settings": page.settings_state,
                "totals": page.totals.map(|totals| json!({
                    "lifetime_units": totals.lifetime_units,
                    "today_units": totals.today_units,
                    "crafted": totals.crafted,
                    "rare": totals.rare,
                    "events": totals.events,
                })),
                "daily_goal": page.daily_goal,
                "goal_source": page.daily_goal_source,
                "milestones": page.milestones.as_ref().map(|rows| rows.iter().filter(|row| row.unlocked).count()),
                "sessions": page.sessions.as_ref().map(Vec::len),
                "first": page.sessions.as_ref().and_then(|rows| rows.first()).map(|session| json!({
                    "id": session.id,
                    "spot": session.spot,
                    "observed_seconds": session.observed_seconds,
                    "units": session.units,
                })),
                "reader": page.reader.is_some(),
                "latest_recorded_at": page.latest_recorded_at,
                "uncertain_observations": page.uncertain_observations,
                "capture_clock": page.capture_clock.map(|clock| json!({
                    "observed_seconds": clock.observed_seconds,
                    "paused_seconds": clock.paused_seconds,
                })),
                "basis": page.basis,
            }),
            Self::BigDrops(page) => json!({
                "view": "big-drops",
                "state": state,
                "rows": page.entries.len(),
                "heat": page.heat.as_ref().map(|heat| json!({
                    "title": heat.title.clone(),
                    "score": heat.score,
                    "on_fire": heat.on_fire,
                })),
                "baseline": page.baseline.map(|baseline| json!({
                    "runs": baseline.runs,
                    "seconds": baseline.seconds,
                    "hits": baseline.hits,
                })),
                "comparisons": page.comparisons.len(),
                "pace": page
                    .comparisons
                    .iter()
                    .find_map(|row| row.personal_hours_per_event),
                "session": page.session_id.clone(),
            }),
            Self::Market(page) => json!({
                "view": "market",
                "state": state,
                "region": page.region,
                "saved_region": page.saved_region,
                "rows": page.rows.len(),
                "priced": page.priced_count(),
                "unknown": page.unknown_count(),
                "first": page.rows.first().map(|row| json!({
                    "id": row.id,
                    "name": row.name,
                    "price": row.price,
                    "stock": row.stock,
                })),
                "basis": page.basis,
            }),
            Self::Imperial(page) => {
                let pick = |option: Option<&ImperialOption>| {
                    option.map(|option| {
                        json!({
                            "name": option.name,
                            "box": option.box_name,
                            "profit": option.profit,
                            "profit_per_box": option.profit_per_box(),
                            "potential_total": page.potential_total(option),
                            "in_stock": option.in_stock,
                        })
                    })
                };
                json!({
                    "view": "imperial",
                    "state": state,
                    "kind": page.kind.key(),
                    "mastery": page.mastery,
                    "guru_only": page.guru_only,
                    "sort": page.sort.label(),
                    "rows": page.rows.len(),
                    "boxes": page.daily_boxes,
                    "rank_boxes": page.rank_boxes,
                    "quotes": page.quote_count,
                    "quote_region": page.quote_region,
                    "quote_error": page.quote_error,
                    "best_buy": pick(page.best_buy()),
                    "best_buy_in_stock": pick(page.best_buy_in_stock()),
                    "best_craft": pick(page.best_craft()),
                    "best_craft_in_stock": pick(page.best_craft_in_stock()),
                    "actual_deliveries": page.actual_deliveries,
                    "delivery_note": page.actual_delivery_note(),
                })
            }
            Self::Cp(page) => {
                let counts: BTreeMap<&str, Option<i64>> = page
                    .counts
                    .iter()
                    .map(|row| (row.key.as_str(), row.quantity))
                    .collect();
                let imported_counts: BTreeMap<&str, Option<i64>> = page
                    .counts
                    .iter()
                    .map(|row| (row.key.as_str(), row.imported))
                    .collect();
                let values: BTreeMap<&str, String> = page
                    .counts
                    .iter()
                    .map(|row| (row.key.as_str(), format_money(row.market_value)))
                    .collect();
                let stock_cover: BTreeMap<&str, Value> = page
                    .counts
                    .iter()
                    .map(|row| {
                        let cover = page.stock_cover(row);
                        (
                            row.key.as_str(),
                            match cover {
                                Some(cover) => json!({
                                    "required": cover.required,
                                    "owned": cover.owned,
                                    "used": cover.used,
                                    "shortage": cover.shortage,
                                    "spare": cover.spare,
                                    "percent": cover.percent,
                                }),
                                None => Value::Null,
                            },
                        )
                    })
                    .collect();
                let routes: BTreeMap<&str, Value> = page
                    .counts
                    .iter()
                    .map(|row| {
                        (
                            row.key.as_str(),
                            match page.route(row) {
                                Some(route) => json!({
                                    "batches": route.batches,
                                    "items": route.items,
                                    "exchange_xp": route.exchange_xp,
                                }),
                                None => Value::Null,
                            },
                        )
                    })
                    .collect();
                let mixed = page.mixed_plan().map(|plan| {
                    let rows: Vec<Value> = plan
                        .rows
                        .iter()
                        .map(|row| {
                            json!({
                                "key": row.key,
                                "batches": row.batches,
                                "items": row.items,
                                "cash_value": row.cash_value,
                            })
                        })
                        .collect();
                    json!({
                        "batches": plan.batches,
                        "items": plan.items,
                        "exchange_xp": plan.exchange_xp,
                        "required_batches": plan.required_batches,
                        "short_batches": plan.short_batches,
                        "cash_value": plan.cash_value,
                        "economic_order": plan.economic_order,
                        "counts_complete": plan.counts_complete,
                        "rows": rows,
                    })
                });
                let payback = page.payback().map(|payback| {
                    json!({
                        "cash_value": payback.cash_value,
                        "break_even_days": payback.break_even_days,
                    })
                });
                json!({
                    "view": "cp",
                    "state": state,
                    "cp": page.cp,
                    "target": page.target,
                    "remaining": page.remaining(),
                    "required_xp": page.required_xp(),
                    "required_batches": page.required_batches(),
                    "plan_supported": page.plan_supported(),
                    "target_progress": page.target_progress(),
                    "counts": counts,
                    "stock_cover": stock_cover,
                    "routes": routes,
                    "mixed": mixed,
                    "payback": payback,
                    "values": values,
                    "quote": {
                        "region": page.quote_region,
                        "error": page.quote_error,
                        "priced": page.counts.iter().filter(|row| row.quote.is_some()).count(),
                    },
                    "unpriced": page
                        .counts
                        .iter()
                        .filter(|row| row.market_value.is_none())
                        .count(),
                    "example": page.example,
                    "edited": page.is_edited(),
                    "imported": {
                        "target": page.imported_target,
                        "counts": imported_counts,
                    },
                })
            }
            Self::Fairy(page) => json!({
                "view": "fairy",
                "state": state,
                "treasures": page.treasures.len(),
                "parts": page.parts_count(),
                "recorded": page.recorded.len(),
                "recorded_units": page.recorded_units(),
                "recorded_note": page.recorded_note,
                "basis": page.basis,
            }),
            Self::Gear(page) => json!({
                "view": "gear",
                "state": state,
                "builds": page.builds.len(),
                "active": page.active,
                "slots": page.slot_count(),
                "basis": page.basis,
            }),
            Self::Workerman(page) => json!({
                "view": "workerman",
                "state": state,
                "rows": page.rows.len(),
                "revision": page.revision,
                "cp": page.cp,
                "target": page.target,
                "payback": page.payback,
                "daily": page.daily,
                "priced": page.priced_count(),
                "first": page.rows.first().map(|row| json!({
                    "name": row.name,
                    "town": row.town,
                    "connection_cp": row.connection_cp,
                    "effective_per_day": row.effective_per_day,
                    "break_even_days": row.break_even_days,
                    "error": row.error,
                })),
                "note": page.note,
                "basis": page.basis,
            }),
        }
    }

    pub fn as_home(&self) -> Option<&HomePage> {
        match self {
            Self::Home(page) => Some(page.as_ref()),
            Self::BigDrops(_)
            | Self::Cp(_)
            | Self::Imperial(_)
            | Self::Market(_)
            | Self::Fairy(_)
            | Self::Gear(_)
            | Self::Workerman(_) => None,
        }
    }

    pub fn as_big_drops(&self) -> Option<&BigDropsPage> {
        match self {
            Self::BigDrops(page) => Some(page.as_ref()),
            Self::Home(_)
            | Self::Cp(_)
            | Self::Imperial(_)
            | Self::Market(_)
            | Self::Fairy(_)
            | Self::Gear(_)
            | Self::Workerman(_) => None,
        }
    }

    pub fn as_cp(&self) -> Option<&CpPage> {
        match self {
            Self::Cp(page) => Some(page.as_ref()),
            Self::Home(_)
            | Self::BigDrops(_)
            | Self::Imperial(_)
            | Self::Market(_)
            | Self::Fairy(_)
            | Self::Gear(_)
            | Self::Workerman(_) => None,
        }
    }

    pub fn as_cp_mut(&mut self) -> Option<&mut CpPage> {
        match self {
            Self::Cp(page) => Some(page.as_mut()),
            Self::Home(_)
            | Self::BigDrops(_)
            | Self::Imperial(_)
            | Self::Market(_)
            | Self::Fairy(_)
            | Self::Gear(_)
            | Self::Workerman(_) => None,
        }
    }

    pub fn as_imperial(&self) -> Option<&ImperialPage> {
        match self {
            Self::Imperial(page) => Some(page.as_ref()),
            Self::Home(_)
            | Self::BigDrops(_)
            | Self::Cp(_)
            | Self::Market(_)
            | Self::Fairy(_)
            | Self::Gear(_)
            | Self::Workerman(_) => None,
        }
    }

    pub fn as_imperial_mut(&mut self) -> Option<&mut ImperialPage> {
        match self {
            Self::Imperial(page) => Some(page.as_mut()),
            Self::Home(_)
            | Self::BigDrops(_)
            | Self::Cp(_)
            | Self::Market(_)
            | Self::Fairy(_)
            | Self::Gear(_)
            | Self::Workerman(_) => None,
        }
    }

    pub fn as_market(&self) -> Option<&MarketPage> {
        match self {
            Self::Market(page) => Some(page.as_ref()),
            Self::Home(_)
            | Self::BigDrops(_)
            | Self::Cp(_)
            | Self::Imperial(_)
            | Self::Fairy(_)
            | Self::Gear(_)
            | Self::Workerman(_) => None,
        }
    }

    pub fn as_market_mut(&mut self) -> Option<&mut MarketPage> {
        match self {
            Self::Market(page) => Some(page.as_mut()),
            Self::Home(_)
            | Self::BigDrops(_)
            | Self::Cp(_)
            | Self::Imperial(_)
            | Self::Fairy(_)
            | Self::Gear(_)
            | Self::Workerman(_) => None,
        }
    }

    pub fn as_fairy(&self) -> Option<&FairyPage> {
        match self {
            Self::Fairy(page) => Some(page.as_ref()),
            Self::Home(_)
            | Self::BigDrops(_)
            | Self::Cp(_)
            | Self::Imperial(_)
            | Self::Market(_)
            | Self::Gear(_)
            | Self::Workerman(_) => None,
        }
    }

    pub fn as_gear(&self) -> Option<&GearPage> {
        match self {
            Self::Gear(page) => Some(page.as_ref()),
            Self::Home(_)
            | Self::BigDrops(_)
            | Self::Cp(_)
            | Self::Imperial(_)
            | Self::Market(_)
            | Self::Fairy(_)
            | Self::Workerman(_) => None,
        }
    }

    pub fn as_workerman(&self) -> Option<&WorkermanPage> {
        match self {
            Self::Workerman(page) => Some(page.as_ref()),
            Self::Home(_)
            | Self::BigDrops(_)
            | Self::Cp(_)
            | Self::Imperial(_)
            | Self::Market(_)
            | Self::Fairy(_)
            | Self::Gear(_) => None,
        }
    }
}

fn required_text(object: &Map<String, Value>, field: &str) -> Result<String, String> {
    object
        .get(field)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| format!("{field} is missing"))
}

fn optional_text(object: &Map<String, Value>, field: &str) -> Option<String> {
    object
        .get(field)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

fn required_i64(object: &Map<String, Value>, field: &str) -> Result<i64, String> {
    object
        .get(field)
        .and_then(Value::as_i64)
        .ok_or_else(|| format!("{field} is missing"))
}

/// Whole, non-negative silver. A fractional value is not rounded.
fn silver(value: Option<&Value>) -> Option<i64> {
    let value = value?;
    if let Some(number) = value.as_i64() {
        return (number >= 0).then_some(number);
    }
    let number = value.as_f64()?;
    (number.is_finite()
        && number >= 0.0
        && number.fract() == 0.0
        && number <= 9_007_199_254_740_992.0)
        .then_some(number as i64)
}

/// Which part of the host has keyboard focus. A CP input owns a live draft
/// while it has focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusArea {
    Navigation,
    Rows,
    CpInput(CpField),
    ImperialMastery,
}

/// Host state that is independent of Win32. The window is a thin renderer over
/// this model, so navigation and selection stay testable without a message loop.
#[derive(Debug, Clone, PartialEq)]
pub struct PlannerModel {
    pub section: PlannerSection,
    /// Every page slot exists; a load replaces its slot and `section` selects
    /// the active one.
    pub pages: [PlannerPage; 8],
    pub selected: Option<usize>,
    pub offset: usize,
    pub focus: FocusArea,
    /// The mastery to use for the next Imperial load. A loading page cannot
    /// carry the edited value, so the host keeps it across the background read.
    pub imperial_mastery: i64,
    /// Local Imperial filters survive F5 and a section switch. They are never
    /// written to the profile.
    pub imperial_kind: ImperialKind,
    pub imperial_guru: bool,
    pub imperial_sort: ImperialSort,
    /// `None` follows the profile's saved region on the next load. A click on
    /// NA/EU pins one region without changing the saved context.
    pub market_region: Option<String>,
}

impl Default for PlannerModel {
    fn default() -> Self {
        Self {
            section: PlannerSection::Home,
            pages: [
                PlannerPage::Home(Box::default()),
                PlannerPage::BigDrops(Box::default()),
                PlannerPage::Cp(Box::default()),
                PlannerPage::Imperial(Box::default()),
                PlannerPage::Market(Box::default()),
                PlannerPage::Fairy(Box::default()),
                PlannerPage::Gear(Box::default()),
                PlannerPage::Workerman(Box::default()),
            ],
            selected: None,
            offset: 0,
            focus: FocusArea::Rows,
            imperial_mastery: 0,
            imperial_kind: ImperialKind::Cooking,
            imperial_guru: false,
            imperial_sort: ImperialSort::Buy,
            market_region: None,
        }
    }
}

impl PlannerModel {
    pub fn apply(&mut self, section: PlannerSection, result: Result<PlannerPage, String>) {
        let mut page = result.unwrap_or_else(|message| PlannerPage::unavailable(section, message));
        if let PlannerPage::Imperial(page) = &mut page {
            self.imperial_mastery = page.mastery;
            page.set_filters(self.imperial_kind, self.imperial_guru, self.imperial_sort);
        }
        if let PlannerPage::Market(page) = &page
            && let Some(region) = &page.region
        {
            self.market_region = Some(region.clone());
        }
        let ready = page.is_ready();
        let len = page.len();
        self.pages[section.index()] = page;
        if section != self.section {
            return;
        }
        if ready && len > 0 {
            let selected = self.selected.unwrap_or(0).min(len - 1);
            self.selected = Some(selected);
            self.offset = self.offset.min(len - 1);
        } else {
            self.selected = None;
            self.offset = 0;
        }
    }

    pub fn set_loading(&mut self, section: PlannerSection) {
        self.pages[section.index()] = PlannerPage::loading(section);
        if section == self.section {
            self.selected = None;
            self.offset = 0;
        }
    }

    /// Switch the visible page and clear the row cursor. The caller decides
    /// whether a refresh is needed.
    pub fn select_section(&mut self, section: PlannerSection) {
        if self.section == section {
            return;
        }
        self.section = section;
        self.selected = None;
        self.offset = 0;
    }

    pub fn page(&self) -> &PlannerPage {
        &self.pages[self.section.index()]
    }

    pub fn home(&self) -> Option<&HomePage> {
        self.page().as_home()
    }

    pub fn big_drops(&self) -> Option<&BigDropsPage> {
        self.page().as_big_drops()
    }

    pub fn cp(&self) -> Option<&CpPage> {
        self.page().as_cp()
    }

    pub fn imperial(&self) -> Option<&ImperialPage> {
        self.page().as_imperial()
    }

    pub fn market(&self) -> Option<&MarketPage> {
        self.page().as_market()
    }

    pub fn fairy(&self) -> Option<&FairyPage> {
        self.page().as_fairy()
    }

    pub fn gear(&self) -> Option<&GearPage> {
        self.page().as_gear()
    }

    pub fn workerman(&self) -> Option<&WorkermanPage> {
        self.page().as_workerman()
    }

    pub fn row_count(&self) -> usize {
        self.page().len()
    }

    pub fn select(&mut self, index: usize) {
        let len = self.row_count();
        if len == 0 {
            self.selected = None;
            return;
        }
        self.selected = Some(index.min(len - 1));
    }

    pub fn move_selection(&mut self, delta: isize) {
        let Some(selected) = self.selected else {
            return;
        };
        let last = self.row_count().saturating_sub(1) as isize;
        self.selected = Some((selected as isize + delta).clamp(0, last) as usize);
    }

    pub fn select_first(&mut self) {
        self.select(0);
    }

    pub fn select_last(&mut self) {
        let len = self.row_count();
        if len > 0 {
            self.select(len - 1);
        }
    }

    pub fn scroll_by(&mut self, delta: isize, visible: usize) {
        let max = self.row_count().saturating_sub(visible) as isize;
        self.offset = (self.offset as isize + delta).clamp(0, max.max(0)) as usize;
    }

    pub fn ensure_visible(&mut self, visible: usize) {
        let Some(selected) = self.selected else {
            return;
        };
        if visible == 0 {
            return;
        }
        if selected < self.offset {
            self.offset = selected;
        } else if selected >= self.offset + visible {
            self.offset = selected + 1 - visible;
        }
        let max = self.row_count().saturating_sub(visible);
        self.offset = self.offset.min(max);
    }

    /// Tab order for the active page. CP inputs sit between the navigation
    /// rail and the table; Big Drops keeps its two-stop order.
    pub fn focus_next(&mut self) {
        // Leaving an input applies its draft; an invalid draft is dropped.
        self.commit_cp_edit();
        let next = match (self.page(), self.focus) {
            (PlannerPage::Cp(page), FocusArea::Navigation)
                if page.state.is_ready() && page.input_count > 0 =>
            {
                FocusArea::CpInput(CpField::Target)
            }
            (PlannerPage::Cp(page), FocusArea::CpInput(CpField::Target))
                if page.input_count > 0 =>
            {
                FocusArea::CpInput(CpField::Count(0))
            }
            (PlannerPage::Cp(page), FocusArea::CpInput(CpField::Count(index)))
                if index + 1 < page.input_count =>
            {
                FocusArea::CpInput(CpField::Count(index + 1))
            }
            (PlannerPage::Imperial(page), FocusArea::Navigation) if page.accepts_mastery() => {
                FocusArea::ImperialMastery
            }
            (_, FocusArea::Rows) => FocusArea::Navigation,
            _ => FocusArea::Rows,
        };
        self.focus = next;
        if let FocusArea::CpInput(field) = next
            && let Some(page) = self.cp_page_mut()
        {
            page.begin_edit(field);
        }
        if next == FocusArea::ImperialMastery
            && let Some(page) = self.imperial_page_mut()
        {
            page.begin_edit();
        }
    }

    pub fn cp_page_mut(&mut self) -> Option<&mut CpPage> {
        self.pages[PlannerSection::Cp.index()].as_cp_mut()
    }

    /// Commit an active CP draft. `None` means no draft was active; `Some(false)`
    /// means a draft was dropped because it was empty or out of range.
    pub fn commit_cp_edit(&mut self) -> Option<bool> {
        self.cp_page_mut()?.commit_edit()
    }

    pub fn cancel_cp_edit(&mut self) {
        if let Some(page) = self.cp_page_mut() {
            page.cancel_edit();
        }
    }

    /// Focus one CP input and start a fresh draft there.
    pub fn focus_cp_input(&mut self, field: CpField) -> bool {
        self.commit_cp_edit();
        let Some(page) = self.cp_page_mut() else {
            return false;
        };
        if !page.accepts(field) {
            return false;
        }
        page.cancel_edit();
        if !page.begin_edit(field) {
            return false;
        }
        self.focus = FocusArea::CpInput(field);
        true
    }

    pub fn imperial_page_mut(&mut self) -> Option<&mut ImperialPage> {
        self.pages[PlannerSection::Imperial.index()].as_imperial_mut()
    }

    pub fn market_page_mut(&mut self) -> Option<&mut MarketPage> {
        self.pages[PlannerSection::Market.index()].as_market_mut()
    }

    /// Show the last live-refresh status without replacing the cached rows.
    pub fn set_market_live_note(&mut self, note: impl Into<String>) {
        if let Some(page) = self.market_page_mut() {
            page.live_note = Some(note.into());
        }
    }

    /// Pin the region for the next market load. The saved cache context is not
    /// changed; only the displayed region is. Returns false for an invalid or
    /// already selected region.
    pub fn select_market_region(&mut self, region: &str) -> bool {
        let region = region.trim().to_uppercase();
        if !matches!(region.as_str(), "NA" | "EU") || self.market_region.as_deref() == Some(&region)
        {
            return false;
        }
        self.market_region = Some(region);
        self.selected = None;
        self.offset = 0;
        true
    }

    pub fn commit_imperial_edit(&mut self) -> Option<bool> {
        self.imperial_page_mut()?.commit_edit()
    }

    pub fn cancel_imperial_edit(&mut self) {
        if let Some(page) = self.imperial_page_mut() {
            page.cancel_edit();
        }
    }

    pub fn focus_imperial_mastery(&mut self) -> bool {
        self.commit_imperial_edit();
        let Some(page) = self.imperial_page_mut() else {
            return false;
        };
        page.cancel_edit();
        if !page.begin_edit() {
            return false;
        }
        self.focus = FocusArea::ImperialMastery;
        true
    }

    pub fn set_imperial_mastery(&mut self, mastery: i64) {
        if (0..=3000).contains(&mastery) {
            self.imperial_mastery = mastery;
        }
    }

    /// Copy the active page filters into the host so the next load returns the
    /// same view. Called after a user toggle, never after a background load.
    pub fn remember_imperial_filters(&mut self) {
        let filters = self
            .imperial()
            .map(|page| (page.kind, page.guru_only, page.sort));
        if let Some((kind, guru, sort)) = filters {
            self.imperial_kind = kind;
            self.imperial_guru = guru;
            self.imperial_sort = sort;
        }
    }

    /// Keep the selected row inside the filtered Imperial table after a toggle.
    pub fn clamp_selection(&mut self) {
        let len = self.row_count();
        if len == 0 {
            self.selected = None;
            self.offset = 0;
            return;
        }
        let selected = self.selected.unwrap_or(0).min(len - 1);
        self.selected = Some(selected);
        self.offset = self.offset.min(len - 1);
    }

    /// Apply a preset target and keep the target input focused.
    pub fn select_cp_target(&mut self, target: i64) -> bool {
        let changed = {
            let Some(page) = self.cp_page_mut() else {
                return false;
            };
            if !page.state.is_ready() {
                return false;
            }
            let changed = page.select_target(target);
            page.begin_edit(CpField::Target);
            changed
        };
        self.focus = FocusArea::CpInput(CpField::Target);
        changed
    }
}

/// A supplied page. The caller owns profile access, so the UI cannot open a
/// database, read the CP catalog, capture pixels or write a file.
pub trait PlannerSource: Send + Sync {
    /// Read the Home snapshot. The default keeps test sources and older hosts
    /// local; the native CLI supplies the real read-only page.
    fn home(&self) -> Result<HomePage, String> {
        Err("Home is not available in this build.".to_owned())
    }
    fn big_drops(&self) -> Result<BigDropsPage, String>;
    fn cp(&self) -> Result<CpPage, String>;
    /// Build both Imperial rankings at one mastery. Cached quotes and the
    /// imported CP are read by the source, never by the window.
    fn imperial(&self, mastery: i64) -> Result<ImperialPage, String>;
    /// Read one cached region. `None` follows the saved region. This is a
    /// cache read; a live provider refresh is a separate explicit call.
    fn market(&self, region: Option<String>) -> Result<MarketPage, String>;
    /// Read the bundled Fairy catalog and the accepted recorded treasure finds.
    /// Every source must supply this page explicitly, so a missing wiring step
    /// cannot silently become an unavailable view.
    fn fairy(&self) -> Result<FairyPage, String>;
    /// Read the imported `vision-gear-v1` builds. The default keeps test
    /// sources and older hosts local; the native CLI supplies the real page.
    fn gear(&self) -> Result<GearPage, String> {
        Err("Gear Studio is not available in this build.".to_owned())
    }
    /// Read the cached Workerman reference and model its jobs. The source owns
    /// profile and quote access; the window only renders the supplied page.
    fn workerman(&self) -> Result<WorkermanPage, String>;
    /// Fetch live provider quotes for exact cached IDs and write them through
    /// the shared cache. The default keeps test sources and older hosts local.
    fn refresh_market(&self, _region: String, _ids: Vec<i64>) -> Result<usize, String> {
        Err("Live quote refresh is not available in this build.".to_owned())
    }
}

#[derive(Debug, Clone, Default)]
pub struct PlannerOptions {
    /// Test/diagnostic aid: close the window after this long.
    pub run_for: Option<Duration>,
}

/// Run the shared native planner window. On non-Windows targets the host is not
/// available; the domain rules and page model still compile and test there.
#[cfg(windows)]
pub fn run(source: Arc<dyn PlannerSource>, options: PlannerOptions) -> Result<(), UiError> {
    crate::planner_window::run(source, options)
}

#[cfg(not(windows))]
pub fn run(_source: Arc<dyn PlannerSource>, _options: PlannerOptions) -> Result<(), UiError> {
    Err(UiError::Unsupported)
}

/// One unscaled rectangle. Layout returns physical pixels; `scale` only changes
/// the spacing, not the page content.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn right(self) -> f32 {
        self.x + self.width
    }

    pub fn bottom(self) -> f32 {
        self.y + self.height
    }

    pub fn contains(self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
}

/// The target presets shown next to the CP input, in the same order as the
/// native Tk target picker.
pub const CP_PRESETS: [i64; 6] = [500, 510, 525, 550, 575, 600];

/// The CP input strip has one field per shipped byproduct. A future catalog
/// product keeps a read-only table row until the form gains a field for it.
pub const CP_COUNT_INPUTS: usize = 3;

/// Exchange EXP for one whole byproduct bundle. The CP domain uses 900.
const CP_BATCH_XP: f64 = 900.0;

/// The height of the CP input strip above the table, including the target
/// progress line and bar.
pub const CP_FORM_HEIGHT: f32 = 120.0;

/// Rectangles for the CP target and byproduct inputs. The form is drawn only
/// for the CP view; Big Drops keeps the full table height.
#[derive(Debug, Clone, PartialEq)]
pub struct CpFormLayout {
    pub area: Rect,
    pub target_field: Rect,
    pub presets: [Rect; 6],
    pub count_fields: [Rect; CP_COUNT_INPUTS],
    pub count_labels: [Rect; CP_COUNT_INPUTS],
    /// Text line under the count fields: current/target CP, remaining and EXP.
    pub progress_text: Rect,
    /// The thin bar under `progress_text`.
    pub progress: Rect,
}

impl CpFormLayout {
    pub fn field_at(&self, x: f32, y: f32) -> Option<CpField> {
        if self.target_field.contains(x, y) {
            return Some(CpField::Target);
        }
        self.count_fields
            .iter()
            .position(|field| field.contains(x, y))
            .map(CpField::Count)
    }

    pub fn preset_at(&self, x: f32, y: f32) -> Option<i64> {
        self.presets
            .iter()
            .position(|preset| preset.contains(x, y))
            .map(|index| CP_PRESETS[index])
    }
}

/// Fixed offsets inside the CP detail rail. The three panel rectangles keep the
/// route, stock and payback content testable without reading pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CpDetailLayout {
    pub name: Rect,
    pub meta: Rect,
    pub route: Rect,
    pub stock: Rect,
    pub payback: Rect,
    pub plan: Rect,
    pub pie: Rect,
    pub hole: Rect,
    pub legend: Rect,
}

impl CpDetailLayout {
    pub fn for_rect(area: Rect, scale: f32) -> Self {
        let scale = scale.clamp(0.75, 4.0);
        let x = area.x + 16.0 * scale;
        let width = (area.width - 32.0 * scale).max(0.0);
        let route = Rect::new(x, area.y + 74.0 * scale, width, 42.0 * scale);
        let stock = Rect::new(x, route.bottom() + 5.0 * scale, width, 54.0 * scale);
        let payback = Rect::new(x, stock.bottom() + 5.0 * scale, width, 42.0 * scale);
        let plan = Rect::new(x, payback.bottom() + 5.0 * scale, width, 34.0 * scale);
        let pie = Rect::new(
            stock.x + 8.0 * scale,
            stock.y + 16.0 * scale,
            34.0 * scale,
            34.0 * scale,
        );
        Self {
            name: Rect::new(x, area.y + 36.0 * scale, width, 18.0 * scale),
            meta: Rect::new(x, area.y + 56.0 * scale, width, 13.0 * scale),
            route,
            stock,
            payback,
            plan,
            pie,
            hole: Rect::new(
                pie.x + 9.0 * scale,
                pie.y + 9.0 * scale,
                16.0 * scale,
                16.0 * scale,
            ),
            legend: Rect::new(
                pie.right() + 8.0 * scale,
                stock.y + 17.0 * scale,
                (width - 58.0 * scale).max(0.0),
                34.0 * scale,
            ),
        }
    }
}

/// Click targets and the mastery field for the Imperial header strip. They sit
/// under the header title, so the page needs no extra form height.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImperialControls {
    pub cooking: Rect,
    pub alchemy: Rect,
    pub guru: Rect,
    pub sort: Rect,
    pub mastery_label: Rect,
    pub mastery: Rect,
}

impl ImperialControls {
    pub fn for_header(header: Rect, scale: f32) -> Self {
        let scale = scale.clamp(0.75, 4.0);
        let y = header.y + 66.0 * scale;
        let height = 24.0 * scale;
        let gap = 6.0 * scale;
        let x = header.x;
        let cooking = Rect::new(x, y, 74.0 * scale, height);
        let alchemy = Rect::new(cooking.right() + gap, y, 74.0 * scale, height);
        let guru = Rect::new(alchemy.right() + 10.0 * scale, y, 98.0 * scale, height);
        let sort = Rect::new(guru.right() + gap, y, 112.0 * scale, height);
        let mastery_label = Rect::new(sort.right() + 12.0 * scale, y, 62.0 * scale, height);
        let mastery = Rect::new(mastery_label.right(), y, 58.0 * scale, height);
        Self {
            cooking,
            alchemy,
            guru,
            sort,
            mastery_label,
            mastery,
        }
    }
}

/// Region, cache-reload and live-refresh targets for the Market header strip.
/// Reload means re-read the local SQLite cache; live refresh asks Arsha for the
/// visible cached IDs and writes through the shared quote cache.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MarketControls {
    pub na: Rect,
    pub eu: Rect,
    pub reload: Rect,
    pub live: Rect,
}

impl MarketControls {
    pub fn for_header(header: Rect, scale: f32) -> Self {
        let scale = scale.clamp(0.75, 4.0);
        let y = header.y + 66.0 * scale;
        let height = 24.0 * scale;
        let gap = 6.0 * scale;
        let na = Rect::new(header.x, y, 48.0 * scale, height);
        let eu = Rect::new(na.right() + gap, y, 48.0 * scale, height);
        let reload = Rect::new(eu.right() + 12.0 * scale, y, 132.0 * scale, height);
        let live = Rect::new(reload.right() + 6.0 * scale, y, 150.0 * scale, height);
        Self {
            na,
            eu,
            reload,
            live,
        }
    }
}

/// The host layout. The navigation and the detail rail stay fixed; the table
/// takes the remaining width. A minimum window size keeps every region usable.
#[derive(Debug, Clone, PartialEq)]
pub struct PlannerLayout {
    pub nav: Rect,
    pub nav_items: [Rect; 8],
    pub header: Rect,
    pub imperial_controls: ImperialControls,
    pub market_controls: MarketControls,
    pub summary: [Rect; 3],
    pub cp_form: Option<CpFormLayout>,
    pub table: Rect,
    pub table_header: Rect,
    pub table_rows: Rect,
    pub detail: Rect,
    pub footer: Rect,
    pub row_height: f32,
}

impl PlannerLayout {
    pub fn for_size(width: f32, height: f32, scale: f32) -> Self {
        Self::for_page(width, height, scale, false)
    }

    /// Lay out one page. `cp_form` reserves the CP input strip and moves the
    /// table and detail rail below it.
    pub fn for_page(width: f32, height: f32, scale: f32, cp_form: bool) -> Self {
        let scale = scale.clamp(0.75, 4.0);
        let width = width.max(1.0);
        let height = height.max(1.0);
        let pad = 24.0 * scale;
        let nav_width = 232.0 * scale;
        let gap = 18.0 * scale;
        let header_height = 96.0 * scale;
        let summary_height = 84.0 * scale;
        let footer_height = 30.0 * scale;
        let detail_width = 280.0 * scale;
        let row_height = 34.0 * scale;
        let table_header_height = 30.0 * scale;

        let nav = Rect::new(pad, pad, nav_width, (height - 2.0 * pad).max(0.0));
        let main_x = pad + nav_width + gap;
        let main_width = (width - pad - main_x).max(0.0);
        let header = Rect::new(main_x, pad, main_width, header_height);
        let summary_y = pad + header_height + gap;
        let card_gap = 12.0 * scale;
        let card_width = ((main_width - 2.0 * card_gap) / 3.0).max(0.0);
        let summary = [
            Rect::new(main_x, summary_y, card_width, summary_height),
            Rect::new(
                main_x + card_width + card_gap,
                summary_y,
                card_width,
                summary_height,
            ),
            Rect::new(
                main_x + 2.0 * (card_width + card_gap),
                summary_y,
                card_width,
                summary_height,
            ),
        ];
        let content_y = summary_y + summary_height + gap;
        let form_height = if cp_form { CP_FORM_HEIGHT * scale } else { 0.0 };
        let content_y = content_y + if cp_form { form_height + gap } else { 0.0 };
        let content_height = (height - pad - footer_height - content_y).max(0.0);
        let table_width = (main_width - detail_width - gap).max(0.0);
        let table = Rect::new(main_x, content_y, table_width, content_height);
        let table_header = Rect::new(
            table.x,
            table.y,
            table.width,
            table_header_height.min(content_height),
        );
        let table_rows = Rect::new(
            table_header.x,
            table_header.bottom(),
            table_header.width,
            (content_height - table_header.height).max(0.0),
        );
        let detail = Rect::new(
            main_x + table_width + gap,
            content_y,
            detail_width,
            content_height,
        );
        let footer = Rect::new(
            main_x,
            height - pad - footer_height,
            main_width,
            footer_height,
        );
        let mut nav_items = [Rect::new(0.0, 0.0, 0.0, 0.0); 8];
        for (index, item) in nav_items.iter_mut().enumerate() {
            *item = Rect::new(
                nav.x + 12.0 * scale,
                nav.y + (104.0 + index as f32 * 46.0) * scale,
                (nav.width - 24.0 * scale).max(0.0),
                42.0 * scale,
            );
        }
        let cp_form = cp_form.then(|| {
            let area = Rect::new(
                main_x,
                summary_y + summary_height + gap,
                main_width,
                form_height,
            );
            let form_pad = 14.0 * scale;
            let label_width = 92.0 * scale;
            let field_width = 96.0 * scale;
            let field_height = 26.0 * scale;
            let row1 = area.y + 10.0 * scale;
            let target_field = Rect::new(
                area.x + form_pad + label_width,
                row1,
                field_width,
                field_height,
            );
            let preset_width = 46.0 * scale;
            let preset_gap = 6.0 * scale;
            let mut presets = [Rect::new(0.0, 0.0, 0.0, 0.0); CP_PRESETS.len()];
            let mut x = target_field.right() + 14.0 * scale;
            for preset in presets.iter_mut() {
                *preset = Rect::new(x, row1, preset_width, field_height);
                x += preset_width + preset_gap;
            }
            let row2 = area.y + 56.0 * scale;
            let column_gap = 12.0 * scale;
            let column_width = ((area.width - 2.0 * form_pad - 2.0 * column_gap) / 3.0).max(0.0);
            let mut count_fields = [Rect::new(0.0, 0.0, 0.0, 0.0); CP_COUNT_INPUTS];
            let mut count_labels = [Rect::new(0.0, 0.0, 0.0, 0.0); CP_COUNT_INPUTS];
            for (index, (field, label)) in count_fields
                .iter_mut()
                .zip(count_labels.iter_mut())
                .enumerate()
            {
                let column_x = area.x + form_pad + index as f32 * (column_width + column_gap);
                *field = Rect::new(
                    column_x + (column_width - field_width).max(0.0),
                    row2,
                    field_width,
                    field_height,
                );
                *label = Rect::new(
                    column_x,
                    row2,
                    (column_width - field_width - 8.0 * scale).max(0.0),
                    field_height,
                );
            }
            let progress_text = Rect::new(
                area.x + form_pad,
                area.y + 86.0 * scale,
                (area.width - 2.0 * form_pad).max(0.0),
                14.0 * scale,
            );
            let progress = Rect::new(
                area.x + form_pad,
                area.y + 104.0 * scale,
                (area.width - 2.0 * form_pad).max(0.0),
                6.0 * scale,
            );
            CpFormLayout {
                area,
                target_field,
                presets,
                count_fields,
                count_labels,
                progress_text,
                progress,
            }
        });
        Self {
            nav,
            nav_items,
            header,
            imperial_controls: ImperialControls::for_header(header, scale),
            market_controls: MarketControls::for_header(header, scale),
            summary,
            cp_form,
            table,
            table_header,
            table_rows,
            detail,
            footer,
            row_height,
        }
    }

    pub fn nav_item(&self, section: PlannerSection) -> Rect {
        self.nav_items[section.index()]
    }

    pub fn visible_rows(&self) -> usize {
        (self.table_rows.height / self.row_height).floor().max(0.0) as usize
    }

    /// The row under a client point, considering the current scroll offset.
    pub fn row_at(&self, x: f32, y: f32, offset: usize, len: usize) -> Option<usize> {
        if !self.table_rows.contains(x, y) || self.row_height <= 0.0 {
            return None;
        }
        let slot = ((y - self.table_rows.y) / self.row_height).floor().max(0.0) as usize;
        let index = offset + slot;
        (slot < self.visible_rows() && index < len).then_some(index)
    }
}

/// Group a non-negative whole number with commas.
pub fn grouped(value: i64) -> String {
    let digits = value.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + 1);
    if value < 0 {
        out.push('-');
    }
    for (index, character) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(character);
    }
    out
}

/// Silver shown only when it is a whole amount; an absent or fractional value
/// is unpriced, never rounded.
pub fn format_silver(value: Option<i64>) -> String {
    value.map(grouped).unwrap_or_else(|| "Unpriced".to_owned())
}

pub fn format_count(value: Option<i64>) -> String {
    value.map(grouped).unwrap_or_else(|| "—".to_owned())
}

/// The two text lines in the ROUTE panel. The second line is whole-bundle EXP,
/// not the exact fractional EXP in the progress line.
pub fn format_route(route: CpRoute) -> (String, String) {
    (
        format!(
            "{} whole bundles · {} items",
            format_count(Some(route.batches)),
            format_count(Some(route.items))
        ),
        format!("{} exchange EXP", format_count(Some(route.exchange_xp))),
    )
}

/// Compact cash from a cached quote or allocation. It uses the same B/M scale
/// as the browser planner; an absent or invalid value stays `Unpriced`.
pub fn format_money(value: Option<f64>) -> String {
    let Some(value) = value.filter(|value| value.is_finite() && *value >= 0.0) else {
        return "Unpriced".to_owned();
    };
    if value >= 1_000_000_000.0 {
        format!("{:.2}B", value / 1_000_000_000.0)
    } else if value >= 1_000_000.0 {
        format!("{:.2}M", value / 1_000_000.0)
    } else {
        grouped(value.round() as i64)
    }
}

/// Profit and loss use the same compact scale as cash. A negative result is a
/// real modeled loss, not an unpriced value; only an absent number is
/// `Unpriced`.
pub fn format_profit(value: Option<f64>) -> String {
    match value.filter(|value| value.is_finite()) {
        Some(value) if value < 0.0 => format!("-{}", format_money(Some(-value))),
        Some(value) => format_money(Some(value)),
        None => "Unpriced".to_owned(),
    }
}

/// The two text lines in the PAYBACK panel. Missing price or income stays
/// explicit; a zero-cost plan says so instead of claiming a recovery time.
pub fn format_payback(payback: Option<CpPayback>) -> (String, String) {
    match payback {
        Some(payback) => (
            format_money(payback.cash_value),
            payback
                .break_even_days
                .map(|days| format!("{days:.1} days"))
                .unwrap_or_else(|| {
                    if payback.cash_value == Some(0.0) {
                        "No investment".to_owned()
                    } else if payback.cash_value.is_some() {
                        "Needs income plan".to_owned()
                    } else {
                        "Needs quote + income".to_owned()
                    }
                }),
        ),
        None => ("—".to_owned(), "Route needed".to_owned()),
    }
}

/// The two lines in the MIXED PLAN panel. The first line holds whole-bundle
/// progress and cash. The second lists every spent product in the chosen order.
/// Unknown stock and price stay explicit; a short plan is never shown as full.
pub fn format_mixed_plan(plan: Option<&CpMixedPlan>) -> (String, String) {
    let Some(plan) = plan else {
        return ("—".to_owned(), "Mixed plan unavailable".to_owned());
    };
    if plan.required_batches == 0 {
        return (
            "Target reached · 0 bundles".to_owned(),
            "No exchange needed".to_owned(),
        );
    }
    let batch_text = if plan.counts_complete {
        format!(
            "{} / {} bundles",
            format_count(Some(plan.batches)),
            format_count(Some(plan.required_batches))
        )
    } else {
        format!(
            "known {} / {} bundles",
            format_count(Some(plan.batches)),
            format_count(Some(plan.required_batches))
        )
    };
    let line = format!(
        "{} · {} items · {}",
        batch_text,
        format_count(Some(plan.items)),
        format_money(plan.cash_value)
    );
    let spent: Vec<String> = plan
        .rows
        .iter()
        .filter(|row| row.batches > 0)
        .map(|row| {
            format!(
                "{} {}",
                short_product(&row.key),
                format_count(Some(row.batches))
            )
        })
        .collect();
    let allocation = if spent.is_empty() {
        "no whole bundles".to_owned()
    } else {
        spent.join(" + ")
    };
    let order = if !plan.counts_complete {
        "unknown stock"
    } else if plan.economic_order {
        "lowest cash"
    } else {
        "catalog order"
    };
    (line, format!("{allocation} · {order}"))
}

/// A compact product label for the narrow plan line. The table keeps the full
/// catalog name; the plan line uses the stable short key.
fn short_product(key: &str) -> String {
    let mut chars = key.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
        None => "—".to_owned(),
    }
}

/// Current CP with its progress. A missing CP stays a dash; a missing percent
/// does not invent 0 %.
pub fn format_cp(cp: Option<i64>, percent: Option<f64>) -> String {
    match cp {
        None => "—".to_owned(),
        Some(cp) => match percent {
            Some(percent) => format!("{} · {percent:.2}%", grouped(cp)),
            None => grouped(cp),
        },
    }
}

/// A compact heat note for the narrow summary card. A measured ratio replaces
/// the longer sentence; without one, the full basis note stays explicit.
pub fn format_heat_note(heat: &BigDropHeat) -> String {
    heat.ratio
        .map(|ratio| format!("{ratio:.1}× your recorded pace"))
        .unwrap_or_else(|| heat.note.clone())
}

/// Observed time is shown only when Big Drops captured it.
pub fn format_observed(seconds: Option<f64>) -> String {
    match seconds {
        None => "Not captured".to_owned(),
        Some(seconds) if seconds < 60.0 => format!("{seconds:.0} observed seconds"),
        Some(seconds) => format!("{:.1} observed minutes", seconds / 60.0),
    }
}

/// Trim a recorded timestamp to readable seconds without changing its value.
pub fn format_recorded(at: &str) -> String {
    let text = at.replacen('T', " ", 1);
    let Some(dot) = text.find('.') else {
        return text;
    };
    let rest = &text[dot + 1..];
    let end = rest.find(['+', '-', 'Z']).unwrap_or(rest.len());
    if end > 0
        && rest[..end]
            .chars()
            .all(|character| character.is_ascii_digit())
    {
        format!("{}{}", &text[..dot], &rest[end..])
    } else {
        text
    }
}

/// Compact cached-market timestamp: `MM-DD HH:MM` for an ISO value, otherwise
/// the existing readable value. A missing timestamp is never filled in.
pub fn format_market_time(at: &str) -> String {
    let text = format_recorded(at);
    let bytes = text.as_bytes();
    if bytes.len() >= 16
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes[10] == b' '
        && let Some(short) = text.get(5..16)
    {
        return short.to_owned();
    }
    text
}

/// Detail-rail timestamp: `YYYY-MM-DD HH:MM` for an ISO value. The rail has
/// room for the year, so it keeps the date context that the table drops.
pub fn format_market_detail_time(at: &str) -> String {
    let text = format_recorded(at);
    let bytes = text.as_bytes();
    if bytes.len() >= 16
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes[10] == b' '
        && let Some(full) = text.get(0..16)
    {
        return full.to_owned();
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn journal() -> Value {
        let entries = vec![
            json!({
                "id": 4,
                "at": "2026-12-09T10:03:00+00:00",
                "item": "Archaeologist's Map Piece",
                "quantity": 1,
                "category": "Treasure",
                "detail": "A component for the Archaeologist's Map.",
                "source": "https://example.test/wiki",
                "session_id": "run-1",
                "observed_seconds": 123.5,
                "unit_price": null,
                "value": null,
                "price_source": "Unpriced",
                "lifetime_units": 1,
                "first_at": "2026-12-09T10:03:00+00:00"
            }),
            json!({
                "id": 2,
                "at": "2026-12-09T10:01:00+00:00",
                "item": "Test Huge Drop",
                "quantity": 2,
                "category": "Huge Drop",
                "detail": "A test item.",
                "source": "https://example.test/market",
                "session_id": null,
                "observed_seconds": null,
                "unit_price": 12000000000_i64,
                "value": 24000000000_i64,
                "price_source": "Central Market (NA)",
                "lifetime_units": 2,
                "first_at": "2026-12-09T10:01:00+00:00"
            }),
        ];
        let latest = entries[0].clone();
        json!({
            "entries": entries,
            "latest": latest,
            "totals": [],
            "lifetime_units": 3,
            "lifetime_events": 2,
            "basis": "Accepted recorded loot only."
        })
    }

    #[test]
    fn a_journal_maps_without_inventing_missing_values() {
        let page = BigDropsPage::from_journal(&journal()).unwrap();
        assert!(page.state.is_ready());
        assert_eq!(page.entries.len(), 2);
        assert_eq!(page.entries[0].category, "Treasure");
        assert_eq!(page.entries[0].observed_seconds, Some(123.5));
        assert_eq!(page.entries[0].session_id.as_deref(), Some("run-1"));
        assert_eq!(page.entries[0].value, None);
        assert_eq!(page.entries[1].value, Some(24_000_000_000));
        assert_eq!(page.lifetime_events, Some(2));
        assert_eq!(page.lifetime_units, Some(3));
        assert_eq!(page.latest().unwrap().id, 4);
        assert_eq!(
            format_recorded(&page.entries[0].at),
            "2026-12-09 10:03:00+00:00"
        );
        assert_eq!(
            format_recorded("2026-12-09T10:03:00.000-05:00"),
            "2026-12-09 10:03:00-05:00"
        );
        assert_eq!(
            format_recorded("2026-12-09T10:03:00.250Z"),
            "2026-12-09 10:03:00Z"
        );
    }

    #[test]
    fn market_timestamps_stay_compact() {
        assert_eq!(
            format_market_time("2026-12-13T12:00:00+00:00"),
            "12-13 12:00"
        );
        assert_eq!(
            format_market_detail_time("2026-12-13T12:00:00+00:00"),
            "2026-12-13 12:00"
        );
        assert_eq!(format_market_time("not a timestamp"), "not a timestamp");
        assert_eq!(
            format_market_detail_time("not a timestamp"),
            "not a timestamp"
        );
    }

    fn snapshot() -> Value {
        let mut value = journal();
        value["heat"] = json!({
            "title": "INFERNO",
            "score": 100,
            "ratio": 12.0,
            "basis": "Your history · 3 completed runs · 6 big-drop events",
            "note": "12.0× your recorded big-drop pace at this spot.",
            "on_fire": true,
            "message": "You're on fire. Strike while the iron is hot!",
            "footnote": "A celebration of recorded luck. Your next-drop chance is unchanged."
        });
        value["baseline"] = json!({"runs": 3, "seconds": 10800.0, "hits": 6});
        value["session_id"] = json!("run-1");
        value["observed_seconds"] = json!(600.0);
        value["current_events"] = json!(2);
        value["current_units"] = json!(2);
        value["comparisons"] = json!([
            {
                "item": "Kabua's Artifact",
                "category": "Jackpot",
                "detail": "Full artifact.",
                "source": "https://example.test/kabua",
                "global_odds": null,
                "lifetime_units": 1,
                "events": 1,
                "first_at": "2026-12-09T10:03:00+00:00",
                "personal_hours_per_event": 1.0,
                "sample_runs": 3,
                "sample_hours": 3.0,
                "sample_events": 3,
                "comparison": "Global odds not established here; no numerical rarity ranking is claimed."
            },
            {
                "item": "Archaeologist's Map Piece",
                "category": "Treasure",
                "detail": "A component for the Archaeologist's Map.",
                "source": "https://example.test/treasure",
                "global_odds": null,
                "lifetime_units": 0,
                "events": 0,
                "first_at": null,
                "personal_hours_per_event": null,
                "sample_runs": 3,
                "sample_hours": 3.0,
                "sample_events": 0,
                "comparison": "Global odds not established here; no numerical rarity ranking is claimed."
            }
        ]);
        value
    }

    #[test]
    fn a_snapshot_maps_heat_baseline_and_personal_rarity() {
        let page = BigDropsPage::from_snapshot(&snapshot()).unwrap();
        assert!(page.state.is_ready());
        let heat = page.heat.as_ref().unwrap();
        assert_eq!(heat.title, "INFERNO");
        assert_eq!(heat.score, 100);
        assert_eq!(heat.ratio, Some(12.0));
        assert!(heat.on_fire);
        assert_eq!(format_heat_note(heat), "12.0× your recorded pace");
        assert_eq!(
            page.baseline,
            Some(BigDropBaseline {
                runs: 3,
                seconds: 10_800.0,
                hits: 6
            })
        );
        assert_eq!(page.session_id.as_deref(), Some("run-1"));
        assert_eq!(page.observed_seconds, Some(600.0));
        assert_eq!(page.current_events, Some(2));
        assert_eq!(page.current_units, Some(2));
        assert_eq!(page.comparisons.len(), 2);
        assert_eq!(page.comparisons[0].personal_hours_per_event, Some(1.0));
        let rarity = page.rarity_rows(3);
        assert_eq!(rarity.len(), 1, "only an owned row leads the shelf");
        assert_eq!(rarity[0].item, "Kabua's Artifact");
    }

    #[test]
    fn rarity_rows_keep_owned_trophies_before_measured_samples() {
        let mut value = snapshot();
        let comparisons = value["comparisons"].as_array_mut().unwrap();
        let mut owned = comparisons[0].clone();
        owned["item"] = json!("Owned Trophy");
        owned["lifetime_units"] = json!(2);
        owned["personal_hours_per_event"] = Value::Null;
        owned["sample_events"] = json!(0);
        comparisons.push(owned);
        let mut measured = comparisons[1].clone();
        measured["item"] = json!("Measured Sample");
        measured["personal_hours_per_event"] = json!(2.0);
        measured["sample_runs"] = json!(3);
        measured["sample_events"] = json!(3);
        comparisons.push(measured);

        let page = BigDropsPage::from_snapshot(&value).unwrap();
        let rows = page.rarity_rows(2);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].item, "Kabua's Artifact");
        assert_eq!(rows[1].item, "Owned Trophy");
        assert_eq!(page.rarity_rows(10).len(), 3);
    }

    #[test]
    fn a_partial_snapshot_is_unavailable_not_a_fake_spark() {
        let mut value = snapshot();
        value.as_object_mut().unwrap().remove("heat");
        assert!(BigDropsPage::from_snapshot(&value).is_err());
        let mut value = snapshot();
        value["heat"]["score"] = json!(101);
        assert!(BigDropsPage::from_snapshot(&value).is_err());
        let mut value = snapshot();
        value.as_object_mut().unwrap().remove("baseline");
        assert!(BigDropsPage::from_snapshot(&value).is_err());
        let mut value = snapshot();
        value["comparisons"][0]["sample_events"] = Value::Null;
        assert!(BigDropsPage::from_snapshot(&value).is_err());
    }

    #[test]
    fn the_latest_summary_comes_from_the_contract() {
        let mut value = journal();
        value["latest"] = value["entries"][1].clone();
        let page = BigDropsPage::from_journal(&value).unwrap();
        assert_eq!(page.latest().unwrap().id, 2);
        assert_eq!(page.entries[0].id, 4);
    }

    #[test]
    fn a_malformed_or_partial_journal_is_unavailable_not_zero() {
        assert!(BigDropsPage::from_journal(&json!({})).is_err());
        let mut value = journal();
        value.as_object_mut().unwrap().remove("lifetime_events");
        assert!(BigDropsPage::from_journal(&value).is_err());
        let mut value = journal();
        value["entries"][0].as_object_mut().unwrap().remove("item");
        assert!(BigDropsPage::from_journal(&value).is_err());
        let mut value = journal();
        value["latest"] = Value::Null;
        assert!(BigDropsPage::from_journal(&value).is_err());
        let mut value = journal();
        value.as_object_mut().unwrap().remove("latest");
        assert!(BigDropsPage::from_journal(&value).is_err());
        assert!(BigDropsPage::from_journal(&json!({"entries": []})).is_err());
    }

    #[test]
    fn fractional_or_negative_silver_stays_unknown() {
        assert_eq!(silver(Some(&json!(12.5))), None);
        assert_eq!(silver(Some(&json!(-1))), None);
        assert_eq!(silver(Some(&json!(12))), Some(12));
        assert_eq!(format_silver(None), "Unpriced");
        assert_eq!(format_silver(Some(9_350_000_000)), "9,350,000,000");
        assert_eq!(format_count(None), "—");
        assert_eq!(format_observed(None), "Not captured");
        assert_eq!(format_observed(Some(30.0)), "30 observed seconds");
        assert_eq!(format_observed(Some(90.0)), "1.5 observed minutes");
    }

    fn cp_products() -> Vec<CpProduct> {
        vec![
            CpProduct {
                key: "catalyst".to_owned(),
                name: "Mysterious Catalyst".to_owned(),
                batch: Some(10),
                xp: 900,
            },
            CpProduct {
                key: "witch".to_owned(),
                name: "Witch's Delicacy".to_owned(),
                batch: Some(10),
                xp: 900,
            },
            CpProduct {
                key: "leaf".to_owned(),
                name: "Blush Leaf".to_owned(),
                batch: Some(20),
                xp: 900,
            },
        ]
    }

    fn cp_state() -> Value {
        json!({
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

    fn cp_curve() -> Vec<i64> {
        vec![100; 600]
    }

    #[test]
    fn cp_state_maps_counts_and_target_without_prices() {
        let page = CpPage::from_state(&cp_state(), &cp_products());
        assert!(page.state.is_ready());
        assert_eq!(page.cp, Some(490));
        assert_eq!(page.percent, Some(19.26));
        assert_eq!(page.target, Some(500));
        assert_eq!(page.remaining(), Some(10));
        assert!(!page.example);
        assert!(page.basis.contains("byproduct counts"));
        assert_eq!(page.imported_at, "2026-12-09T12:00:00Z");
        assert_eq!(page.counts.len(), 3);
        assert_eq!(page.input_count, 3);
        assert_eq!(page.counts[0].key, "catalyst");
        assert_eq!(page.counts[0].name, "Mysterious Catalyst");
        assert_eq!(page.counts[0].quantity, Some(750_000));
        assert_eq!(page.counts[0].imported, Some(750_000));
        assert_eq!(page.counts[0].batch, Some(10));
        assert_eq!(page.counts[0].batches, Some(75_000));
        assert_eq!(page.counts[0].leftover, Some(0));
        assert_eq!(page.counts[0].market_value, None);
        assert_eq!(format_money(page.counts[0].market_value), "Unpriced");
        assert_eq!(page.counts[1].quantity, Some(0));
        assert_eq!(page.counts[1].batches, Some(0));
        assert_eq!(page.counts[2].key, "leaf");
        assert_eq!(page.counts[2].quantity, None);
        assert_eq!(page.counts[2].imported, None);
        assert_eq!(page.counts[2].batches, None);
        assert!(!page.is_edited());
        assert_eq!(format_cp(page.cp, page.percent), "490 · 19.26%");
    }

    #[test]
    fn the_cp_target_plan_uses_whole_bundles_and_keeps_missing_counts_unknown() {
        let page = CpPage::from_state_with_curve(&cp_state(), &cp_products(), &cp_curve());
        assert_eq!(page.required_batches(), Some(2));
        assert!((page.required_xp().unwrap() - 980.74).abs() < 1e-6);
        let catalyst = &page.counts[0];
        assert_eq!(page.required_items(catalyst), Some(20));
        assert_eq!(page.shortage(catalyst), Some(0));
        assert_eq!(page.leftover(catalyst), Some(749_980));
        let witch = &page.counts[1];
        assert_eq!(page.required_items(witch), Some(20));
        assert_eq!(page.shortage(witch), Some(20));
        assert_eq!(page.leftover(witch), Some(0));
        let leaf = &page.counts[2];
        assert_eq!(page.required_items(leaf), Some(40));
        assert_eq!(page.shortage(leaf), None);
        assert_eq!(page.leftover(leaf), None);
    }

    #[test]
    fn the_cp_target_plan_updates_after_a_target_edit() {
        let mut page = CpPage::from_state_with_curve(&cp_state(), &cp_products(), &cp_curve());
        assert!(page.select_target(600));
        assert_eq!(page.required_batches(), Some(13));
        assert!((page.required_xp().unwrap() - 10_980.74).abs() < 1e-6);
        assert_eq!(page.required_items(&page.counts[2]), Some(260));
    }

    #[test]
    fn without_a_curve_the_cp_target_plan_stays_unknown() {
        let page = CpPage::from_state(&cp_state(), &cp_products());
        assert_eq!(page.required_xp(), None);
        assert_eq!(page.required_batches(), None);
        assert_eq!(page.required_items(&page.counts[0]), None);
        assert_eq!(page.shortage(&page.counts[0]), None);
        assert_eq!(page.leftover(&page.counts[0]), None);
    }

    #[test]
    fn the_cp_target_progress_and_stock_cover_use_exact_counts() {
        let page = CpPage::from_state_with_curve(&cp_state(), &cp_products(), &cp_curve());
        let progress = page.target_progress().unwrap();
        assert!((progress - 490.1926 / 500.0).abs() < 1e-9);
        assert_eq!(
            page.stock_cover(&page.counts[0]),
            Some(CpStockCover {
                required: 20,
                owned: 750_000,
                used: 20,
                shortage: 0,
                spare: 749_980,
                percent: 100,
            })
        );
        assert_eq!(
            page.stock_cover(&page.counts[1]),
            Some(CpStockCover {
                required: 20,
                owned: 0,
                used: 0,
                shortage: 20,
                spare: 0,
                percent: 0,
            })
        );
        assert_eq!(page.stock_cover(&page.counts[2]), None);
        assert!(
            CpPage::from_state(&cp_state(), &cp_products())
                .target_progress()
                .is_some(),
            "CP progress does not need the exchange curve"
        );
    }

    #[test]
    fn a_short_stock_never_rounds_to_one_hundred_percent() {
        let mut state = cp_state();
        state["cp_plan"]["target"] = json!(600);
        state["cp_plan"]["counts"] = json!({
            "catalyst": 129,
            "witch": 0,
            "leaf": 259
        });
        let page = CpPage::from_state_with_curve(&state, &cp_products(), &cp_curve());
        let leaf = &page.counts[2];
        assert_eq!(
            page.stock_cover(leaf),
            Some(CpStockCover {
                required: 260,
                owned: 259,
                used: 259,
                shortage: 1,
                spare: 0,
                percent: 99,
            })
        );
    }

    #[test]
    fn the_cp_route_and_payback_keep_cash_unknown() {
        let page = CpPage::from_state_with_curve(&cp_state(), &cp_products(), &cp_curve());
        assert_eq!(
            page.route(&page.counts[0]),
            Some(CpRoute {
                batches: 2,
                items: 20,
                exchange_xp: 1_800,
            })
        );
        assert_eq!(
            page.route(&page.counts[2]),
            Some(CpRoute {
                batches: 2,
                items: 40,
                exchange_xp: 1_800,
            })
        );
        let payback = page.payback().unwrap();
        assert_eq!(payback.cash_value, None);
        assert_eq!(payback.break_even_days, None);
        assert_eq!(
            format_route(CpRoute {
                batches: 2,
                items: 20,
                exchange_xp: 1_800,
            }),
            (
                "2 whole bundles · 20 items".to_owned(),
                "1,800 exchange EXP".to_owned()
            )
        );
        assert_eq!(
            format_payback(Some(payback)),
            ("Unpriced".to_owned(), "Needs quote + income".to_owned())
        );
        assert_eq!(
            format_payback(None),
            ("—".to_owned(), "Route needed".to_owned())
        );
        assert_eq!(
            format_payback(Some(CpPayback {
                cash_value: Some(123.0),
                break_even_days: Some(4.25),
            })),
            ("123".to_owned(), "4.2 days".to_owned())
        );
        assert_eq!(
            format_payback(Some(CpPayback {
                cash_value: Some(123.0),
                break_even_days: None,
            })),
            ("123".to_owned(), "Needs income plan".to_owned())
        );
        assert_eq!(format_money(Some(8_450_000.0)), "8.45M".to_owned());
        assert_eq!(format_money(Some(1_234_567_890.0)), "1.23B".to_owned());

        let no_curve = CpPage::from_state(&cp_state(), &cp_products());
        assert_eq!(no_curve.route(&no_curve.counts[0]), None);
        assert_eq!(no_curve.payback(), None);
        assert!(
            no_curve
                .route_hint(&no_curve.counts[0], 0)
                .contains("curve")
        );
    }

    fn cp_quotes() -> BTreeMap<String, CpQuote> {
        [
            ("catalyst", 300.0, "Powder of Darkness"),
            ("witch", 100.0, "Beer"),
            ("leaf", 200.0, "Special Pepper Seed"),
        ]
        .into_iter()
        .map(|(key, per_batch, cash_route)| {
            (
                key.to_owned(),
                CpQuote {
                    per_batch,
                    cash_route: cash_route.to_owned(),
                    source: "Central Market (NA)".to_owned(),
                    region: "NA".to_owned(),
                },
            )
        })
        .collect()
    }

    fn priced_state() -> Value {
        json!({
            "schema": 1,
            "imported_at": "2026-12-09T12:00:00Z",
            "accepted": ["vision-cp-plan-v1"],
            "cp_plan": {
                "cp": 490,
                "percent": 19.26,
                "target": 600,
                "counts": {"catalyst": 60, "witch": 30, "leaf": 80}
            }
        })
    }

    #[test]
    fn the_mixed_plan_spends_whole_batches_in_lowest_cash_order() {
        let mut page = CpPage::from_state_with_curve(&priced_state(), &cp_products(), &cp_curve());
        page.apply_quotes(cp_quotes());
        assert_eq!(page.quote_region.as_deref(), Some("NA"));
        assert!(page.quote_error.is_none());
        assert!(page.quote_note().contains("84.5%"));
        assert_eq!(page.counts[0].market_value, Some(1_800.0));
        assert_eq!(page.counts[1].market_value, Some(300.0));
        assert_eq!(page.counts[2].market_value, Some(800.0));

        let plan = page.mixed_plan().unwrap();
        assert_eq!(plan.required_batches, 13);
        assert_eq!(plan.batches, 13);
        assert_eq!(plan.items, 170);
        assert_eq!(plan.exchange_xp, 11_700);
        assert_eq!(plan.short_batches, Some(0));
        assert_eq!(plan.cash_value, Some(2_900.0));
        assert!(plan.economic_order);
        assert!(plan.counts_complete);
        let batches: BTreeMap<&str, i64> = plan
            .rows
            .iter()
            .map(|row| (row.key.as_str(), row.batches))
            .collect();
        assert_eq!(batches["catalyst"], 6);
        assert_eq!(batches["witch"], 3);
        assert_eq!(batches["leaf"], 4);
        assert_eq!(
            format_mixed_plan(Some(&plan)),
            (
                "13 / 13 bundles · 170 items · 2,900".to_owned(),
                "Witch 3 + Leaf 4 + Catalyst 6 · lowest cash".to_owned()
            )
        );
        assert_eq!(
            page.payback(),
            Some(CpPayback {
                cash_value: Some(2_900.0),
                break_even_days: None,
            })
        );
        assert_eq!(
            format_payback(page.payback()),
            ("2,900".to_owned(), "Needs income plan".to_owned())
        );
    }

    #[test]
    fn an_unpriced_batch_withholds_cash_and_the_economic_order_claim() {
        let mut page = CpPage::from_state_with_curve(&priced_state(), &cp_products(), &cp_curve());
        let mut quotes = cp_quotes();
        quotes.remove("leaf");
        page.apply_quotes(quotes);
        let plan = page.mixed_plan().unwrap();
        assert!(!plan.economic_order);
        assert_eq!(plan.cash_value, None);
        assert_eq!(plan.batches, 13);
        assert_eq!(page.counts[2].market_value, None);
        assert_eq!(format_money(page.counts[2].market_value), "Unpriced");
        assert_eq!(
            format_mixed_plan(Some(&plan)).1,
            "Catalyst 6 + Witch 3 + Leaf 4 · catalog order"
        );
        assert_eq!(
            format_payback(page.payback()),
            ("Unpriced".to_owned(), "Needs quote + income".to_owned())
        );
    }

    #[test]
    fn unknown_stock_does_not_become_zero_or_a_false_shortage() {
        let mut state = priced_state();
        state["cp_plan"]["counts"]
            .as_object_mut()
            .unwrap()
            .remove("leaf");
        let mut page = CpPage::from_state_with_curve(&state, &cp_products(), &cp_curve());
        page.apply_quotes(cp_quotes());
        let plan = page.mixed_plan().unwrap();
        assert!(!plan.counts_complete);
        assert!(!plan.economic_order);
        assert_eq!(plan.short_batches, None);
        assert_eq!(plan.cash_value, None);
        assert_eq!(plan.batches, 9);
        assert_eq!(plan.items, 90);
        assert_eq!(
            format_mixed_plan(Some(&plan)),
            (
                "known 9 / 13 bundles · 90 items · Unpriced".to_owned(),
                "Catalyst 6 + Witch 3 · unknown stock".to_owned()
            )
        );
    }

    #[test]
    fn a_reached_target_has_a_known_zero_cost_plan() {
        let mut state = priced_state();
        state["cp_plan"]["target"] = json!(490);
        let mut page = CpPage::from_state_with_curve(&state, &cp_products(), &cp_curve());
        page.apply_quotes(cp_quotes());
        let plan = page.mixed_plan().unwrap();
        assert_eq!(plan.batches, 0);
        assert_eq!(plan.items, 0);
        assert_eq!(plan.cash_value, Some(0.0));
        assert_eq!(
            format_mixed_plan(Some(&plan)),
            (
                "Target reached · 0 bundles".to_owned(),
                "No exchange needed".to_owned()
            )
        );
        assert_eq!(
            page.payback(),
            Some(CpPayback {
                cash_value: Some(0.0),
                break_even_days: Some(0.0),
            })
        );
        assert_eq!(
            format_payback(page.payback()),
            ("0".to_owned(), "0.0 days".to_owned())
        );
    }

    #[test]
    fn a_bad_quote_cache_keeps_the_cp_plan_and_prices_unknown() {
        let mut page = CpPage::from_state_with_curve(&priced_state(), &cp_products(), &cp_curve());
        page.apply_quotes(cp_quotes());
        page.set_quote_error("quote cache: malformed row");
        assert_eq!(page.quote_region, None);
        assert!(page.quote_note().contains("unreadable"));
        assert!(page.counts.iter().all(|row| row.quote.is_none()));
        assert!(page.counts.iter().all(|row| row.market_value.is_none()));
        let plan = page.mixed_plan().unwrap();
        assert_eq!(plan.cash_value, None);
        assert!(!plan.economic_order);
        assert_eq!(
            format_payback(page.payback()),
            ("Unpriced".to_owned(), "Needs quote + income".to_owned())
        );
    }

    #[test]
    fn the_stock_cover_hint_names_the_actual_unknown() {
        let page = CpPage::from_state_with_curve(&cp_state(), &cp_products(), &cp_curve());
        assert!(
            page.stock_cover_hint(&page.counts[2], 2)
                .contains("Enter this count")
        );
        let mut state = cp_state();
        state["cp_plan"]["counts"] = json!({"catalyst": 1, "mystery": 7});
        let page = CpPage::from_state_with_curve(&state, &cp_products(), &cp_curve());
        assert_eq!(page.counts.len(), 4);
        assert!(
            page.stock_cover_hint(&page.counts[3], 3)
                .contains("read-only")
        );
        let page = CpPage::from_state(&cp_state(), &cp_products());
        assert!(page.stock_cover_hint(&page.counts[2], 2).contains("curve"));
        let mut state = cp_state();
        state["cp_plan"].as_object_mut().unwrap().remove("target");
        let page = CpPage::from_state_with_curve(&state, &cp_products(), &cp_curve());
        assert!(page.stock_cover_hint(&page.counts[2], 2).contains("Set CP"));
        let mut products = cp_products();
        products[0].xp = 899;
        let page = CpPage::from_state_with_curve(&cp_state(), &products, &cp_curve());
        assert!(page.stock_cover_hint(&page.counts[0], 0).contains("900-XP"));
    }

    #[test]
    fn target_progress_stays_unknown_without_cp_or_percent() {
        let mut state = cp_state();
        state["cp_plan"].as_object_mut().unwrap().remove("percent");
        let page = CpPage::from_state_with_curve(&state, &cp_products(), &cp_curve());
        assert_eq!(page.target_progress(), None);
        let mut state = cp_state();
        state["cp_plan"].as_object_mut().unwrap().remove("cp");
        let page = CpPage::from_state_with_curve(&state, &cp_products(), &cp_curve());
        assert_eq!(page.target_progress(), None);
        let mut state = cp_state();
        state["cp_plan"].as_object_mut().unwrap().remove("target");
        let page = CpPage::from_state_with_curve(&state, &cp_products(), &cp_curve());
        assert_eq!(page.target_progress(), None);
    }

    #[test]
    fn a_reached_target_has_zero_bundles_and_no_false_shortage() {
        let mut state = cp_state();
        state["cp_plan"]["target"] = json!(490);
        let page = CpPage::from_state_with_curve(&state, &cp_products(), &cp_curve());
        assert_eq!(page.required_batches(), Some(0));
        assert_eq!(page.required_items(&page.counts[1]), Some(0));
        assert_eq!(page.shortage(&page.counts[1]), Some(0));
        assert_eq!(page.leftover(&page.counts[1]), Some(0));
        assert_eq!(page.shortage(&page.counts[2]), None);
        let catalyst = page.stock_cover(&page.counts[0]).unwrap();
        assert_eq!(catalyst.required, 0);
        assert_eq!(catalyst.shortage, 0);
        assert_eq!(catalyst.spare, 750_000);
        assert_eq!(catalyst.percent, 100);
    }

    #[test]
    fn the_diagnostic_summary_reports_cp_values_and_unknown_prices() {
        let page = PlannerPage::Cp(Box::new(CpPage::from_state(&cp_state(), &cp_products())));
        let summary = page.diagnostic_summary();
        assert_eq!(summary["view"], "cp");
        assert_eq!(summary["state"], "ready");
        assert_eq!(summary["cp"], 490);
        assert_eq!(summary["target"], 500);
        assert_eq!(summary["remaining"], 10);
        assert_eq!(summary["required_xp"], Value::Null);
        assert_eq!(summary["required_batches"], Value::Null);
        assert_eq!(summary["plan_supported"], false);
        assert!(summary["target_progress"].is_f64());
        assert_eq!(summary["stock_cover"]["catalyst"], Value::Null);
        assert_eq!(summary["counts"]["catalyst"], 750_000);
        assert_eq!(summary["counts"]["leaf"], Value::Null);
        assert_eq!(summary["values"]["catalyst"], "Unpriced");
        assert_eq!(summary["values"]["leaf"], "Unpriced");
        assert_eq!(summary["unpriced"], 3);
        assert_eq!(summary["example"], false);
        assert_eq!(summary["edited"], false);
        assert_eq!(summary["imported"]["target"], 500);
        assert_eq!(summary["imported"]["counts"]["leaf"], Value::Null);
        let planned = PlannerPage::Cp(Box::new(CpPage::from_state_with_curve(
            &cp_state(),
            &cp_products(),
            &cp_curve(),
        )));
        let summary = planned.diagnostic_summary();
        assert_eq!(summary["routes"]["catalyst"]["batches"], 2);
        assert_eq!(summary["routes"]["catalyst"]["items"], 20);
        assert_eq!(summary["routes"]["catalyst"]["exchange_xp"], 1_800);
        assert_eq!(summary["routes"]["leaf"]["items"], 40);
        assert_eq!(summary["payback"]["catalyst"]["cash_value"], Value::Null);
        assert_eq!(
            summary["payback"]["catalyst"]["break_even_days"],
            Value::Null
        );
        let unavailable = PlannerPage::Cp(Box::new(CpPage::unavailable("no import")));
        assert_eq!(unavailable.diagnostic_summary()["state"], "unavailable");
    }

    #[test]
    fn cp_example_values_keep_their_provenance() {
        let mut state = cp_state();
        state["cp_plan"]["example"] = json!(true);
        let page = CpPage::from_state(&state, &cp_products());
        assert!(page.example);
        assert_eq!(page.cp, Some(490));
        assert!(page.basis.contains("example"));
    }

    #[test]
    fn an_empty_counts_object_is_ready_with_unknown_rows() {
        let mut state = cp_state();
        state["cp_plan"]["counts"] = json!({});
        let page = CpPage::from_state(&state, &cp_products());
        assert!(page.state.is_ready());
        assert_eq!(page.counts.len(), 3);
        assert!(page.counts.iter().all(|row| row.quantity.is_none()));
        assert!(page.counts.iter().all(|row| row.market_value.is_none()));
        assert_eq!(page.target, Some(500));
        assert!(!page.is_edited());
    }

    #[test]
    fn cp_state_keeps_missing_values_unknown() {
        let state = json!({
            "schema": 1,
            "cp_plan": {"counts": {"catalyst": 5}}
        });
        let page = CpPage::from_state(&state, &cp_products());
        assert!(page.state.is_ready());
        assert_eq!(page.cp, None);
        assert_eq!(page.percent, None);
        assert_eq!(page.target, None);
        assert_eq!(page.remaining(), None);
        assert_eq!(page.imported_at, "Not recorded");
        assert_eq!(page.counts[0].quantity, Some(5));
        assert_eq!(page.counts[1].quantity, None);
        assert_eq!(page.counts[2].quantity, None);
    }

    #[test]
    fn cp_state_without_a_usable_plan_is_unavailable() {
        let no_plan = json!({"schema": 1, "accepted": []});
        assert!(matches!(
            CpPage::from_state(&no_plan, &cp_products()).state,
            PageState::Unavailable(_)
        ));
        let no_counts = json!({"schema": 1, "cp_plan": {"target": 500}});
        assert!(matches!(
            CpPage::from_state(&no_counts, &cp_products()).state,
            PageState::Unavailable(_)
        ));
    }

    #[test]
    fn cp_state_keeps_unknown_count_keys_and_drops_bad_numbers() {
        let state = json!({
            "schema": 1,
            "cp_plan": {"target": 600, "counts": {"mystery": 7, "catalyst": "bad"}}
        });
        let page = CpPage::from_state(&state, &cp_products());
        assert_eq!(page.counts.len(), 4);
        assert_eq!(page.counts[0].key, "catalyst");
        assert_eq!(page.counts[0].quantity, None, "a bad number stays unknown");
        assert_eq!(page.counts[3].key, "mystery");
        assert_eq!(page.counts[3].name, "mystery");
        assert_eq!(page.counts[3].quantity, Some(7));
        assert_eq!(page.counts[3].batch, None);
        assert_eq!(page.counts[3].batches, None);
        assert_eq!(page.counts[3].market_value, None);
        assert_eq!(page.input_count, 3, "an unknown key has no input field");
    }

    #[test]
    fn cp_inputs_edit_the_target_and_counts_without_prices() {
        let mut state = cp_state();
        state["cp_plan"]["example"] = json!(true);
        let mut page = CpPage::from_state(&state, &cp_products());
        assert!(page.example);
        assert!(page.begin_edit(CpField::Target));
        assert!(page.type_digit('6'));
        assert!(page.type_digit('0'));
        assert!(page.type_digit('0'));
        assert_eq!(page.edit.as_ref().unwrap().text, "600");
        assert_eq!(page.commit_edit(), Some(true));
        assert_eq!(page.target, Some(600));
        assert_eq!(page.remaining(), Some(110));
        assert!(page.is_edited());
        assert!(
            !page.example,
            "a local edit clears the browser example flag"
        );
        assert_eq!(page.value(CpField::Target), Some(600));

        assert!(page.begin_edit(CpField::Count(2)));
        assert!(page.type_digit('2'));
        assert!(page.type_digit('0'));
        assert_eq!(page.commit_edit(), Some(true));
        assert_eq!(page.counts[2].quantity, Some(20));
        assert_eq!(page.counts[2].batches, Some(1));
        assert_eq!(page.counts[2].leftover, Some(0));
        assert_eq!(page.counts[2].market_value, None);
        assert_eq!(page.counts[2].imported, None);
        assert_eq!(format_money(page.counts[2].market_value), "Unpriced");

        // A fresh draft replaces the prefilled value; Backspace clears it.
        assert!(page.begin_edit(CpField::Count(1)));
        assert!(page.backspace());
        assert_eq!(page.edit.as_ref().unwrap().text, "");
        assert_eq!(page.commit_edit(), Some(true));
        assert_eq!(page.counts[1].quantity, None);
        assert_eq!(page.counts[1].batches, None);
        assert!(page.is_edited());
    }

    #[test]
    fn an_out_of_range_draft_does_not_apply() {
        let mut page = CpPage::from_state(&cp_state(), &cp_products());
        assert!(page.begin_edit(CpField::Target));
        for digit in ['7', '0', '0'] {
            assert!(page.type_digit(digit));
        }
        assert_eq!(page.edit.as_ref().unwrap().text, "700");
        assert!(
            page.edit.as_ref().unwrap().rejected,
            "the draft is visibly out of range"
        );
        assert_eq!(page.commit_edit(), Some(false));
        assert_eq!(
            page.target,
            Some(500),
            "an invalid draft must not replace the target"
        );
        assert!(page.edit.is_none());

        assert!(page.begin_edit(CpField::Count(0)));
        for digit in "9999999999".chars() {
            assert!(page.type_digit(digit));
        }
        assert_eq!(page.commit_edit(), Some(false));
        assert_eq!(page.counts[0].quantity, Some(750_000));
    }

    #[test]
    fn a_cp_preset_sets_the_target_and_ends_the_draft() {
        let mut page = CpPage::from_state(&cp_state(), &cp_products());
        assert!(page.begin_edit(CpField::Target));
        assert!(page.select_target(575));
        assert_eq!(page.target, Some(575));
        assert_eq!(page.commit_edit(), None, "a preset ends the draft");
        assert!(page.is_edited());
        assert_eq!(page.remaining(), Some(85));
    }

    #[test]
    fn the_cp_form_edits_only_its_three_catalog_inputs() {
        let mut products = cp_products();
        products.push(CpProduct {
            key: "fourth".to_owned(),
            name: "Fourth byproduct".to_owned(),
            batch: Some(10),
            xp: 900,
        });
        let state = json!({
            "schema": 1,
            "cp_plan": {"target": 500, "counts": {"catalyst": 1, "fourth": 2}}
        });
        let page = CpPage::from_state(&state, &products);
        assert_eq!(page.counts.len(), 4);
        assert_eq!(page.input_count, CP_COUNT_INPUTS);
        assert!(page.accepts(CpField::Count(CP_COUNT_INPUTS - 1)));
        assert!(!page.accepts(CpField::Count(CP_COUNT_INPUTS)));
    }

    #[test]
    fn a_cp_preset_focuses_the_target_input() {
        let mut model = PlannerModel::default();
        model.select_section(PlannerSection::Cp);
        model.apply(
            PlannerSection::Cp,
            Ok(PlannerPage::Cp(Box::new(CpPage::from_state(
                &cp_state(),
                &cp_products(),
            )))),
        );
        assert!(model.select_cp_target(CP_PRESETS[1]));
        assert_eq!(model.focus, FocusArea::CpInput(CpField::Target));
        let page = model.cp().unwrap();
        assert_eq!(page.target, Some(CP_PRESETS[1]));
        assert!(page.edit.is_some());
    }

    #[test]
    fn cp_caret_editing_stays_bounded() {
        let mut page = CpPage::from_state(&cp_state(), &cp_products());
        assert!(page.begin_edit(CpField::Count(0)));
        assert!(page.caret_home());
        assert!(page.type_digit('1'));
        assert_eq!(page.edit.as_ref().unwrap().text, "1750000");
        assert!(page.move_caret(2));
        assert!(page.delete());
        assert_eq!(page.edit.as_ref().unwrap().text, "175000");
        assert!(page.caret_end());
        assert!(page.type_digit('0'));
        assert_eq!(page.edit.as_ref().unwrap().text, "1750000");
    }

    #[test]
    fn tab_reaches_each_cp_input_and_starts_a_draft() {
        let mut model = PlannerModel::default();
        model.select_section(PlannerSection::Cp);
        model.apply(
            PlannerSection::Cp,
            Ok(PlannerPage::Cp(Box::new(CpPage::from_state(
                &cp_state(),
                &cp_products(),
            )))),
        );
        assert_eq!(model.focus, FocusArea::Rows);
        model.focus_next();
        assert_eq!(model.focus, FocusArea::Navigation);
        model.focus_next();
        assert_eq!(model.focus, FocusArea::CpInput(CpField::Target));
        assert!(model.cp().unwrap().edit.is_some());
        model.focus_next();
        assert_eq!(model.focus, FocusArea::CpInput(CpField::Count(0)));
        model.focus_next();
        assert_eq!(model.focus, FocusArea::CpInput(CpField::Count(1)));
        model.focus_next();
        assert_eq!(model.focus, FocusArea::CpInput(CpField::Count(2)));
        model.focus_next();
        assert_eq!(model.focus, FocusArea::Rows);
        model.focus_next();
        assert_eq!(model.focus, FocusArea::Navigation);
    }

    #[test]
    fn selection_and_scrolling_stay_bounded() {
        let mut model = PlannerModel::default();
        model.select_section(PlannerSection::BigDrops);
        model.apply(
            PlannerSection::BigDrops,
            Ok(PlannerPage::BigDrops(Box::new(
                BigDropsPage::from_journal(&journal()).unwrap(),
            ))),
        );
        assert_eq!(model.selected, Some(0));
        model.move_selection(1);
        assert_eq!(model.selected, Some(1));
        model.move_selection(1);
        assert_eq!(
            model.selected,
            Some(1),
            "selection must not pass the last row"
        );
        model.select_last();
        model.ensure_visible(1);
        assert_eq!(model.offset, 1);
        model.scroll_by(10, 1);
        assert_eq!(model.offset, 1);
        model.scroll_by(-10, 1);
        assert_eq!(model.offset, 0);
        model.focus_next();
        assert_eq!(model.focus, FocusArea::Navigation);
        model.apply(PlannerSection::BigDrops, Err("offline".to_owned()));
        assert_eq!(model.selected, None);
        assert_eq!(model.offset, 0);
        assert!(matches!(model.page().state(), PageState::Unavailable(_)));
    }

    #[test]
    fn a_section_switch_uses_the_new_page_row_count() {
        let mut model = PlannerModel::default();
        model.select_section(PlannerSection::Cp);
        model.apply(
            PlannerSection::Cp,
            Ok(PlannerPage::Cp(Box::new(CpPage::from_state(
                &cp_state(),
                &cp_products(),
            )))),
        );
        assert_eq!(model.selected, Some(0));
        assert_eq!(model.row_count(), 3);
        model.move_selection(1);
        assert_eq!(model.selected, Some(1));
        model.move_selection(1);
        assert_eq!(model.selected, Some(2));
        model.move_selection(1);
        assert_eq!(model.selected, Some(2));
        model.select_section(PlannerSection::BigDrops);
        assert_eq!(model.selected, None);
        assert_eq!(model.row_count(), 0);
    }

    #[test]
    fn layout_keeps_the_nav_table_and_detail_separate() {
        let layout = PlannerLayout::for_size(1120.0, 720.0, 1.0);
        assert_eq!(layout.nav.width, 232.0);
        assert!(layout.nav_item(PlannerSection::Home).contains(40.0, 140.0));
        assert!(
            layout
                .nav_item(PlannerSection::BigDrops)
                .contains(40.0, 180.0)
        );
        assert!(layout.nav_item(PlannerSection::Cp).contains(40.0, 230.0));
        assert!(layout.table.right() < layout.detail.x);
        assert_eq!(layout.visible_rows(), 11);
        assert_eq!(
            layout.row_at(300.0, layout.table_rows.y + 4.0, 0, 5),
            Some(0)
        );
        assert_eq!(
            layout.row_at(300.0, layout.table_rows.y + layout.row_height + 4.0, 0, 5),
            Some(1)
        );
        assert_eq!(
            layout.row_at(300.0, layout.table_rows.y + 4.0, 3, 4),
            Some(3)
        );
        assert_eq!(layout.row_at(300.0, layout.table_rows.y + 4.0, 3, 3), None);
        assert_eq!(layout.row_at(10.0, 10.0, 0, 5), None);
    }

    #[test]
    fn layout_reserves_the_cp_inputs_above_the_table() {
        let layout = PlannerLayout::for_page(1120.0, 720.0, 1.0, true);
        let form = layout.cp_form.as_ref().unwrap();
        assert!(form.area.bottom() <= layout.table.y);
        assert!(form.target_field.right() < form.presets[0].x);
        assert_eq!(form.presets.len(), CP_PRESETS.len());
        assert_eq!(
            form.field_at(form.target_field.x + 1.0, form.target_field.y + 1.0),
            Some(CpField::Target)
        );
        assert_eq!(
            form.field_at(form.count_fields[1].x + 1.0, form.count_fields[1].y + 1.0),
            Some(CpField::Count(1))
        );
        assert_eq!(
            form.preset_at(form.presets[3].x + 1.0, form.presets[3].y + 1.0),
            Some(CP_PRESETS[3])
        );
        assert!(form.count_fields[0].bottom() < form.progress_text.y);
        assert!(form.progress_text.bottom() <= form.progress.y);
        assert!(form.progress.bottom() <= form.area.bottom());
        assert_eq!(layout.visible_rows(), 7);
    }

    #[test]
    fn cp_detail_panels_fit_at_the_minimum_window() {
        for (width, height) in [(1024.0, 700.0), (1120.0, 720.0), (1920.0, 1080.0)] {
            let layout = PlannerLayout::for_page(width, height, 1.0, true);
            let detail = CpDetailLayout::for_rect(layout.detail, 1.0);
            assert!(detail.name.bottom() <= detail.meta.y);
            assert!(detail.meta.bottom() < detail.route.y);
            assert!(detail.route.bottom() < detail.stock.y);
            assert!(detail.stock.bottom() < detail.payback.y);
            assert!(detail.payback.bottom() < detail.plan.y);
            assert!(detail.pie.right() <= detail.stock.right());
            assert!(detail.pie.bottom() <= detail.stock.bottom());
            assert!(detail.legend.right() <= layout.detail.right());
            assert!(detail.legend.bottom() <= detail.stock.bottom());
            assert!(detail.plan.bottom() <= layout.detail.bottom());
        }
        assert!(
            PlannerLayout::for_page(1120.0, 720.0, 1.0, false)
                .cp_form
                .is_none()
        );
    }

    #[test]
    fn layout_is_stable_at_scaled_and_small_sizes() {
        let layout = PlannerLayout::for_size(960.0, 640.0, 1.5);
        assert!(layout.table.width > 0.0);
        assert!(layout.detail.width > 0.0);
        assert!(layout.summary[0].width > 0.0);
        assert!(layout.footer.height > 0.0);
        assert!(layout.visible_rows() > 0);
        let tiny = PlannerLayout::for_size(1.0, 1.0, 1.0);
        assert_eq!(tiny.visible_rows(), 0);
        assert!(tiny.table.width >= 0.0);
    }

    #[test]
    fn imperial_controls_fit_beside_the_header() {
        for width in [1024.0, 1120.0, 1920.0] {
            let layout = PlannerLayout::for_size(width, 720.0, 1.0);
            let controls = layout.imperial_controls;
            assert!(controls.cooking.x >= layout.header.x);
            assert!(controls.mastery.right() <= layout.header.right());
            assert!(controls.cooking.bottom() <= layout.header.bottom());
            assert!(layout.nav_item(PlannerSection::Imperial).width > 0.0);
        }
    }

    #[test]
    fn market_page_keeps_region_and_unknown_prices_separate() {
        let rows = json!([
            {"id": 2, "name": "Zinc", "category": 1, "price": null, "stock": null, "daily_volume": null, "updated_at": null, "source": "No cached quote", "basis": "unpriced"},
            {"id": 1, "name": "Ash Timber", "category": 2, "price": 1250, "stock": 9, "daily_volume": 3.5, "updated_at": "2026-12-10T10:00:00+00:00", "source": "Central Market (NA)", "basis": "market"}
        ]);
        let page = MarketPage::from_rows(Some("NA".to_owned()), "NA".to_owned(), &rows).unwrap();
        assert!(page.state.is_ready());
        assert_eq!(page.region.as_deref(), Some("NA"));
        assert_eq!(page.saved_region.as_deref(), Some("NA"));
        assert_eq!(page.rows[0].name, "Ash Timber");
        assert_eq!(page.rows[0].price, Some(1250));
        assert_eq!(page.rows[0].stock, Some(9));
        assert_eq!(page.rows[0].daily_volume, Some(3.5));
        assert_eq!(page.priced_count(), 1);
        assert_eq!(page.unknown_count(), 1);
        assert_eq!(page.rows[1].name, "Zinc");
        assert_eq!(page.rows[1].price, None);
        assert_eq!(page.rows[1].stock, None);
        assert_eq!(page.rows[1].basis, "unpriced");
        assert_eq!(format_silver(page.rows[1].price), "Unpriced");
        let eu = MarketPage::from_rows(Some("NA".to_owned()), "EU".to_owned(), &json!([])).unwrap();
        assert!(eu.state.is_ready());
        assert!(eu.rows.is_empty());
        assert!(eu.quote_note().contains("saved region is NA"));
        assert_eq!(eu.header_badge(), "EU · SAVED NA");
        assert_eq!(page.header_badge(), "NA CACHE");
        assert!(MarketPage::from_rows(None, "NA".to_owned(), &rows).is_ok());
        assert!(MarketPage::from_rows(None, "AP".to_owned(), &rows).is_err());
    }

    #[test]
    fn a_live_note_keeps_the_cached_rows_and_clears_on_the_next_read() {
        let rows = json!([
            {"id": 1, "name": "Ash Timber", "price": 1250},
            {"id": 2, "name": "Unknown", "price": null}
        ]);
        let page = MarketPage::from_rows(Some("NA".to_owned()), "NA".to_owned(), &rows).unwrap();
        let mut model = PlannerModel::default();
        model.select_section(PlannerSection::Market);
        model.apply(
            PlannerSection::Market,
            Ok(PlannerPage::Market(Box::new(page))),
        );
        model.set_market_live_note("Live Arsha refresh updated 1 quote.");
        let page = model.market().unwrap();
        assert_eq!(page.rows.len(), 2);
        assert_eq!(page.rows[0].price, Some(1250));
        assert_eq!(page.rows[1].price, None);
        assert_eq!(
            page.live_note.as_deref(),
            Some("Live Arsha refresh updated 1 quote.")
        );
        model.apply(
            PlannerSection::Market,
            Ok(PlannerPage::Market(Box::new(
                MarketPage::from_rows(Some("NA".to_owned()), "NA".to_owned(), &rows).unwrap(),
            ))),
        );
        assert!(model.market().unwrap().live_note.is_none());
    }

    #[test]
    fn market_region_is_pinned_without_writing_the_saved_region() {
        let mut model = PlannerModel::default();
        model.select_section(PlannerSection::Market);
        model.apply(
            PlannerSection::Market,
            Ok(PlannerPage::Market(Box::new(
                MarketPage::from_rows(
                    Some("EU".to_owned()),
                    "EU".to_owned(),
                    &json!([{"id": 1, "name": "Item", "price": 5}]),
                )
                .unwrap(),
            ))),
        );
        assert_eq!(model.market_region.as_deref(), Some("EU"));
        assert!(model.select_market_region("NA"));
        assert_eq!(model.market_region.as_deref(), Some("NA"));
        assert!(!model.select_market_region("NA"));
        assert!(!model.select_market_region("AP"));
        let summary = model.page().diagnostic_summary();
        assert_eq!(summary["view"], "market");
        assert_eq!(summary["rows"], 1);
        assert_eq!(summary["priced"], 1);
        assert_eq!(summary["unknown"], 0);
    }

    #[test]
    fn market_controls_fit_beside_the_header() {
        for width in [1024.0, 1120.0, 1920.0] {
            let layout = PlannerLayout::for_size(width, 720.0, 1.0);
            let controls = layout.market_controls;
            assert!(controls.na.x >= layout.header.x);
            assert!(controls.eu.x > controls.na.x);
            assert!(controls.reload.x > controls.eu.x);
            assert!(controls.live.x > controls.reload.x);
            assert!(controls.live.right() <= layout.header.right());
            assert!(controls.live.bottom() <= layout.header.bottom());
            assert!(layout.nav_item(PlannerSection::Market).width > 0.0);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn imperial_row(
        box_id: i64,
        recipe: &str,
        name: &str,
        box_name: &str,
        cost: Value,
        profit: Value,
        stock: Value,
        in_stock: bool,
        craft: bool,
    ) -> Value {
        let mut row = json!({
            "boxId": box_id,
            "boxRecipeId": recipe,
            "boxName": box_name,
            "itemId": 1000 + box_id,
            "name": name,
            "quantity": 6,
            "boxes": 3,
            "payout": 600.0,
            "cost": cost,
            "perBox": 100.0,
            "profit": profit,
            "stock": stock,
            "inStock": in_stock
        });
        if craft {
            row["recipeId"] = json!(format!("{recipe}:meal"));
            row["runs"] = json!(3);
            row["expectedOutput"] = json!(6.5);
            row["surplus"] = json!(0.5);
            row["ingredients"] = json!([{
                "itemId": 2000,
                "name": "Grain",
                "quantity": 12,
                "unit": 15.0,
                "basis": "Central Market",
                "stock": 100.0
            }]);
        }
        row
    }

    fn imperial_reports() -> (Value, Value) {
        let guru_buy = imperial_row(
            9856,
            "box:guru",
            "Guru Meal",
            "Guru Box",
            json!(300.0),
            json!(300.0),
            json!(10.0),
            true,
            false,
        );
        let regular_buy = imperial_row(
            9852,
            "box:regular",
            "Regular Meal",
            "Regular Box",
            Value::Null,
            Value::Null,
            Value::Null,
            false,
            false,
        );
        let guru_craft = imperial_row(
            9856,
            "box:guru",
            "Guru Meal",
            "Guru Box",
            json!(180.0),
            json!(420.0),
            json!(10.0),
            true,
            true,
        );
        let regular_craft = imperial_row(
            9852,
            "box:regular",
            "Regular Meal",
            "Regular Box",
            Value::Null,
            Value::Null,
            Value::Null,
            false,
            true,
        );
        let cooking = json!({"cooking": {
            "buy": [guru_buy, regular_buy],
            "craft": [guru_craft, regular_craft],
            "craftInStock": [guru_craft]
        }});
        let alchemy = json!({"alchemy": {
            "buy": [],
            "craft": [],
            "craftInStock": []
        }});
        (cooking, alchemy)
    }

    #[test]
    fn imperial_filters_rankings_and_keeps_unknowns_visible() {
        let (cooking, alchemy) = imperial_reports();
        let mut page = ImperialPage::from_ranks(
            &cooking,
            &alchemy,
            0,
            Some(6),
            Some("NA".to_owned()),
            2,
            None,
        )
        .unwrap();
        assert!(page.state.is_ready());
        assert_eq!(page.quote_badge(), "CACHED · NA");
        assert!(page.basis.contains("2 cached NA exact item quotes"));
        assert_eq!(page.daily_boxes, Some(3));
        assert_eq!(page.rank_boxes, 3);
        assert_eq!(page.rows.len(), 2);
        assert_eq!(page.rows[0].name(), "Guru Meal");
        let best = page.best_buy().unwrap();
        assert_eq!(best.name, "Guru Meal");
        assert_eq!(best.profit_per_box(), Some(100.0));
        assert_eq!(page.potential_total(best), Some(300.0));
        assert_eq!(page.actual_delivery_note(), "Not recorded");
        assert_eq!(format_profit(Some(-12_500.0)), "-12,500");
        assert_eq!(format_profit(Some(-1_250_000.0)), "-1.25M");
        assert_eq!(format_profit(None), "Unpriced");

        assert!(page.toggle_guru());
        assert_eq!(page.rows.len(), 1);
        assert_eq!(page.best_buy().unwrap().box_id, 9856);
        assert_eq!(page.best_buy_in_stock().unwrap().box_id, 9856);
        assert!(page.toggle_guru());

        assert!(page.toggle_sort());
        assert_eq!(page.sort, ImperialSort::Craft);
        assert_eq!(page.rows[0].profit(ImperialSort::Craft), Some(420.0));
        assert_eq!(page.best_craft().unwrap().profit, Some(420.0));
        assert_eq!(page.best_craft_in_stock().unwrap().box_id, 9856);

        let unpriced = page
            .rows
            .iter()
            .find(|row| row.name() == "Regular Meal")
            .unwrap();
        assert_eq!(unpriced.buy.as_ref().unwrap().cost, None);
        assert_eq!(unpriced.buy.as_ref().unwrap().profit, None);
        assert_eq!(unpriced.buy.as_ref().unwrap().stock, None);
        assert_eq!(
            unpriced.craft.as_ref().unwrap().ingredients.len(),
            1,
            "an unpriced craft route still shows its known ingredients"
        );
    }

    #[test]
    fn imperial_missing_cp_keeps_daily_totals_unknown_and_edits_mastery() {
        let (cooking, alchemy) = imperial_reports();
        let mut page =
            ImperialPage::from_ranks(&cooking, &alchemy, 0, None, None, 0, None).unwrap();
        assert_eq!(page.quote_badge(), "NO QUOTES");
        page.quote_error = Some("quote cache unreadable".to_owned());
        assert_eq!(page.quote_badge(), "CACHE ERROR");
        page.quote_error = None;
        assert_eq!(page.daily_boxes, None);
        assert_eq!(page.potential_total(page.best_buy().unwrap()), None);
        assert!(page.basis.contains("not actual deliveries"));
        assert!(page.begin_edit());
        for digit in ["1", "5", "0", "0"] {
            assert!(page.type_digit(digit.chars().next().unwrap()));
        }
        assert_eq!(page.commit_edit(), Some(true));
        assert_eq!(page.mastery, 1500);
    }

    #[test]
    fn fairy_page_parses_the_catalog_and_keeps_observations_separate() {
        let catalog = json!([
            {
                "id": "telescope",
                "name": "Upgraded Telescope",
                "rarity": "Mythic",
                "tag": "Ulukita",
                "benefit": "Teleport to a party member",
                "desc": "Three unique parts.",
                "parts": [
                    ["tp1", "Telescope Part I", "Tungrad Ruins", "rare", "drop"],
                    ["bad"],
                    {"name": "Star Diamond", "source": "Processing", "rarity": "material"}
                ]
            },
            {
                "id": "ring",
                "name": "Rich Merchant’s Ring",
                "parts": []
            }
        ]);
        let page = FairyPage::from_catalog(
            &catalog,
            vec![
                FairyFind {
                    item: "Archaeologist’s Map Piece".to_owned(),
                    quantity: 3,
                },
                FairyFind {
                    item: "Ignored".to_owned(),
                    quantity: 0,
                },
            ],
            None,
        )
        .unwrap();
        assert!(page.state.is_ready());
        assert_eq!(page.treasures.len(), 2);
        assert_eq!(page.treasures[0].parts.len(), 2);
        assert_eq!(page.treasures[0].parts[0].place, "Tungrad Ruins");
        assert_eq!(page.treasures[0].parts[1].place, "Processing");
        assert_eq!(page.parts_count(), 2);
        assert_eq!(page.recorded.len(), 1);
        assert_eq!(page.recorded_units(), 3);
        assert!(page.basis.contains("2 bundled treasures"));

        assert!(FairyPage::from_catalog(&json!([]), Vec::new(), None).is_err());
        assert!(FairyPage::from_catalog(&json!([{"id": "x"}]), Vec::new(), None).is_err());
    }

    #[test]
    fn gear_follows_fairy_and_keeps_its_own_selection() {
        assert_eq!(PlannerSection::ALL.len(), 8);
        assert_eq!(PlannerSection::Home.next(1), PlannerSection::BigDrops);
        assert_eq!(PlannerSection::BigDrops.next(-1), PlannerSection::Home);
        assert_eq!(PlannerSection::Fairy.next(1), PlannerSection::Gear);
        assert_eq!(PlannerSection::Gear.next(1), PlannerSection::Workerman);
        assert_eq!(PlannerSection::Gear.next(-1), PlannerSection::Fairy);
        let mut model = PlannerModel::default();
        model.select_section(PlannerSection::Fairy);
        let page = FairyPage::from_catalog(
            &json!([
                {"id": "a", "name": "A", "parts": []},
                {"id": "b", "name": "B", "parts": []}
            ]),
            Vec::new(),
            Some("No profile ledger yet; recorded finds are empty.".to_owned()),
        )
        .unwrap();
        model.apply(
            PlannerSection::Fairy,
            Ok(PlannerPage::Fairy(Box::new(page))),
        );
        assert_eq!(model.row_count(), 2);
        assert_eq!(model.selected, Some(0));
        model.select_last();
        assert_eq!(model.selected, Some(1));
        assert!(model.fairy().is_some());
        assert!(model.big_drops().is_none());

        let gear = GearPage::from_gear(&json!({
            "builds": [{
                "id": "b1", "name": "Main", "current": {}, "target": {},
                "sheet": {}, "budget": 0
            }]
        }));
        model.select_section(PlannerSection::Gear);
        model.apply(PlannerSection::Gear, Ok(PlannerPage::Gear(Box::new(gear))));
        assert_eq!(model.row_count(), 1);
        assert_eq!(model.selected, Some(0));
        assert!(model.gear().is_some());
        assert!(model.fairy().is_none());
    }

    #[test]
    fn workerman_is_the_last_section_and_fairy_keeps_its_own_selection() {
        assert_eq!(PlannerSection::ALL.len(), 8);
        assert_eq!(PlannerSection::Market.next(1), PlannerSection::Fairy);
        assert_eq!(PlannerSection::Fairy.next(1), PlannerSection::Gear);
        assert_eq!(PlannerSection::Gear.next(1), PlannerSection::Workerman);
        assert_eq!(PlannerSection::Workerman.next(1), PlannerSection::Workerman);
        assert_eq!(PlannerSection::Workerman.next(-1), PlannerSection::Gear);
        let mut model = PlannerModel::default();
        model.select_section(PlannerSection::Workerman);
        assert!(model.workerman().is_some());
        assert!(model.gear().is_none());
    }

    #[test]
    fn home_is_the_default_view_and_reports_its_snapshot_diagnostics() {
        let mut model = PlannerModel::default();
        assert_eq!(model.section, PlannerSection::Home);
        assert_eq!(model.row_count(), 0);
        assert!(matches!(model.page().state(), PageState::Loading));
        let snapshot = json!({
            "schema": 1,
            "today": "2026-11-01",
            "ledger_state": "ready",
            "ledger_note": null,
            "settings_state": "saved",
            "settings_note": null,
            "totals": {
                "lifetime_units": 107,
                "today_units": 7,
                "crafted": 7,
                "rare": 1,
                "events": 3
            },
            "daily_goal": 500,
            "daily_goal_source": "saved",
            "milestones": [
                {"units": 100, "unlocked": true},
                {"units": 1000, "unlocked": false},
                {"units": 10000, "unlocked": false},
                {"units": 100000, "unlocked": false},
                {"units": 1000000, "unlocked": false}
            ],
            "sessions": [{
                "id": "done",
                "spot": "Crypt",
                "observed_seconds": 30.0,
                "units": 101
            }],
            "sessions_note": null,
            "latest_recorded_at": "2026-11-01T11:00:00+00:00",
            "uncertain_observations": 2,
            "capture_clock": {"observed_seconds": 3600.0, "paused_seconds": 120.0},
            "reader": {
                "loot_enabled": true,
                "loot_feed": "Text feed",
                "record_loot": true,
                "share_crafting_loot": false,
                "craft_tracking": true,
                "track_rare": false,
                "lite_use": false,
                "detailed_craft_tracking": false,
                "loot_auto_align": false,
                "loot_interval": 2.5
            },
            "basis": "Read-only snapshot"
        });
        let page = HomePage::from_snapshot(&snapshot).unwrap();
        model.apply(PlannerSection::Home, Ok(PlannerPage::Home(Box::new(page))));
        assert_eq!(model.row_count(), 1);
        assert_eq!(model.selected, Some(0));
        assert!(model.home().is_some());
        assert!(model.big_drops().is_none());
        let summary = model.page().diagnostic_summary();
        assert_eq!(summary["view"], "home");
        assert_eq!(summary["state"], "ready");
        assert_eq!(summary["ledger"], "ready");
        assert_eq!(summary["settings"], "saved");
        assert_eq!(summary["totals"]["lifetime_units"], 107);
        assert_eq!(summary["totals"]["today_units"], 7);
        assert_eq!(summary["daily_goal"], 500);
        assert_eq!(summary["goal_source"], "saved");
        assert_eq!(summary["milestones"], 1);
        assert_eq!(summary["sessions"], 1);
        assert_eq!(summary["first"]["id"], "done");
        assert_eq!(summary["first"]["spot"], "Crypt");
        assert_eq!(summary["first"]["observed_seconds"], 30.0);
        assert_eq!(summary["first"]["units"], 101);
        assert_eq!(summary["reader"], true);
        assert_eq!(summary["latest_recorded_at"], "2026-11-01T11:00:00+00:00");
        assert_eq!(summary["uncertain_observations"], 2);
        assert_eq!(summary["capture_clock"]["observed_seconds"], 3600.0);
        assert_eq!(summary["capture_clock"]["paused_seconds"], 120.0);

        let mut missing = snapshot.clone();
        missing["totals"] = Value::Null;
        missing["milestones"] = Value::Null;
        missing["sessions"] = Value::Null;
        missing["sessions_note"] = json!("No profile ledger yet.");
        missing["reader"] = Value::Null;
        let page = HomePage::from_snapshot(&missing).unwrap();
        model.apply(PlannerSection::Home, Ok(PlannerPage::Home(Box::new(page))));
        assert_eq!(model.row_count(), 0);
        assert_eq!(model.selected, None);
        let summary = model.page().diagnostic_summary();
        assert_eq!(summary["totals"], Value::Null);
        assert_eq!(summary["sessions"], Value::Null);
        assert_eq!(summary["first"], Value::Null);
        assert_eq!(summary["reader"], false);
    }
}
