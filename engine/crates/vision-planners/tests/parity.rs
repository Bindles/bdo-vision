//! Golden parity: every expected value in `fixtures/p3-golden.json` was written
//! by the shipped Python modules from `engine/tools/p3_golden.py`.
//!
//! The fixture is a temporary database seed, not a copy of any profile. All
//! timestamps, session rows and quotes are synthetic, so the test never reads a
//! user's loot history or market cache.

use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::path::Path;
use vision_planners::{activity, cp, craft, gear, price_book::PriceBook, workerman};

const FIXTURE: &str = include_str!("fixtures/p3-golden.json");

fn seed(path: &Path) {
    let db = Connection::open(path).unwrap();
    db.execute_batch(
        "CREATE TABLE market_quotes (region TEXT NOT NULL, item TEXT NOT NULL, unit_price INTEGER NOT NULL, updated_at TEXT NOT NULL, PRIMARY KEY(region,item));
         CREATE TABLE market_context (id INTEGER PRIMARY KEY CHECK(id=1), region TEXT NOT NULL);
         INSERT INTO market_context VALUES (1,'NA');
         CREATE TABLE market_items (region TEXT NOT NULL, id INTEGER NOT NULL, name TEXT NOT NULL, category INTEGER, PRIMARY KEY(region,id));
         CREATE TABLE market_quote_details (region TEXT NOT NULL, id INTEGER NOT NULL, payload TEXT NOT NULL, PRIMARY KEY(region,id));
         CREATE TABLE vendor_quotes (id INTEGER PRIMARY KEY,name TEXT NOT NULL,unit_price INTEGER NOT NULL,updated_at TEXT NOT NULL,source_url TEXT NOT NULL);
         CREATE TABLE vendor_checks (id INTEGER PRIMARY KEY,checked_at REAL NOT NULL);
         CREATE TABLE loot (id INTEGER PRIMARY KEY, recorded_at TEXT NOT NULL, item TEXT NOT NULL, quantity INTEGER NOT NULL, source TEXT NOT NULL, session TEXT NOT NULL, kind TEXT NOT NULL);
         CREATE TABLE capture_spans (started_at REAL NOT NULL, ended_at REAL NOT NULL);
         CREATE TABLE insight_sessions (id TEXT PRIMARY KEY, created_at REAL NOT NULL, active_seconds REAL NOT NULL, label TEXT NOT NULL DEFAULT '', activity TEXT NOT NULL DEFAULT 'Other', recipe TEXT NOT NULL DEFAULT '', targets TEXT NOT NULL DEFAULT '[]', ended_at REAL, price_snapshot TEXT NOT NULL DEFAULT '{}');
         CREATE TABLE insight_members (session TEXT NOT NULL, loot_id INTEGER NOT NULL, PRIMARY KEY(session,loot_id));
         CREATE TABLE grind_details (session TEXT PRIMARY KEY, spot TEXT NOT NULL, goal INTEGER NOT NULL);",
    )
    .unwrap();
    let fixture: Value = serde_json::from_str(FIXTURE).unwrap();
    let stamp = fixture["stamp"].as_str().unwrap();
    for row in fixture["quotes"].as_array().unwrap() {
        db.execute(
            "INSERT INTO market_quotes VALUES ('NA',?,?,?)",
            params![row[1].as_str().unwrap(), row[2].as_i64().unwrap(), stamp],
        )
        .unwrap();
        db.execute(
            "INSERT INTO market_items VALUES ('NA',?,?,?)",
            params![
                row[0].as_i64().unwrap(),
                row[1].as_str().unwrap(),
                row[3].as_i64().unwrap()
            ],
        )
        .unwrap();
    }
    for (key, payload) in fixture["details"].as_object().unwrap() {
        db.execute(
            "INSERT INTO market_quote_details VALUES ('NA',?,?)",
            params![key.parse::<i64>().unwrap(), payload.to_string()],
        )
        .unwrap();
    }
    let vendor = fixture["vendor"].as_array().unwrap();
    db.execute(
        "INSERT INTO vendor_quotes VALUES (?,?,?,?,?)",
        params![
            vendor[0].as_i64().unwrap(),
            vendor[1].as_str().unwrap(),
            vendor[2].as_i64().unwrap(),
            vendor[3].as_str().unwrap(),
            vendor[4].as_str().unwrap()
        ],
    )
    .unwrap();
    for row in fixture["loot"].as_array().unwrap() {
        db.execute(
            "INSERT INTO loot VALUES (?,?,?,?,?,?,?)",
            params![
                row[0].as_i64().unwrap(),
                row[1].as_str().unwrap(),
                row[2].as_str().unwrap(),
                row[3].as_i64().unwrap(),
                row[4].as_str().unwrap(),
                row[5].as_str().unwrap(),
                row[6].as_str().unwrap()
            ],
        )
        .unwrap();
    }
    db.execute("INSERT INTO capture_spans VALUES (1000,1050)", [])
        .unwrap();
    let session = fixture["session"].as_array().unwrap();
    db.execute(
        "INSERT INTO insight_sessions VALUES (?,?,?,?,?,?,?,?,?)",
        params![
            session[0].as_str().unwrap(),
            session[1].as_f64().unwrap(),
            session[2].as_f64().unwrap(),
            session[3].as_str().unwrap(),
            session[4].as_str().unwrap(),
            session[5].as_str().unwrap(),
            session[6].as_str().unwrap(),
            session[7].as_f64(),
            session[8].as_str().unwrap()
        ],
    )
    .unwrap();
    for row in fixture["loot"].as_array().unwrap() {
        db.execute(
            "INSERT INTO insight_members VALUES ('s1',?)",
            params![row[0].as_i64().unwrap()],
        )
        .unwrap();
    }
    db.execute(
        "INSERT INTO grind_details VALUES ('s1','Gyfin Underground',20)",
        [],
    )
    .unwrap();
    let completed = fixture["completed_session"].as_array().unwrap();
    db.execute(
        "INSERT INTO insight_sessions VALUES (?,?,?,?,?,?,?,?,?)",
        params![
            completed[0].as_str().unwrap(),
            completed[1].as_f64().unwrap(),
            completed[2].as_f64().unwrap(),
            completed[3].as_str().unwrap(),
            completed[4].as_str().unwrap(),
            completed[5].as_str().unwrap(),
            completed[6].as_str().unwrap(),
            completed[7].as_f64(),
            completed[8].as_str().unwrap()
        ],
    )
    .unwrap();
    for id in [1, 2, 3] {
        db.execute("INSERT INTO insight_members VALUES ('s2',?)", [id])
            .unwrap();
    }
}

