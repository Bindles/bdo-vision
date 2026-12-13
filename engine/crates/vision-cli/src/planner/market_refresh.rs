//! Live Central Market quotes for the native Market view.
//!
//! This uses the same Arsha endpoint and the same `PriceBook` cache writer as
//! the browser and Python paths. The native host owns the HTTPS client. A provider row is accepted only when
//! it is the requested item, the base (`sid == 0`) row, and has a positive
//! integer `basePrice`. Missing or zero quotes are not written, so an unknown
//! price stays unknown.

use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

const BATCH: usize = 16;
const MAX_REQUESTS: u32 = 32;
const DEADLINE: Duration = Duration::from_secs(18);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(6);

/// Fetch base quotes for exact item IDs. Batches that the provider rejects are
/// split; a single rejected ID is skipped, as in the browser path. A transport
/// failure is returned so the caller can keep the old cache and show the error.
pub fn fetch_quotes(region: &str, ids: &[i64]) -> Result<Vec<Value>, String> {
    let region = region.trim().to_ascii_lowercase();
    if region != "na" && region != "eu" {
        return Err("Choose NA or EU for market quotes".to_owned());
    }
    let ids: Vec<i64> = ids
        .iter()
        .copied()
        .filter(|id| (1..10_000_000).contains(id))
        .collect();
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let requested: BTreeSet<i64> = ids.iter().copied().collect();
    let agent = ureq::AgentBuilder::new().timeout(REQUEST_TIMEOUT).build();
    let deadline = Instant::now() + DEADLINE;
    let mut budget = MAX_REQUESTS;
    let mut quotes = BTreeMap::new();
    for batch in ids.chunks(BATCH) {
        if Instant::now() >= deadline || budget == 0 {
            break;
        }
        lookup(
            &agent,
            &region,
            batch,
            &requested,
            &mut quotes,
            &mut budget,
            deadline,
        )?;
    }
    Ok(quotes.into_values().collect())
}

fn lookup(
    agent: &ureq::Agent,
    region: &str,
    batch: &[i64],
    requested: &BTreeSet<i64>,
    quotes: &mut BTreeMap<i64, Value>,
    budget: &mut u32,
    deadline: Instant,
) -> Result<(), String> {
    if batch.is_empty() || *budget == 0 || Instant::now() >= deadline {
        return Ok(());
    }
    *budget -= 1;
    let ids = batch
        .iter()
        .map(i64::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let url = format!("https://api.arsha.io/v2/{region}/GetWorldMarketSubList?id={ids}&lang=en");
    match agent.get(&url).call() {
        Ok(response) => {
            let payload: Value = response
                .into_json()
                .map_err(|error| format!("Arsha market returned invalid JSON: {error}"))?;
            collect_quotes(&payload, requested, quotes);
            Ok(())
        }
        Err(ureq::Error::Status(code, _)) if matches!(code, 400 | 404 | 500) => {
            if batch.len() > 1 {
                let middle = batch.len() / 2;
                lookup(
                    agent,
                    region,
                    &batch[..middle],
                    requested,
                    quotes,
                    budget,
                    deadline,
                )?;
                lookup(
                    agent,
                    region,
                    &batch[middle..],
                    requested,
                    quotes,
                    budget,
                    deadline,
                )?;
            }
            Ok(())
        }
        Err(error) => Err(format!("Arsha market request failed: {error}")),
    }
}

fn collect_quotes(value: &Value, requested: &BTreeSet<i64>, quotes: &mut BTreeMap<i64, Value>) {
    match value {
        Value::Array(rows) => {
            for row in rows {
                collect_quotes(row, requested, quotes);
            }
        }
        Value::Object(row) => {
            let Some(id) = row.get("id").and_then(Value::as_i64) else {
                return;
            };
            if !requested.contains(&id) || row.get("sid").and_then(Value::as_i64) != Some(0) {
                return;
            }
            let Some(name) = row
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|name| !name.is_empty() && name.chars().count() <= 100)
            else {
                return;
            };
            let Some(price) = row
                .get("basePrice")
                .and_then(Value::as_i64)
                .filter(|price| *price > 0)
            else {
                return;
            };
            let mut quote = json!({"id": id, "name": name, "price": price});
            for (source, destination) in [
                ("currentStock", "stock"),
                ("lastSoldPrice", "last_sold_price"),
                ("lastSoldTime", "last_sold_at"),
                ("priceMin", "min_price"),
                ("priceMax", "max_price"),
                ("totalTrades", "trades"),
            ] {
                if let Some(value) = row
                    .get(source)
                    .and_then(Value::as_i64)
                    .filter(|value| *value >= 0)
                {
                    quote[destination] = json!(value);
                }
            }
            quotes.insert(id, quote);
        }
        _ => {}
    }
}

