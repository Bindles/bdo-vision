//! The local market quote cache from `desktop/price_book.py`.
//!
//! Reads are exactly the shipped SQLite joins: region quotes, the market
//! catalog, NPC vendor values and cached quote details, plus optional loot-name
//! matching. Writes validate every quote before a transaction starts. Network
//! refreshes are not performed here: a lookup that needs fresh provider data
//! returns [`Error::Unavailable`] with the existing cache untouched.

use crate::Error;
use crate::Result;
use crate::loot::Quotes;
use crate::market::{Catalog, Item, canonical_item, market_name_key};
use chrono::{Local, SecondsFormat};
use rusqlite::types::Value as SqlValue;
use rusqlite::{Connection, params};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::Path;

pub struct PriceBook {
    path: std::path::PathBuf,
    readonly: bool,
}

/// A cached recipe-market result. `missing` makes a partial cache explicit
/// instead of presenting a subset as the whole market.
#[derive(Debug, Clone)]
pub struct RecipeSnapshot {
    pub items: Vec<Value>,
    pub missing: Vec<i64>,
}

impl PriceBook {
    /// Open (and, like the shipped constructor, create) the quote schema.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let book = Self {
            path: path.as_ref().to_path_buf(),
            readonly: false,
        };
        let db = book.connect()?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS market_quotes (region TEXT NOT NULL, item TEXT NOT NULL, unit_price INTEGER NOT NULL, updated_at TEXT NOT NULL, PRIMARY KEY(region,item));
             CREATE TABLE IF NOT EXISTS market_context (id INTEGER PRIMARY KEY CHECK(id=1), region TEXT NOT NULL);
             INSERT OR IGNORE INTO market_context VALUES (1,'NA');
             CREATE TABLE IF NOT EXISTS market_items (region TEXT NOT NULL, id INTEGER NOT NULL, name TEXT NOT NULL, category INTEGER, PRIMARY KEY(region,id));
             CREATE TABLE IF NOT EXISTS market_quote_details (region TEXT NOT NULL, id INTEGER NOT NULL, payload TEXT NOT NULL, PRIMARY KEY(region,id));
             CREATE TABLE IF NOT EXISTS vendor_quotes (id INTEGER PRIMARY KEY,name TEXT NOT NULL,unit_price INTEGER NOT NULL,updated_at TEXT NOT NULL,source_url TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS vendor_checks (id INTEGER PRIMARY KEY,checked_at REAL NOT NULL);",
        )?;
        Ok(book)
    }

    fn connect(&self) -> Result<Connection> {
        let db = if self.readonly {
            Connection::open_with_flags(&self.path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?
        } else {
            Connection::open(&self.path)?
        };
        db.busy_timeout(std::time::Duration::from_secs(5))?;
        Ok(db)
    }

    /// Read-only construction for GET routes. Unlike [`Self::open`], this never
    /// creates tables or a missing database; a missing cache table is empty.
    pub fn open_readonly(path: impl AsRef<Path>) -> Result<Self> {
        Ok(Self {
            path: path.as_ref().to_path_buf(),
            readonly: true,
        })
    }

    fn table_exists(db: &Connection, name: &str) -> bool {
        db.query_row(
            "SELECT 1 FROM sqlite_master WHERE type='table' AND name=?",
            [name],
            |_| Ok(()),
        )
        .is_ok()
    }

    /// `PriceBook.all(region)`: the exact local snapshot, independent of network
    /// state. A missing context row is treated as unavailable rather than
    /// silently selecting an invented region.
    pub fn all(&self, region: Option<&str>) -> Result<Quotes> {
        let db = self.connect()?;
        if !Self::table_exists(&db, "market_quotes") {
            return Ok(BTreeMap::new());
        }
        let region = match region.filter(|region| !region.is_empty()) {
            Some(region) => region.to_uppercase(),
            None => db
                .query_row("SELECT region FROM market_context WHERE id=1", [], |row| {
                    row.get::<_, String>(0)
                })
                .map_err(|_| Error::unavailable("market region is not initialized"))?,
        };
        let mut quotes: BTreeMap<String, Value> = BTreeMap::new();
        {
            let mut statement = db.prepare(
                "SELECT item,unit_price,updated_at FROM market_quotes WHERE region=? ORDER BY item",
            )?;
            let rows = statement.query_map([&region], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })?;
            for row in rows {
                let (name, price, stamp) = row?;
                quotes.insert(
                    name.clone(),
                    json!({
                        "unit_price": price,
                        "source": format!("Central Market ({region})"),
                        "updated_at": stamp,
                        "market_name": name,
                        "region": region,
                    }),
                );
            }
        }
        let mut catalog = Vec::new();
        {
            let mut statement = db.prepare("SELECT id,name FROM market_items WHERE region=?")?;
            let rows = statement.query_map([&region], |row| {
                Ok(Item {
                    id: row.get(0)?,
                    name: row.get(1)?,
                })
            })?;
            for row in rows {
                catalog.push(row?);
            }
        }
        {
            let mut statement =
                db.prepare("SELECT id,name,unit_price,updated_at,source_url FROM vendor_quotes")?;
            let rows = statement.query_map([], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                ))
            })?;
            for row in rows {
                let (id, name, price, stamp, url) = row?;
                if !quotes.contains_key(&name) {
                    quotes.insert(
                        name.clone(),
                        json!({
                            "unit_price": price,
                            "source": "NPC vendor (BDO Codex)",
                            "updated_at": stamp,
                            "market_name": name,
                            "region": region,
                            "item_id": id,
                            "price_basis": "npc_vendor",
                            "source_url": url,
                        }),
                    );
                    if !catalog.iter().any(|item| item.id == id) {
                        catalog.push(Item { id, name });
                    }
                }
            }
        }
        for item in &catalog {
            if let Some(quote) = quotes.get_mut(&item.name) {
                quote["item_id"] = json!(item.id);
            }
        }
        {
            let mut statement =
                db.prepare("SELECT id,payload FROM market_quote_details WHERE region=?")?;
            let rows = statement.query_map([&region], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (id, payload) = row?;
                // The shipped route fails on an unreadable cached detail rather
                // than silently serving an incomplete quote list.
                let detail: Value = serde_json::from_str(&payload)?;
                let Some(name) = detail.get("name").and_then(Value::as_str) else {
                    continue;
                };
                let Some(quote) = quotes.get_mut(name) else {
                    continue;
                };
                if quote.get("item_id").and_then(Value::as_i64) != Some(id) {
                    continue;
                }
                for key in [
                    "stock",
                    "last_sold_price",
                    "last_sold_at",
                    "price_basis",
                    "source",
                    "source_updated_at",
                    "fourteen_day_volume",
                    "daily_volume",
                ] {
                    if let Some(value) = detail.get(key) {
                        quote[key] = value.clone();
                    }
                }
            }
        }
        if db
            .query_row("SELECT 1 FROM sqlite_master WHERE name='loot'", [], |_| {
                Ok(())
            })
            .is_ok()
        {
            let catalog = Catalog::new(catalog);
            let mut statement = db.prepare("SELECT DISTINCT item FROM loot")?;
            let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
            for row in rows {
                let raw = row?;
                let name = canonical_item(&raw);
                if quotes.contains_key(&name) {
                    continue;
                }
                let Some(matched) = catalog.match_name(&name) else {
                    continue;
                };
                if let Some(quote) = quotes.get(&matched.name).cloned() {
                    quotes.insert(name, quote);
                }
            }
        }
        Ok(quotes)
    }

    /// `PriceBook.update_market`. Returns the number of positive quotes stored.
    /// Identities are stored even when the price is zero, as in Python.
    pub fn update_market(&self, items: &Value, region: &str, activate: bool) -> Result<usize> {
        self.write_market(items, region, activate, false)
    }

    /// Write live base quotes and their provider details in one transaction.
    /// The detail payload keeps an older daily volume when the provider does not
    /// supply one, and a quote without stock leaves stock absent, never zero.
    pub fn update_market_snapshot(
        &self,
        items: &Value,
        region: &str,
        activate: bool,
    ) -> Result<usize> {
        self.write_market(items, region, activate, true)
    }

    fn write_market(
        &self,
        items: &Value,
        region: &str,
        activate: bool,
        write_details: bool,
    ) -> Result<usize> {
        let region = region.to_uppercase();
        if region != "NA" && region != "EU" {
            return Err(Error::invalid("Unknown market region"));
        }
        let Some(items) = items.as_array() else {
            return Err(Error::invalid("Invalid market quote list"));
        };
        if items.len() > 2000 {
            return Err(Error::invalid("Invalid market quote list"));
        }
        let stamp = Local::now().to_rfc3339_opts(SecondsFormat::Secs, false);
        let mut quotes = Vec::new();
        let mut identities = Vec::new();
        let mut details = Vec::new();
        for item in items {
            let Some(item) = item.as_object() else {
                return Err(Error::invalid("Invalid market quote"));
            };
            let name = match item.get("name") {
                Some(Value::String(name)) => name.split_whitespace().collect::<Vec<_>>().join(" "),
                Some(Value::Number(number)) => number.to_string(),
                Some(Value::Bool(value)) => value.to_string(),
                _ => String::new(),
            };
            let price = item.get("price");
            let price = match price {
                Some(Value::Number(number)) => number.as_i64(),
                _ => None,
            };
            if name.is_empty()
                || name.chars().count() > 100
                || !price.is_some_and(|price| (0..=1_000_000_000_000).contains(&price))
            {
                return Err(Error::invalid("Invalid market quote"));
            }
            let price = price.unwrap_or_default();
            if price > 0 {
                quotes.push((region.clone(), name.clone(), price, stamp.clone()));
            }
            if let Some(id) = item.get("id").and_then(Value::as_i64)
                && id > 0
            {
                let category = match item.get("category") {
                    Some(Value::Number(number)) => {
                        number.as_i64().map(SqlValue::Integer).unwrap_or_else(|| {
                            number
                                .as_f64()
                                .map(SqlValue::Real)
                                .unwrap_or(SqlValue::Null)
                        })
                    }
                    Some(Value::String(text)) => SqlValue::Text(text.clone()),
                    _ => SqlValue::Null,
                };
                identities.push((region.clone(), id, name.clone(), category));
                if write_details && price > 0 {
                    let mut detail = Map::new();
                    for (source, destination) in [
                        ("currentStock", "stock"),
                        ("lastSoldPrice", "last_sold_price"),
                        ("lastSoldTime", "last_sold_at"),
                        ("priceMin", "min_price"),
                        ("priceMax", "max_price"),
                        ("totalTrades", "trades"),
                    ] {
                        if let Some(value) = item
                            .get(source)
                            .or_else(|| item.get(destination))
                            .and_then(Value::as_i64)
                            .filter(|value| *value >= 0)
                        {
                            detail.insert(destination.to_owned(), json!(value));
                        }
                    }
                    details.push((id, name.clone(), price, detail));
                }
            }
        }
        let mut db = self.connect()?;
        let mut prior = BTreeMap::new();
        if write_details && Self::table_exists(&db, "market_quote_details") {
            let mut statement =
                db.prepare("SELECT id,payload FROM market_quote_details WHERE region=?")?;
            let rows = statement.query_map([&region], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (id, payload) = row?;
                if let Ok(Value::Object(detail)) = serde_json::from_str(&payload) {
                    prior.insert(id, detail);
                }
            }
        }
        let details = details
            .into_iter()
            .map(|(id, name, price, fields)| {
                let mut detail = Map::new();
                if let Some(old) = prior.get(&id) {
                    for key in [
                        "daily_volume",
                        "fourteen_day_volume",
                        "volume_source_updated_at",
                    ] {
                        if let Some(value) = old.get(key) {
                            detail.insert(key.to_owned(), value.clone());
                        }
                    }
                }
                detail.insert("id".to_owned(), json!(id));
                detail.insert("name".to_owned(), json!(name));
                detail.insert("price".to_owned(), json!(price));
                detail.insert("source".to_owned(), json!("Arsha Central Market"));
                detail.insert("price_basis".to_owned(), json!("market_base"));
                detail.insert("region".to_owned(), json!(region));
                detail.insert("updated_at".to_owned(), json!(stamp));
                for (key, value) in fields {
                    detail.insert(key, value);
                }
                (region.clone(), id, Value::Object(detail).to_string())
            })
            .collect::<Vec<_>>();
        let transaction = db.transaction()?;
        {
            let mut statement = transaction.prepare(
                "INSERT INTO market_quotes VALUES (?, ?, ?, ?) ON CONFLICT(region,item) DO UPDATE SET unit_price=excluded.unit_price,updated_at=excluded.updated_at",
            )?;
            for row in &quotes {
                statement.execute(params![row.0, row.1, row.2, row.3])?;
            }
        }
        if activate {
            transaction.execute("UPDATE market_context SET region=? WHERE id=1", [&region])?;
        }
        {
            let mut statement = transaction.prepare(
                "INSERT INTO market_items VALUES (?, ?, ?, ?) ON CONFLICT(region,id) DO UPDATE SET name=excluded.name,category=COALESCE(excluded.category,market_items.category)",
            )?;
            for row in &identities {
                statement.execute(params![row.0, row.1, row.2, row.3])?;
            }
        }
        if write_details {
            let mut statement = transaction.prepare(
                "INSERT INTO market_quote_details VALUES (?, ?, ?) ON CONFLICT(region,id) DO UPDATE SET payload=excluded.payload",
            )?;
            for row in &details {
                statement.execute(params![row.0, row.1, row.2])?;
            }
        }
        transaction.commit()?;
        Ok(quotes.len())
    }

    /// The saved region, if the cache context exists. A missing or empty value
    /// stays absent; it never invents NA over another saved region.
    pub fn market_region(&self) -> Result<Option<String>> {
        let db = self.connect()?;
        if !Self::table_exists(&db, "market_context") {
            return Ok(None);
        }
        let region: Option<String> = db
            .query_row("SELECT region FROM market_context WHERE id=1", [], |row| {
                row.get(0)
            })
            .ok();
        Ok(region
            .map(|region| region.trim().to_uppercase())
            .filter(|region| !region.is_empty()))
    }

    /// One region's cached market rows for the native market view. The union is
    /// `market_items` plus `market_quotes`: a catalog item without a quote is an
    /// unknown price, not an absent item. NPC vendor quotes are not Central
    /// Market rows. Details only decorate a matching identity/name; a malformed
    /// detail JSON fails the snapshot instead of serving a partial cache.
    pub fn market_rows(&self, region: &str) -> Result<Vec<Value>> {
        let region = region.trim().to_uppercase();
        if region != "NA" && region != "EU" {
            return Err(Error::invalid("Unknown market region"));
        }
        let db = self.connect()?;
        if !Self::table_exists(&db, "market_quotes") && !Self::table_exists(&db, "market_items") {
            return Ok(Vec::new());
        }
        struct Row {
            id: Option<i64>,
            name: String,
            category: Option<i64>,
            price: Option<i64>,
            stock: Option<i64>,
            daily_volume: Option<f64>,
            updated_at: Option<String>,
            source: Option<String>,
            basis: Option<String>,
        }
        let mut rows: BTreeMap<String, Row> = BTreeMap::new();
        if Self::table_exists(&db, "market_items") {
            let mut statement = db.prepare(
                "SELECT id,name,category FROM market_items WHERE region=? ORDER BY name,id",
            )?;
            let entries = statement.query_map([&region], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<i64>>(2)?,
                ))
            })?;
            for entry in entries {
                let (id, name, category) = entry?;
                let name = name.trim().to_owned();
                if name.is_empty() {
                    continue;
                }
                rows.entry(name.clone()).or_insert(Row {
                    id: Some(id),
                    name,
                    category,
                    price: None,
                    stock: None,
                    daily_volume: None,
                    updated_at: None,
                    source: None,
                    basis: None,
                });
            }
        }
        if Self::table_exists(&db, "market_quotes") {
            let mut statement = db.prepare(
                "SELECT item,unit_price,updated_at FROM market_quotes WHERE region=? ORDER BY item",
            )?;
            let entries = statement.query_map([&region], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })?;
            for entry in entries {
                let (name, price, stamp) = entry?;
                let name = name.trim().to_owned();
                if name.is_empty() || !(1..=1_000_000_000_000).contains(&price) {
                    continue;
                }
                let row = rows.entry(name.clone()).or_insert(Row {
                    id: None,
                    name,
                    category: None,
                    price: None,
                    stock: None,
                    daily_volume: None,
                    updated_at: None,
                    source: None,
                    basis: None,
                });
                row.price = Some(price);
                row.updated_at = Some(stamp);
                row.source = Some(format!("Central Market ({region})"));
                row.basis = Some("market".to_owned());
            }
        }
        if Self::table_exists(&db, "market_quote_details") {
            let mut statement = db.prepare(
                "SELECT id,payload FROM market_quote_details WHERE region=? ORDER BY id",
            )?;
            let entries = statement.query_map([&region], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })?;
            for entry in entries {
                let (id, payload) = entry?;
                let detail: Value = serde_json::from_str(&payload)?;
                let Some(name) = detail
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                else {
                    continue;
                };
                let Some(row) = rows.get_mut(name) else {
                    continue;
                };
                if row.id.is_some_and(|row_id| row_id != id) || row.price.is_none() {
                    continue;
                }
                row.id.get_or_insert(id);
                for key in ["stock", "daily_volume"] {
                    if let Some(value) = detail.get(key)
                        && let Some(number) = value
                            .as_f64()
                            .filter(|number| number.is_finite() && *number >= 0.0)
                    {
                        if key == "stock" {
                            row.stock = Some(number.floor() as i64);
                        } else {
                            row.daily_volume = Some(number);
                        }
                    }
                }
                for key in ["source", "price_basis"] {
                    if let Some(value) = detail.get(key).and_then(Value::as_str) {
                        if key == "source" {
                            row.source = Some(value.to_owned());
                        } else {
                            row.basis = Some(value.to_owned());
                        }
                    }
                }
            }
        }
        Ok(rows
            .into_values()
            .map(|row| {
                json!({
                    "id": row.id,
                    "name": row.name,
                    "category": row.category,
                    "price": row.price,
                    "stock": row.stock,
                    "daily_volume": row.daily_volume,
                    "updated_at": row.updated_at,
                    "source": row.source,
                    "basis": row.basis.unwrap_or_else(|| "unpriced".to_owned()),
                })
            })
            .collect())
    }

    /// Cached exact recipe-ID quotes. The shipped method refreshes Arsha when
    /// the cache misses; this implementation never does, and reports the miss
    /// instead of returning a partial list that a caller could read as complete.
    pub fn cached_recipe_quotes(&self, ids: &[i64], region: &str) -> Result<Vec<Value>> {
        let region = region.to_uppercase();
        if region != "NA" && region != "EU" {
            return Err(Error::invalid("Unknown market region"));
        }
        if ids.is_empty() || ids.len() > 64 {
            return Err(Error::invalid("Use 1-64 recipe item IDs"));
        }
        if ids.iter().any(|id| !(1..10_000_000).contains(id)) {
            return Err(Error::invalid("Invalid recipe item ID"));
        }
        let db = self.connect()?;
        let mut items = Vec::new();
        for id in ids {
            let detail = cached_quote(&db, &region, *id)?.ok_or_else(|| {
                Error::unavailable(
                    "Recipe quote is not cached locally; network refresh is not part of P3",
                )
            })?;
            items.push(detail);
        }
        Ok(items)
    }

    /// Cached recipe-market snapshot. As above, never fetches. Only details
    /// whose IDs belong to the bundled craft spec are returned; a malformed or
    /// wrong-name row fails the whole snapshot. `missing` names the craft IDs
    /// the cache does not cover, so a partial cache cannot look complete.
    pub fn cached_recipe_snapshot(&self, region: &str) -> Result<RecipeSnapshot> {
        let region = region.to_uppercase();
        if region != "NA" && region != "EU" {
            return Err(Error::invalid("Unknown market region"));
        }
        let recipe_ids: std::collections::HashSet<i64> = crate::assets::crafting()
            .get("items")
            .and_then(Value::as_object)
            .into_iter()
            .flat_map(|items| items.keys())
            .filter_map(|id| id.parse().ok())
            .collect();
        let db = self.connect()?;
        let mut items = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        {
            let mut statement = db.prepare(
                "SELECT id,payload FROM market_quote_details WHERE region=? ORDER BY id",
            )?;
            let rows = statement.query_map([&region], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (id, payload) = row?;
                if !recipe_ids.contains(&id) {
                    continue;
                }
                let mut detail: Value = serde_json::from_str(&payload)?;
                validate_detail(&detail, id, &region)?;
                if let Some(object) = detail.as_object_mut() {
                    object
                        .entry("region".to_owned())
                        .or_insert_with(|| json!(region));
                }
                seen.insert(id);
                items.push(detail);
            }
        }
        // A bridge-only profile may only have `market_quotes` (written by
        // `/market-prices`) and no provider details. Those base quotes are a
        // complete, honest source for the recipe snapshot.
        let mut statement = db.prepare(
            "SELECT i.id,i.name,q.unit_price,q.updated_at FROM market_items i JOIN market_quotes q ON q.region=i.region AND q.item=i.name WHERE i.region=? ORDER BY i.id",
        )?;
        let rows = statement.query_map([&region], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, String>(3)?,
            ))
        })?;
        for row in rows {
            let (id, name, price, stamp) = row?;
            if !recipe_ids.contains(&id) || !seen.insert(id) {
                continue;
            }
            if let Some(expected) = crate::craft::item_name(id)
                && name != expected
            {
                continue;
            }
            items.push(json!({
                "id": id,
                "name": name,
                "price": price,
                "updated_at": stamp,
                "region": region,
                "price_basis": "market_base",
                "source": "Arsha Central Market base price (cached)",
            }));
        }
        if items.is_empty() {
            return Err(Error::unavailable(
                "Recipe market snapshot is not cached locally; network refresh is not part of P3",
            ));
        }
        let missing = crate::craft::item_ids()
            .into_iter()
            .filter(|id| !seen.contains(id))
            .collect();
        Ok(RecipeSnapshot { items, missing })
    }

    /// Exact names from the market catalog. Used by recipe-name lookups without
    /// the network path.
    pub fn cached_names(&self, names: &[String], region: &str) -> Result<Vec<Value>> {
        let region = region.to_uppercase();
        if region != "NA" && region != "EU" {
            return Err(Error::invalid("Unknown market region"));
        }
        if names.is_empty() || names.len() > 64 {
            return Err(Error::invalid("Invalid recipe lookup"));
        }
        if names
            .iter()
            .any(|name| name.is_empty() || name.chars().count() > 100)
        {
            return Err(Error::invalid("Invalid item names"));
        }
        let db = self.connect()?;
        let mut items = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        let catalog: Vec<(i64, String)> = {
            let mut statement =
                db.prepare("SELECT id,name FROM market_items WHERE region=? ORDER BY id")?;
            let rows = statement.query_map([&region], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        for name in names {
            let key = market_name_key(name);
            let identities: Vec<&(i64, String)> = catalog
                .iter()
                .filter(|(_, candidate)| market_name_key(candidate) == key)
                .collect();
            if identities.len() != 1 {
                // A case/whitespace variant resolves to one exact catalog row;
                // an ambiguous key is not guessed.
                continue;
            }
            let (id, name) = identities[0];
            if !seen.insert(*id) {
                continue;
            }
            let quote: Option<(i64, String, String)> = db
                .query_row(
                    "SELECT unit_price,updated_at,region FROM market_quotes WHERE region=? AND item=?",
                    params![region, name],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .ok();
            let Some((price, stamp, quote_region)) = quote else {
                return Err(Error::unavailable(
                    "Recipe name quote is not cached locally; network refresh is not part of P3",
                ));
            };
            let mut row = Map::new();
            row.insert("id".to_owned(), json!(id));
            row.insert("name".to_owned(), json!(name));
            row.insert("price".to_owned(), json!(price));
            row.insert("updated_at".to_owned(), json!(stamp));
            row.insert("region".to_owned(), json!(quote_region));
            items.push(Value::Object(row));
        }
        Ok(items)
    }
}

/// A recipe quote row must be usable without guessing: identity, name, region
/// and a positive base price. A malformed provider detail is unavailable, not
/// a `200` with an unpriceable row.
fn validate_detail(detail: &Value, id: i64, region: &str) -> Result<()> {
    if detail.get("id").and_then(Value::as_i64) != Some(id) {
        return Err(Error::unavailable(
            "Cached recipe quote has a different identity",
        ));
    }
    let Some(name) = detail.get("name").and_then(Value::as_str) else {
        return Err(Error::unavailable("Cached recipe quote has no item name"));
    };
    if name.trim().is_empty() {
        return Err(Error::unavailable("Cached recipe quote has no item name"));
    }
    if let Some(expected) = crate::craft::item_name(id)
        && name != expected
    {
        return Err(Error::unavailable(
            "Cached recipe quote has the wrong item name",
        ));
    }
    if !detail
        .get("price")
        .and_then(Value::as_i64)
        .is_some_and(|price| (1..=1_000_000_000_000).contains(&price))
    {
        return Err(Error::unavailable("Cached recipe quote has no base price"));
    }
    if let Some(cached_region) = detail.get("region").and_then(Value::as_str)
        && !cached_region.eq_ignore_ascii_case(region)
    {
        return Err(Error::unavailable(
            "Cached recipe quote is for another region",
        ));
    }
    Ok(())
}

/// Provider details when present, otherwise the bridge's own base quote from
/// `/market-prices`. Both are local cache reads; this never fetches.
fn cached_quote(db: &Connection, region: &str, id: i64) -> Result<Option<Value>> {
    let payload: Option<String> = db
        .query_row(
            "SELECT payload FROM market_quote_details WHERE region=? AND id=?",
            params![region, id],
            |row| row.get(0),
        )
        .ok();
    if let Some(payload) = payload {
        let mut detail: Value = serde_json::from_str(&payload)?;
        validate_detail(&detail, id, region)?;
        let object = detail
            .as_object_mut()
            .ok_or_else(|| Error::unavailable("Cached recipe quote is malformed"))?;
        object.insert("price_basis".to_owned(), json!("market_base"));
        // Keep the provider/cache stamp. Re-stamping a cached row with "now"
        // would make stale data look freshly fetched.
        object.insert("region".to_owned(), json!(region));
        object.insert(
            "source".to_owned(),
            json!("Arsha Central Market base price (cached)"),
        );
        return Ok(Some(detail));
    }
    let row: Option<(String, i64, String)> = db
        .query_row(
            "SELECT i.name,q.unit_price,q.updated_at FROM market_items i JOIN market_quotes q ON q.region=i.region AND q.item=i.name WHERE i.region=? AND i.id=?",
            params![region, id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .ok();
    Ok(row
        .filter(|(name, price, _)| {
            !name.trim().is_empty()
                && (1..=1_000_000_000_000).contains(price)
                && crate::craft::item_name(id).is_none_or(|expected| name == expected)
        })
        .map(|(name, price, stamp)| {
            json!({
                "id": id,
                "name": name,
                "price": price,
                "updated_at": stamp,
                "region": region,
                "price_basis": "market_base",
                "source": "Arsha Central Market base price (cached)",
            })
        }))
}