fn compare(actual: &Value, expected: &Value, path: &str, differences: &mut Vec<String>) {
    match (actual, expected) {
        (Value::Object(actual), Value::Object(expected)) => {
            for (key, value) in expected {
                match actual.get(key) {
                    Some(actual) => compare(actual, value, &format!("{path}.{key}"), differences),
                    None => differences.push(format!("{path}.{key}: missing")),
                }
            }
            for key in actual.keys() {
                if !expected.contains_key(key) {
                    differences.push(format!("{path}.{key}: unexpected"));
                }
            }
        }
        (Value::Array(actual), Value::Array(expected)) => {
            if actual.len() != expected.len() {
                differences.push(format!(
                    "{path}: length {} != {}",
                    actual.len(),
                    expected.len()
                ));
                return;
            }
            for (index, (actual, expected)) in actual.iter().zip(expected).enumerate() {
                compare(actual, expected, &format!("{path}[{index}]"), differences);
            }
        }
        (Value::Number(actual), Value::Number(expected)) => {
            // Python's JSON type is part of the contract for integer fields.
            // Goldens commonly print `2000` where a float port prints `2000.0`.
            if (expected.is_i64() || expected.is_u64()) && actual.as_i64() != expected.as_i64() {
                differences.push(format!("{path}: {actual} is not an integer"));
                return;
            }
            let (Some(actual), Some(expected)) = (actual.as_f64(), expected.as_f64()) else {
                differences.push(format!("{path}: unreadable numbers"));
                return;
            };
            if (actual - expected).abs() > 1e-6_f64.max(expected.abs() * 1e-9) {
                differences.push(format!("{path}: {actual} != {expected}"));
            }
        }
        (actual, expected) if actual == expected => {}
        _ => differences.push(format!("{path}: {actual} != {expected}")),
    }
}