/// Write fetched quotes through the shared cache writer. `activate` is false so
/// browsing EU in the native view does not change the profile's saved region.
pub fn store_quotes(
    history: &std::path::Path,
    region: &str,
    quotes: &[Value],
) -> Result<usize, String> {
    if quotes.is_empty() {
        return Ok(0);
    }
    let book = vision_planners::price_book::PriceBook::open(history)
        .map_err(|error| format!("quote cache: {error}"))?;
    book.update_market_snapshot(&Value::Array(quotes.to_vec()), region, false)
        .map_err(|error| format!("quote cache: {error}"))
}

#[cfg(test)]
mod tests {
    use super::{collect_quotes, fetch_quotes};
    use serde_json::{Value, json};
    use std::collections::{BTreeMap, BTreeSet};

    #[test]
    fn only_requested_base_rows_with_a_positive_price_are_kept() {
        let requested = BTreeSet::from([4601, 4651]);
        let mut quotes = BTreeMap::new();
        collect_quotes(
            &json!([
                [
                    {"id": 4601, "sid": 0, "name": " Ash Timber ", "basePrice": 1250},
                    {"id": 4601, "sid": 1, "name": "Enhancement", "basePrice": 9999},
                    {"id": 4651, "sid": 0, "name": "Ash Plank", "basePrice": 0},
                    {"id": 9999, "sid": 0, "name": "Not Requested", "basePrice": 50}
                ],
                {"id": 4651, "sid": 0, "name": "Ash Plank", "basePrice": 3200}
            ]),
            &requested,
            &mut quotes,
        );
        assert_eq!(quotes.len(), 2);
        assert_eq!(quotes[&4601]["name"], "Ash Timber");
        assert_eq!(quotes[&4601]["price"], 1250);
        assert_eq!(quotes[&4651]["price"], 3200);
    }

    #[test]
    fn a_zero_or_missing_price_never_becomes_a_quote() {
        let requested = BTreeSet::from([1, 2, 3]);
        let mut quotes = BTreeMap::new();
        collect_quotes(
            &json!([
                {"id": 1, "sid": 0, "name": "Zero", "basePrice": 0},
                {"id": 2, "sid": 0, "name": "Negative", "basePrice": -1},
                {"id": 3, "sid": 0, "name": "Missing"}
            ]),
            &requested,
            &mut quotes,
        );
        assert!(quotes.is_empty());
    }

    #[test]
    fn an_invalid_region_is_rejected_before_any_request() {
        assert!(fetch_quotes("AP", &[4601]).is_err());
        assert!(fetch_quotes("NA", &[]).unwrap().is_empty());
    }

    #[test]
    fn native_live_parser_matches_the_browser_base_quote_parser() {
        let fixture: Value = serde_json::from_str(include_str!(
            "../../../vision-planners/tests/fixtures/market-view-golden.json"
        ))
        .unwrap();
        for region in ["NA", "EU"] {
            let spec = &fixture["browser"]["payloads"][region];
            let ids = spec["ids"]
                .as_array()
                .unwrap()
                .iter()
                .map(|id| id.as_i64().unwrap())
                .collect::<BTreeSet<_>>();
            let mut native = BTreeMap::new();
            collect_quotes(&spec["rows"], &ids, &mut native);
            let browser = fixture["browser"]["views"][region]["quotes"]
                .as_array()
                .unwrap();
            assert_eq!(native.len(), browser.len(), "{region} quote count");
            for expected in browser {
                let id = expected["id"].as_i64().unwrap();
                let quote = native
                    .get(&id)
                    .unwrap_or_else(|| panic!("{region} missing native quote {id}"));
                assert_eq!(quote["name"], expected["name"], "{region} {id} name");
                assert_eq!(quote["price"], expected["price"], "{region} {id} price");
                for field in [
                    "stock",
                    "trades",
                    "last_sold_price",
                    "last_sold_at",
                    "min_price",
                    "max_price",
                ] {
                    assert_eq!(
                        quote.get(field),
                        expected.get(field),
                        "{region} {id} {field}"
                    );
                }
            }
        }
    }

    #[test]
    #[ignore = "live Arsha provider"]
    fn live_arsha_returns_a_positive_base_quote() {
        let quotes = fetch_quotes("NA", &[4601]).unwrap();
        let quote = quotes.iter().find(|quote| quote["id"] == 4601).unwrap();
        assert_eq!(quote["name"], "Ash Timber");
        assert!(quote["price"].as_i64().unwrap_or(0) > 0);
    }
}