fn assert_matches(actual: Value, expected: &Value, label: &str) {
    let mut differences = Vec::new();
    compare(&actual, expected, label, &mut differences);
    differences.truncate(40);
    assert!(
        differences.is_empty(),
        "{} golden differences:\n{}",
        label,
        differences.join("\n")
    );
}

#[test]
fn python_golden_contracts_match() {
    let fixture: Value = serde_json::from_str(FIXTURE).unwrap();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("history.sqlite3");
    seed(&path);
    let book = PriceBook::open(&path).unwrap();
    let prices = book.all(None).unwrap();
    assert_matches(
        serde_json::to_value(&prices).unwrap(),
        &fixture["prices"],
        "prices",
    );

    let timer =
        activity::timer_earnings(&path, &prices, 0, Some(1100.0), Some(1000.0), None, 1200.0)
            .unwrap();
    assert_matches(timer, &fixture["timer_earnings"], "timer_earnings");
    let timer = activity::timer_earnings(
        &path,
        &prices,
        0,
        Some(1100.0),
        Some(1000.0),
        Some("craft"),
        1200.0,
    )
    .unwrap();
    assert_matches(timer, &fixture["timer_craft"], "timer_craft");

    let session = activity::grind_session_detail(&path, &prices, "s1", 1200.0)
        .unwrap()
        .expect("fixture session");
    assert_matches(session, &fixture["grind_session"], "grind_session");
    let completed = activity::grind_session_detail(&path, &prices, "s2", 1200.0)
        .unwrap()
        .expect("completed fixture session");
    assert_matches(completed, &fixture["grind_completed"], "grind_completed");

    let model = craft::validate_model(&fixture["craft"]["model_body"]).unwrap();
    assert_matches(model, &fixture["craft"]["model"], "craft.model");
    let reply = craft::validate_reply(
        &fixture["craft"]["reply_body"],
        fixture["craft"]["recipe"].as_str().unwrap(),
    )
    .unwrap();
    assert_matches(reply, &fixture["craft"]["reply"], "craft.reply");

    gear::validate_backup(&fixture["gear"]["backup"]).unwrap();
    assert!(gear::validate_backup(&json_enhance_31()).is_err());

    let report = cp::calculate(&fixture["cp"]["state"], &prices).unwrap();
    assert_matches(report.clone(), &fixture["cp"]["report"], "cp.report");
    assert_matches(
        cp::target_plan(&report).unwrap(),
        &fixture["cp"]["target_plan"],
        "cp.target_plan",
    );
    let modeled = workerman::model_job(
        &fixture["workerman"]["job"],
        &report,
        &prices,
        Some(&fixture["workerman"]["assumptions"]),
    )
    .unwrap();
    assert_matches(modeled, &fixture["workerman"]["model"], "workerman.model");
    let normalized = workerman::normalize(
        &fixture["workerman"]["raw"],
        &"a".repeat(40),
        1_700_000_000.0,
    )
    .unwrap();
    assert_matches(
        normalized,
        &fixture["workerman"]["normalized"],
        "workerman.normalized",
    );

    let mut subset = prices.clone();
    let keep: std::collections::BTreeSet<&str> = fixture["cp_incomplete"]["quotes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    subset.retain(|name, _| keep.contains(name.as_str()));
    let incomplete = cp::calculate(&fixture["cp_incomplete"]["state"], &subset).unwrap();
    assert_matches(
        incomplete.clone(),
        &fixture["cp_incomplete"]["report"],
        "cp.incomplete",
    );
    assert_eq!(incomplete["cashComplete"], json!(false));

    let mut ineligible_state = fixture["cp"]["state"].clone();
    ineligible_state["target"] = json!(491);
    let ineligible_report = cp::calculate(&ineligible_state, &prices).unwrap();
    let ineligible = workerman::model_job(
        &fixture["workerman"]["job"],
        &ineligible_report,
        &prices,
        None,
    )
    .unwrap();
    assert_matches(
        ineligible,
        &fixture["workerman_ineligible"],
        "workerman.ineligible",
    );

    let mut unpriced = prices.clone();
    unpriced.remove("Potato");
    let unpriced =
        workerman::model_job(&fixture["workerman"]["job"], &report, &unpriced, None).unwrap();
    assert_matches(
        unpriced,
        &fixture["workerman_unpriced"],
        "workerman.unpriced",
    );
}

fn json_enhance_31() -> Value {
    serde_json::json!({
        "version": 1,
        "builds": [{"id": "a", "name": "A", "current": {"helmet": {"id": 1, "name": "Ring", "enhance": 31}}, "target": {}}]
    })
}

#[test]
fn market_rows_keep_region_and_unknown_prices() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("history.sqlite3");
    let book = PriceBook::open(&path).unwrap();
    book.update_market(
        &json!([
            {"id": 1, "name": "Quoted Item", "price": 100},
            {"id": 2, "name": "Unknown Item", "price": 0}
        ]),
        "NA",
        true,
    )
    .unwrap();
    book.update_market(
        &json!([{"id": 3, "name": "EU Item", "price": 300}]),
        "EU",
        false,
    )
    .unwrap();
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute(
        "INSERT INTO market_quote_details VALUES ('NA',1,?)",
        [r#"{"id":1,"name":"Quoted Item","price":100,"stock":5,"daily_volume":2.5}"#],
    )
    .unwrap();
    drop(db);

    assert_eq!(book.market_region().unwrap().as_deref(), Some("NA"));
    let na = book.market_rows("na").unwrap();
    let quoted = na.iter().find(|row| row["name"] == "Quoted Item").unwrap();
    assert_eq!(quoted["id"], 1);
    assert_eq!(quoted["price"], 100);
    assert_eq!(quoted["stock"], 5);
    assert_eq!(quoted["daily_volume"], 2.5);
    assert_eq!(
        book.all(Some("NA")).unwrap()["Quoted Item"]["unit_price"],
        100
    );
    let unknown = na.iter().find(|row| row["name"] == "Unknown Item").unwrap();
    assert_eq!(unknown["id"], 2);
    assert_eq!(unknown["price"], Value::Null);
    assert_eq!(unknown["stock"], Value::Null);
    assert_eq!(unknown["basis"], "unpriced");
    let eu = book.market_rows("EU").unwrap();
    assert_eq!(eu.len(), 1);
    assert_eq!(eu[0]["name"], "EU Item");
    assert_eq!(book.market_region().unwrap().as_deref(), Some("NA"));

    // The row union includes a quote with no catalog identity. A vendor-only
    // price stays out of the Central Market rows even when the catalog names it.
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS vendor_quotes (id INTEGER PRIMARY KEY,name TEXT NOT NULL,unit_price INTEGER NOT NULL,updated_at TEXT NOT NULL,source_url TEXT NOT NULL);
         INSERT INTO market_quotes VALUES ('NA','Quote Only',777,'2026-12-11T09:30:00+00:00');
         INSERT INTO market_items VALUES ('NA',10,'Vendor Only',1);
         INSERT INTO vendor_quotes VALUES (10,'Vendor Only',999,'2026-12-11T09:30:00+00:00','synthetic');",
    )
    .unwrap();
    drop(db);
    let na = book.market_rows("NA").unwrap();
    let quote_only = na.iter().find(|row| row["name"] == "Quote Only").unwrap();
    assert_eq!(quote_only["id"], Value::Null);
    assert_eq!(quote_only["price"], 777);
    let vendor = na.iter().find(|row| row["name"] == "Vendor Only").unwrap();
    assert_eq!(
        vendor["price"],
        Value::Null,
        "vendor price is not a market quote"
    );

    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute(
        "DELETE FROM market_quotes WHERE region='NA' AND item='Quoted Item'",
        [],
    )
    .unwrap();
    drop(db);
    let na = book.market_rows("NA").unwrap();
    let quoted = na.iter().find(|row| row["name"] == "Quoted Item").unwrap();
    assert_eq!(quoted["id"], 1);
    assert_eq!(quoted["price"], Value::Null);

    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute(
        "UPDATE market_quote_details SET payload='not json' WHERE region='NA' AND id=1",
        [],
    )
    .unwrap();
    drop(db);
    assert!(
        book.market_rows("NA").is_err(),
        "malformed detail fails the snapshot rather than serving a partial cache"
    );
    assert!(book.market_rows("AP").is_err());
}

#[test]
fn cached_market_writes_round_trip_without_network_or_invented_prices() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("history.sqlite3");
    seed(&path);
    let book = PriceBook::open(&path).unwrap();
    let before = book.all(None).unwrap();
    let count = book
        .update_market(
            &serde_json::json!([
                {"id": 7003, "name": "  Potato  ", "price": 2500, "category": 1},
                {"id": 1, "name": "Free Sample", "price": 0}
            ]),
            "eu",
            false,
        )
        .unwrap();
    assert_eq!(count, 1);
    let eu = book.all(Some("eu")).unwrap();
    assert_eq!(eu["Potato"]["unit_price"], 2500);
    assert_eq!(eu["Potato"]["region"], "EU");
    assert!(!eu.contains_key("Free Sample"));
    assert_eq!(book.all(None).unwrap(), before);
    assert!(
        book.update_market(&serde_json::json!({"x": 1}), "NA", true)
            .is_err()
    );
    assert!(
        book.update_market(&serde_json::json!([]), "AP", true)
            .is_err()
    );
    let recipe = book.cached_recipe_quotes(&[7003], "NA").unwrap();
    assert_eq!(recipe.len(), 1);
    assert_eq!(recipe[0]["name"], "Potato");
    assert_eq!(recipe[0]["price_basis"], "market_base");
    assert!(book.cached_recipe_quotes(&[9_999_999], "NA").is_err());
    let snapshot = book.cached_recipe_snapshot("NA").unwrap();
    assert!(!snapshot.items.is_empty());
    assert!(!snapshot.missing.is_empty());
    let names = book.cached_names(&["  potato  ".to_owned()], "NA").unwrap();
    assert_eq!(names[0]["name"], "Potato");

    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute(
        "INSERT OR REPLACE INTO market_quote_details VALUES ('NA',7003,?)",
        [r#"{"id":7003,"name":"Potato","price":0}"#],
    )
    .unwrap();
    assert!(book.cached_recipe_quotes(&[7003], "NA").is_err());
    db.execute(
        "INSERT OR REPLACE INTO market_quote_details VALUES ('NA',7003,?)",
        [r#"{"id":7003,"name":"Wrong Item","price":2000}"#],
    )
    .unwrap();
    assert!(book.cached_recipe_quotes(&[7003], "NA").is_err());
    db.execute(
        "INSERT OR REPLACE INTO market_quote_details VALUES ('NA',7003,?)",
        [r#"{"id":7003,"name":"Potato","price":2000,"updated_at":"2020-01-01T00:00:00+00:00"}"#],
    )
    .unwrap();
    let cached = book.cached_recipe_quotes(&[7003], "NA").unwrap();
    assert_eq!(cached[0]["updated_at"], "2020-01-01T00:00:00+00:00");
    db.execute(
        "INSERT OR REPLACE INTO market_quote_details VALUES ('NA',7003,?)",
        [r#"{"id":7003,"name":"Wrong Item","price":2000}"#],
    )
    .unwrap();
    assert!(book.cached_recipe_snapshot("NA").is_err());
    db.execute(
        "DELETE FROM market_quote_details WHERE region='NA' AND id=7003",
        [],
    )
    .unwrap();
}
