//! Real-loopback HTTP tests for the shipped bridge contract.
//!
//! These are the Rust ports of `tests/test_bridge.py` and
//! `tests/test_bridge_security.py`, plus the P2 additions: `/durability`
//! revision slimming, the explicit Python-only route table, and SSE.

use serde_json::{Map, Value, json};
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::time::{Duration, Instant};
use tempfile::TempDir;
use vision_bridge::{
    BRIDGE_VERSION, Bridge, BridgeConfig, Reading, SEND_BRIDGE_VERSION, profile_id,
};

struct Fixture {
    _temp: TempDir,
    bridge: Bridge,
}

fn fixture() -> Fixture {
    let temp = tempfile::tempdir().unwrap();
    let planner = temp.path().join("bdo-market-intelligence.html");
    std::fs::write(
        &planner,
        "<!doctype html><title>planner</title><script>function pollBridge(){}</script>",
    )
    .unwrap();
    std::fs::write(
        planner.with_file_name("fairycodex.html"),
        "<html>FairyCodex V36.1</html>",
    )
    .unwrap();
    let bridge = start_bridge(&planner, vec![0]);
    Fixture {
        _temp: temp,
        bridge,
    }
}

fn start_bridge(planner: &Path, ports: Vec<u16>) -> Bridge {
    let mut config = BridgeConfig::new(planner);
    config.ports = ports;
    config.profile_id = "test-profile".to_owned();
    config.app_version = "0.2.0-test".to_owned();
    Bridge::start(config).unwrap()
}

struct Response {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Response {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(header, _)| header.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or_else(|error| {
            panic!(
                "response body is not JSON ({error}): {}",
                String::from_utf8_lossy(&self.body)
            )
        })
    }
}

fn raw_request(port: u16, request: &[u8]) -> std::io::Result<Response> {
    let mut stream = TcpStream::connect(("127.0.0.1", port))?;
    stream.set_read_timeout(Some(Duration::from_secs(7)))?;
    stream.set_write_timeout(Some(Duration::from_secs(7)))?;
    stream.write_all(request)?;
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes)?;
    Ok(parse_response(&bytes))
}

fn parse_response(bytes: &[u8]) -> Response {
    let split = bytes
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("response must contain a header terminator");
    let head = std::str::from_utf8(&bytes[..split]).unwrap();
    let body = bytes[split + 4..].to_vec();
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|text| text.parse().ok())
        .expect("status line");
    let headers = lines
        .filter_map(|line| {
            line.split_once(':')
                .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_owned()))
        })
        .collect();
    Response {
        status,
        headers,
        body,
    }
}

fn get_headers(port: u16, path: &str, headers: &[(&str, &str)]) -> Response {
    let mut request = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n");
    for (name, value) in headers {
        request.push_str(&format!("{name}: {value}\r\n"));
    }
    request.push_str("\r\n");
    raw_request(port, request.as_bytes()).unwrap()
}

fn get(port: u16, path: &str) -> Response {
    get_headers(port, path, &[])
}

fn post_json(port: u16, path: &str, value: Value) -> Response {
    let body = serde_json::to_vec(&value).unwrap();
    let mut request = format!(
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        body.len()
    )
    .into_bytes();
    request.extend_from_slice(&body);
    raw_request(port, &request).unwrap()
}

fn assert_security_headers(response: &Response) {
    assert_eq!(response.header("x-frame-options"), Some("DENY"));
    assert_eq!(response.header("x-content-type-options"), Some("nosniff"));
    assert_eq!(
        response.header("cross-origin-opener-policy"),
        Some("same-origin")
    );
    assert_eq!(
        response.header("cross-origin-resource-policy"),
        Some("same-origin")
    );
    assert_eq!(
        response.header("x-permitted-cross-domain-policies"),
        Some("none")
    );
    assert_eq!(response.header("referrer-policy"), Some("no-referrer"));
    assert_eq!(response.header("x-xss-protection"), Some("0"));
    assert_eq!(
        response.header("content-security-policy"),
        Some("frame-ancestors 'none'; object-src 'none'; base-uri 'none'")
    );
    assert_eq!(
        response.header("permissions-policy"),
        Some("camera=(), microphone=(), geolocation=()")
    );
    assert_eq!(response.header("cache-control"), Some("no-store"));
}

#[test]
fn health_and_initial_durability_keep_the_shipped_shape() {
    let fixture = fixture();
    let port = fixture.bridge.port();
    let health = get(port, "/health");
    assert_eq!(health.status, 200);
    assert_security_headers(&health);
    let body = health.json();
    assert_eq!(body["ok"], json!(true));
    assert_eq!(body["bridge_version"], json!(BRIDGE_VERSION));
    assert_eq!(body["app_version"], json!("0.2.0-test"));
    assert_eq!(body["app_id"], json!("bdo-vision"));
    assert_eq!(body["profile_id"], json!("test-profile"));
    assert_eq!(body["port"], json!(port));
    assert_eq!(body["planner_exists"], json!(true));
    assert_eq!(body["pid"], json!(std::process::id()));
    assert_eq!(body["last_ack_signal"], json!(0));
    assert_eq!(body["last_ack_at"], json!(0.0));
    assert!(body.get("data_path").is_none());
    assert!(
        !String::from_utf8_lossy(&health.body).contains(fixture._temp.path().to_str().unwrap()),
        "/health must not expose the profile path"
    );

    let durability = get(port, "/durability");
    assert_eq!(durability.status, 200);
    let body = durability.json();
    for key in [
        "current",
        "maximum",
        "seconds_per_craft",
        "signal",
        "sent_at",
        "observed_at",
        "instance_id",
        "session_id",
        "bridge_version",
    ] {
        assert!(body.get(key).is_some(), "missing /durability key {key}");
    }
    assert_eq!(body["current"], json!(1000));
    assert_eq!(body["maximum"], json!(3000));
    assert_eq!(body["signal"], json!(0));
    assert_eq!(body["session_id"], json!(""));
    assert_eq!(body["bridge_version"], json!(BRIDGE_VERSION));
    assert_eq!(body["instance_id"], json!(fixture.bridge.instance_id()));
    assert_eq!(body["craft_panel_request"], Value::Null);
    assert!(body.get("crafting_loot").is_none());
    assert_eq!(body["companion"], json!({}));
    assert_eq!(body["inventory_snapshot"], json!({}));
    assert_eq!(body["guild_status"]["enabled"], json!(false));
}

#[test]
fn published_readings_filter_snapshots_and_freeze_guild_receipts() {
    let fixture = fixture();
    let port = fixture.bridge.port();

    let mut reading = Reading::new(350, 3000, 1.2);
    reading.observed_at = Some(123.0);
    reading.session_id = Some("existing".to_owned());
    reading.source = Some("ocr".to_owned());
    let returned = fixture.bridge.publish_reading(reading).unwrap();
    assert_eq!(returned["signal"], json!(1));
    assert_eq!(returned["bridge_version"], json!(SEND_BRIDGE_VERSION));
    assert!(
        returned["sent_at"].as_f64().unwrap() > 0.0,
        "send must stamp sent_at"
    );

    let body = get(port, "/durability").json();
    assert_eq!(body["current"], json!(350));
    assert_eq!(body["maximum"], json!(3000));
    assert_eq!(body["observed_at"], json!(123.0));
    assert_eq!(body["session_id"], json!("existing"));
    assert_eq!(body["source"], json!("ocr"));
    assert_eq!(body["bridge_version"], json!(SEND_BRIDGE_VERSION));

    let mut zero_observed = Reading::new(350, 3000, 1.0);
    zero_observed.observed_at = Some(0.0);
    let zero = fixture.bridge.publish_reading(zero_observed).unwrap();
    assert!(
        zero["observed_at"].as_f64().unwrap() > 0.0,
        "Python treats a zero observed_at as not supplied"
    );

    let mut companion = Map::new();
    companion.insert("remaining".to_owned(), json!(90));
    companion.insert("image".to_owned(), json!("excluded"));
    fixture.bridge.update_companion_status(&companion).unwrap();
    let mut guild = Map::new();
    guild.insert("complete".to_owned(), json!(true));
    guild.insert(
        "reminder".to_owned(),
        json!({"key": "complete", "message": "Accept next quest"}),
    );
    guild.insert("image".to_owned(), json!("excluded"));
    fixture.bridge.update_guild_status(&guild).unwrap();

    let body = get(port, "/durability").json();
    assert_eq!(body["companion"]["remaining"], json!(90));
    assert!(body["companion"].get("image").is_none());
    assert_eq!(body["guild_status"]["reminder"]["key"], json!("complete"));
    assert!(body["guild_status"].get("image").is_none());

    let mut quest = Map::new();
    quest.insert("current".to_owned(), json!(49));
    quest.insert("target".to_owned(), json!(600));
    quest.insert("last_at".to_owned(), json!(100));
    quest.insert("label".to_owned(), json!("Alchemy guild"));
    quest.insert("objective".to_owned(), json!("Obtain Catalyst"));
    quest.insert("eta".to_owned(), json!(999));
    quest.insert("image".to_owned(), json!("excluded"));
    let mut reading = Reading::new(350, 3000, 1.0);
    reading.guild_quest = Some(quest);
    fixture.bridge.publish_reading(reading).unwrap();

    let saved = get(port, "/durability").json()["guild_quest"].clone();
    assert_eq!(saved["current"], json!(49));
    assert_eq!(saved["last_at"], json!(100));
    assert_eq!(saved["label"], json!("Alchemy guild"));
    assert!(saved.get("eta").is_none());
    assert!(saved.get("image").is_none());
}

#[test]
fn loot_revision_slims_only_the_matching_snapshot() {
    let fixture = fixture();
    let port = fixture.bridge.port();
    let mut reading = Reading::new(350, 3000, 1.0);
    reading.crafting_loot = Some(json!({
        "summary_revision": "rev-a",
        "items": [{"item": "Black Stone", "quantity": 7}],
        "total": 7,
    }));
    fixture.bridge.publish_reading(reading).unwrap();

    let slim = get(port, "/durability?loot_revision=rev-a").json();
    assert!(slim["crafting_loot"].get("items").is_none());
    assert_eq!(slim["crafting_loot"]["items_unchanged"], json!(true));
    assert_eq!(slim["crafting_loot"]["total"], json!(7));

    let full = get(port, "/durability?loot_revision=rev-b").json();
    assert!(full["crafting_loot"].get("items").is_some());
    assert!(full["crafting_loot"].get("items_unchanged").is_none());

    let signal = fixture.bridge.health()["signal"].clone();
    fixture.bridge.clear_crafting_loot();
    let cleared = get(port, "/durability").json();
    assert!(cleared.get("crafting_loot").is_none());
    assert_eq!(fixture.bridge.health()["signal"], signal);

    fixture.bridge.update_crafting_loot(json!({
        "summary_revision": "rev-c",
        "items": [{"item": "Cron Stone", "quantity": 3}],
    }));
    let updated = get(port, "/durability").json();
    assert_eq!(
        updated["crafting_loot"]["items"][0]["item"],
        json!("Cron Stone")
    );
    assert_eq!(fixture.bridge.health()["signal"], signal);

    fixture
        .bridge
        .publish_reading(Reading::new(350, 3000, 1.0))
        .unwrap();
    let cleared = get(port, "/durability").json();
    assert!(
        cleared.get("crafting_loot").is_none(),
        "send() replaces the payload; an omitted loot snapshot must clear the old one"
    );
}

#[test]
fn reads_reject_foreign_and_other_local_origins() {
    let fixture = fixture();
    let port = fixture.bridge.port();
    for origin in [
        "https://untrusted.example".to_owned(),
        "null".to_owned(),
        "http://127.0.0.1:1".to_owned(),
        "http://localhost:1".to_owned(),
    ] {
        let response = get_headers(port, "/health", &[("Origin", &origin)]);
        assert_eq!(response.status, 403, "origin {origin}");
        assert!(
            response.header("access-control-allow-origin").is_none(),
            "a rejected origin must not receive CORS permission"
        );
        assert_security_headers(&response);
    }

    // A sandboxed/file origin cannot use a private-network preflight to read
    // the personal bridge either.
    let opaque = format!(
        "OPTIONS /durability HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: null\r\nAccess-Control-Request-Private-Network: true\r\nAccess-Control-Request-Method: GET\r\n\r\n"
    );
    let response = raw_request(port, opaque.as_bytes()).unwrap();
    assert_eq!(response.status, 403);
    assert!(response.header("access-control-allow-origin").is_none());
}

#[test]
fn the_paired_origins_and_preflight_are_allowed() {
    let fixture = fixture();
    let port = fixture.bridge.port();
    for origin in [
        format!("http://127.0.0.1:{port}"),
        format!("http://localhost:{port}"),
    ] {
        let response = get_headers(port, "/health", &[("Origin", &origin)]);
        assert_eq!(response.status, 200);
        assert_eq!(
            response.header("access-control-allow-origin"),
            Some(origin.as_str())
        );
        assert_eq!(response.header("vary"), Some("Origin"));
        assert_eq!(
            response.header("access-control-allow-private-network"),
            Some("true")
        );
    }

    let origin = format!("http://127.0.0.1:{port}");
    let request =
        format!("OPTIONS /health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: {origin}\r\n\r\n");
    let response = raw_request(port, request.as_bytes()).unwrap();
    assert_eq!(response.status, 204);
    assert_eq!(
        response.header("access-control-allow-origin"),
        Some(origin.as_str())
    );
    assert_security_headers(&response);
    assert_eq!(
        response.header("access-control-allow-methods"),
        Some("GET, POST, OPTIONS")
    );
    assert_eq!(
        response.header("access-control-allow-headers"),
        Some("Content-Type")
    );

    // The shipped planner uses the wildcard preflight target on some browsers.
    let wildcard =
        format!("OPTIONS * HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: {origin}\r\n\r\n");
    let response = raw_request(port, wildcard.as_bytes()).unwrap();
    assert_eq!(response.status, 204);
    assert_eq!(
        response.header("access-control-allow-origin"),
        Some(origin.as_str())
    );
    assert_security_headers(&response);
}

#[test]
fn rebinding_hosts_and_cross_site_fetches_are_rejected() {
    let fixture = fixture();
    let port = fixture.bridge.port();
    let rebinding = "GET /health HTTP/1.1\r\nHost: attacker.example\r\n\r\n";
    assert_eq!(raw_request(port, rebinding.as_bytes()).unwrap().status, 403);

    let duplicate =
        format!("GET /health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nHost: 127.0.0.1:{port}\r\n\r\n");
    assert_eq!(raw_request(port, duplicate.as_bytes()).unwrap().status, 403);

    let cross_site = get_headers(port, "/health", &[("Sec-Fetch-Site", "cross-site")]);
    assert_eq!(cross_site.status, 403);
    let same_origin = get_headers(port, "/health", &[("Sec-Fetch-Site", "same-origin")]);
    assert_eq!(same_origin.status, 200);
}

#[test]
fn ambiguous_and_oversized_post_framing_is_refused() {
    let fixture = fixture();
    let port = fixture.bridge.port();

    let oversized = format!(
        "POST /ack HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: 4097\r\n\r\n"
    );
    assert_eq!(raw_request(port, oversized.as_bytes()).unwrap().status, 400);

    let duplicate = format!(
        "POST /ack HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: 2\r\nContent-Length: 2\r\n\r\n{{}}"
    );
    assert_eq!(raw_request(port, duplicate.as_bytes()).unwrap().status, 400);

    let chunked = format!(
        "POST /ack HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: 2\r\nTransfer-Encoding: chunked\r\n\r\n{{}}"
    );
    assert_eq!(raw_request(port, chunked.as_bytes()).unwrap().status, 400);

    let encoded = format!(
        "POST /ack HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: 2\r\nContent-Encoding: gzip\r\n\r\n{{}}"
    );
    assert_eq!(raw_request(port, encoded.as_bytes()).unwrap().status, 400);

    let wrong_type = format!(
        "POST /ack HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: text/plain\r\nContent-Length: 2\r\n\r\n{{}}"
    );
    assert_eq!(
        raw_request(port, wrong_type.as_bytes()).unwrap().status,
        415
    );

    let unknown = post_json(port, "/nope", json!({}));
    assert_eq!(unknown.status, 404);

    let foreign_ack = format!(
        "POST /ack HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: https://untrusted.example\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{{}}"
    );
    assert_eq!(
        raw_request(port, foreign_ack.as_bytes()).unwrap().status,
        403
    );
}

#[test]
fn nonfinite_and_deep_json_return_a_controlled_error() {
    let fixture = fixture();
    let port = fixture.bridge.port();
    let mut request = format!(
        "POST /ack HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: 14\r\n\r\n"
    )
    .into_bytes();
    request.extend_from_slice(b"{\"signal\":NaN}");
    assert_eq!(raw_request(port, &request).unwrap().status, 400);

    let mut deep = vec![b'['; 1200];
    deep.push(b'0');
    deep.extend(std::iter::repeat_n(b']', 1200));
    assert_eq!(post_raw(port, "/ack", &deep).status, 400);
}

fn post_raw(port: u16, path: &str, body: &[u8]) -> Response {
    let mut request = format!(
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        body.len()
    )
    .into_bytes();
    request.extend_from_slice(body);
    raw_request(port, &request).unwrap()
}

#[test]
fn a_slow_body_times_out_and_the_server_recovers() {
    let fixture = fixture();
    let port = fixture.bridge.port();
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(7)))
        .unwrap();
    let request = format!(
        "POST /ack HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: 20\r\n\r\n{{"
    );
    stream.write_all(request.as_bytes()).unwrap();
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes).unwrap();
    let response = parse_response(&bytes);
    assert_eq!(response.status, 408);
    assert_security_headers(&response);

    let health = get(port, "/health");
    assert_eq!(health.status, 200);
    assert_eq!(health.json()["ok"], json!(true));
}

#[test]
fn the_eight_worker_limit_rejects_excess_and_recovers() {
    let fixture = fixture();
    let port = fixture.bridge.port();
    let mut holds = Vec::new();
    for _ in 0..vision_bridge::MAX_WORKERS {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        write!(
            stream,
            "GET /health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Hold: 1\r\n"
        )
        .unwrap();
        holds.push(stream);
    }

    let deadline = Instant::now() + Duration::from_secs(2);
    while fixture.bridge.active_connections() < vision_bridge::MAX_WORKERS
        && Instant::now() < deadline
    {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        fixture.bridge.active_connections(),
        vision_bridge::MAX_WORKERS,
        "all eight request workers must be held before testing the limit"
    );

    let ninth = format!("GET /health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n");
    match raw_request(port, ninth.as_bytes()) {
        Ok(response) => assert_eq!(response.status, 503),
        Err(_) => {
            // Windows can reset an unread excess request; either an explicit
            // 503 or a closed connection is a bounded refusal.
        }
    }

    drop(holds);
    let deadline = Instant::now() + Duration::from_secs(6);
    while fixture.bridge.active_connections() > 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    let health = get(port, "/health");
    assert_eq!(health.status, 200);
}

#[test]
fn acknowledgments_match_the_instance_and_signal_rules() {
    let fixture = fixture();
    let port = fixture.bridge.port();
    let reading = fixture
        .bridge
        .publish_reading(Reading::new(270, 3000, 1.0))
        .unwrap();
    let signal = reading["signal"].as_u64().unwrap();
    let instance = fixture.bridge.instance_id().to_owned();

    let accepted = post_json(
        port,
        "/ack",
        json!({"instance_id": instance, "signal": signal}),
    );
    assert_eq!(accepted.status, 200);
    assert_eq!(accepted.json()["acknowledged_signal"], json!(signal));
    let health = get(port, "/health").json();
    assert_eq!(health["last_ack_signal"], json!(signal));
    assert!(health["last_ack_at"].as_f64().unwrap() > 0.0);

    let foreign = post_json(
        port,
        "/ack",
        json!({"instance_id": "different", "signal": signal}),
    );
    assert_eq!(foreign.status, 409);
    let future = post_json(
        port,
        "/ack",
        json!({"instance_id": instance, "signal": signal + 1}),
    );
    assert_eq!(future.status, 409);
    let zero = post_json(port, "/ack", json!({"instance_id": instance, "signal": 0}));
    assert_eq!(zero.status, 409);

    let numeric_string = post_json(
        port,
        "/ack",
        json!({"instance_id": instance, "signal": signal.to_string()}),
    );
    assert_eq!(numeric_string.status, 200);
}

#[test]
fn show_requires_the_current_instance() {
    let fixture = fixture();
    let port = fixture.bridge.port();
    let instance = fixture.bridge.instance_id().to_owned();
    let shown = post_json(port, "/show", json!({"instance_id": instance}));
    assert_eq!(shown.status, 200);
    assert!(fixture.bridge.take_show_request());
    assert!(!fixture.bridge.take_show_request());

    let foreign = post_json(port, "/show", json!({"instance_id": "different"}));
    assert_eq!(foreign.status, 409);
}

#[test]
fn planner_fairy_and_unknown_routes_are_served_locally() {
    let fixture = fixture();
    let port = fixture.bridge.port();
    for path in ["/", "/planner"] {
        let response = get(port, path);
        assert_eq!(response.status, 200);
        assert!(
            response
                .header("content-type")
                .unwrap()
                .starts_with("text/html")
        );
        assert!(String::from_utf8_lossy(&response.body).contains("function pollBridge()"));
        assert_security_headers(&response);
    }

    let fairy = get(port, "/fairy");
    assert_eq!(fairy.status, 200);
    assert!(String::from_utf8_lossy(&fairy.body).contains("FairyCodex V36.1"));

    let icon = get(port, "/favicon.ico");
    assert_eq!(icon.status, 204);
    assert!(icon.body.is_empty());

    let unknown = get(port, "/nope");
    assert_eq!(unknown.status, 404);
    assert_security_headers(&unknown);
}

#[test]
fn a_missing_planner_is_reported_without_stopping_health() {
    let temp = tempfile::tempdir().unwrap();
    let planner = temp.path().join("missing.html");
    let bridge = start_bridge(&planner, vec![0]);
    let port = bridge.port();
    let health = get(port, "/health").json();
    assert_eq!(health["planner_exists"], json!(false));
    assert_eq!(get(port, "/planner").status, 404);
    assert_eq!(get(port, "/fairy").status, 404);
}

#[test]
fn python_only_routes_name_their_dependency_and_keep_the_perimeter() {
    let fixture = fixture();
    let port = fixture.bridge.port();
    let prices = get(port, "/prices");
    assert_eq!(prices.status, 501);
    assert_eq!(prices.json()["python_dependency"], json!("price_book"));
    assert_eq!(prices.json()["rust_status"], json!("not_ported"));
    assert_security_headers(&prices);

    let foreign = get_headers(port, "/prices", &[("Origin", "https://untrusted.example")]);
    assert_eq!(foreign.status, 403);

    let stream = get(port, "/stream");
    assert_eq!(stream.status, 501);
    assert_eq!(stream.json()["python_dependency"], json!("live_grind"));

    let model = post_json(
        port,
        "/craft-model",
        json!({"recipe_id": "x", "region": "NA"}),
    );
    assert_eq!(model.status, 501);
    assert_eq!(model.json()["python_dependency"], json!("craft_economy"));

    let gear = post_json(port, "/gear/builds", json!({}));
    assert_eq!(gear.status, 501);
    assert_eq!(gear.json()["python_dependency"], json!("gear_store"));

    let panel = post_json(port, "/craft-panel-result", json!({}));
    assert_eq!(panel.status, 501);
    assert_eq!(
        panel.json()["python_dependency"],
        json!("craft_panel_contract")
    );
}

#[test]
fn read_only_snapshots_are_filtered_and_not_writable() {
    let fixture = fixture();
    let port = fixture.bridge.port();

    let mut tool = Map::new();
    tool.insert("stage".to_owned(), json!("found"));
    tool.insert("tools".to_owned(), json!([{"id": "a", "current": 95}]));
    tool.insert("screenshot".to_owned(), json!("excluded"));
    fixture.bridge.update_tool_status(&tool).unwrap();
    let view = get(port, "/tool-reader").json();
    assert_eq!(view["tools"][0]["current"], json!(95));
    assert!(view.get("screenshot").is_none());
    assert_eq!(
        get_headers(
            port,
            "/tool-reader",
            &[("Origin", "https://untrusted.example")]
        )
        .status,
        403
    );
    assert_eq!(post_json(port, "/tool-reader", json!({})).status, 404);

    let mut guild = Map::new();
    guild.insert("current".to_owned(), json!(184));
    guild.insert("target".to_owned(), json!(600));
    guild.insert("available".to_owned(), json!(true));
    guild.insert("image".to_owned(), json!("excluded"));
    fixture.bridge.update_guild_status(&guild).unwrap();
    let view = get(port, "/guild-quest").json();
    assert_eq!(view["current"], json!(184));
    assert!(view.get("image").is_none());

    fixture
        .bridge
        .set_cp_reading(json!({"stage": "accepted", "requestId": "cp-1"}))
        .unwrap();
    assert_eq!(get(port, "/cp-reading").json()["requestId"], json!("cp-1"));
    fixture
        .bridge
        .set_cp_plan(json!({"routes": [], "target": 1200}))
        .unwrap();
    assert_eq!(get(port, "/cp-plan").json()["plan"]["target"], json!(1200));

    fixture
        .bridge
        .set_inventory_snapshot(json!({"items": [{"name": "Cron Stone", "count": 2}]}))
        .unwrap();
    let inventory = get(port, "/durability").json();
    assert_eq!(
        inventory["inventory_snapshot"]["items"][0]["name"],
        json!("Cron Stone")
    );
}

#[test]
fn every_python_only_route_answers_501_with_its_dependency() {
    let fixture = fixture();
    let port = fixture.bridge.port();
    for spec in vision_bridge::route_specs() {
        let Some(dependency) = spec.python_dependency else {
            continue;
        };
        let response = match spec.method {
            "GET" => get(port, spec.path),
            "POST" => post_json(port, spec.path, json!({})),
            other => panic!("unexpected route method {other}"),
        };
        assert_eq!(
            response.status, 501,
            "{} {} must name its Python dependency",
            spec.method, spec.path
        );
        assert_eq!(
            response.json()["python_dependency"],
            json!(dependency),
            "{} {}",
            spec.method,
            spec.path
        );
        assert_eq!(response.json()["rust_status"], json!("not_ported"));
    }
}

#[test]
fn every_served_route_has_a_handler() {
    let fixture = fixture();
    let port = fixture.bridge.port();
    for spec in vision_bridge::route_specs()
        .iter()
        .filter(|spec| spec.is_ported())
    {
        match spec.method {
            "GET" if spec.path == "/craft-panel-events" => {
                let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(7)))
                    .unwrap();
                let request = format!(
                    "GET /craft-panel-events HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAccept: text/event-stream\r\n\r\n"
                );
                stream.write_all(request.as_bytes()).unwrap();
                let head = read_event(&mut stream);
                assert!(
                    head.starts_with("HTTP/1.1 200 OK"),
                    "/craft-panel-events must stay a live stream"
                );
            }
            "GET" => {
                let expected = match spec.path {
                    "/favicon.ico" => 204,
                    "/stream-state" => 403,
                    _ => 200,
                };
                let response = get(port, spec.path);
                assert_eq!(
                    response.status, expected,
                    "GET {} must reach its handler",
                    spec.path
                );
            }
            "POST" => {
                let response = post_json(port, spec.path, json!({}));
                assert_eq!(
                    response.status, 400,
                    "POST {} must reach its handler",
                    spec.path
                );
            }
            other => panic!("unexpected route method {other}"),
        }
    }
}

#[test]
fn stream_state_is_opt_in() {
    let fixture = fixture();
    let port = fixture.bridge.port();
    assert_eq!(get(port, "/stream-state").status, 403);
    fixture
        .bridge
        .set_stream(true, json!({"enabled": true, "viewers": 0}))
        .unwrap();
    let response = get(port, "/stream-state");
    assert_eq!(response.status, 200);
    assert_eq!(response.json()["enabled"], json!(true));
}

#[test]
fn craft_panel_events_send_the_initial_and_changed_request() {
    let fixture = fixture();
    let port = fixture.bridge.port();
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(7)))
        .unwrap();
    let request = format!(
        "GET /craft-panel-events HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAccept: text/event-stream\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).unwrap();

    let first = read_event(&mut stream);
    let (head, body) = first
        .split_once("\r\n\r\n")
        .expect("SSE response headers and first event");
    assert!(head.starts_with("HTTP/1.1 200 OK"));
    assert!(
        head.to_ascii_lowercase()
            .contains("content-type: text/event-stream")
    );
    assert!(
        head.to_ascii_lowercase()
            .contains("content-security-policy:")
    );
    assert!(body.starts_with("data: {"));
    let event: Value = serde_json::from_str(body.trim().trim_start_matches("data: ")).unwrap();
    assert_eq!(event["instance_id"], json!(fixture.bridge.instance_id()));
    assert_eq!(event["craft_panel_request"], Value::Null);

    fixture
        .bridge
        .set_craft_panel_request(Some(json!({"id": "request-1", "recipe": "test"})))
        .unwrap();
    let second = read_event(&mut stream);
    assert!(
        second.contains("\"id\":\"request-1\""),
        "changed request must be streamed: {second}"
    );
}

#[test]
fn a_new_craft_stream_takes_over_and_closes_the_old_one() {
    let fixture = fixture();
    let port = fixture.bridge.port();
    let mut first = TcpStream::connect(("127.0.0.1", port)).unwrap();
    first
        .set_read_timeout(Some(Duration::from_secs(7)))
        .unwrap();
    let request = format!(
        "GET /craft-panel-events HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAccept: text/event-stream\r\n\r\n"
    );
    first.write_all(request.as_bytes()).unwrap();
    assert!(read_event(&mut first).starts_with("HTTP/1.1 200 OK"));

    let mut second = TcpStream::connect(("127.0.0.1", port)).unwrap();
    second
        .set_read_timeout(Some(Duration::from_secs(7)))
        .unwrap();
    second.write_all(request.as_bytes()).unwrap();
    assert!(read_event(&mut second).starts_with("HTTP/1.1 200 OK"));

    first
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut byte = [0u8; 1];
    match first.read(&mut byte) {
        Ok(0) => {}
        Err(error)
            if matches!(
                error.kind(),
                ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted | ErrorKind::BrokenPipe
            ) => {}
        other => panic!("the replaced stream must close, got {other:?}"),
    }

    fixture
        .bridge
        .set_craft_panel_request(Some(json!({"id": "after-takeover"})))
        .unwrap();
    let event = read_event(&mut second);
    assert!(
        event.contains("after-takeover"),
        "the newest stream must keep receiving: {event}"
    );
}

fn read_event(stream: &mut TcpStream) -> String {
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 4096];
    let deadline = Instant::now() + Duration::from_secs(7);
    while Instant::now() < deadline {
        let read = stream.read(&mut chunk).unwrap();
        if read == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..read]);
        if bytes.windows(2).any(|window| window == b"\n\n") {
            break;
        }
    }
    String::from_utf8(bytes).unwrap()
}

#[test]
fn a_busy_preferred_port_falls_back_and_is_reusable() {
    let temp = tempfile::tempdir().unwrap();
    let planner = temp.path().join("planner.html");
    std::fs::write(&planner, "planner").unwrap();

    let probe = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let preferred = probe.local_addr().unwrap().port();
    drop(probe);

    let first = start_bridge(&planner, vec![preferred]);
    assert_eq!(first.port(), preferred);
    let second = start_bridge(&planner, vec![preferred, 0]);
    assert_ne!(second.port(), preferred, "a busy port must not be shared");
    first.shutdown();
    second.shutdown();

    let third = start_bridge(&planner, vec![preferred]);
    assert_eq!(
        third.port(),
        preferred,
        "the released port must be reusable"
    );
}

#[test]
fn health_profile_id_is_the_stable_path_fingerprint() {
    let temp = tempfile::tempdir().unwrap();
    let planner = temp.path().join("planner.html");
    std::fs::write(&planner, "planner").unwrap();
    let expected = profile_id(&temp.path().join("profile"));
    let mut config = BridgeConfig::new(&planner);
    config.ports = vec![0];
    config.profile_id = expected.clone();
    let bridge = Bridge::start(config).unwrap();
    let health = get(bridge.port(), "/health").json();
    assert_eq!(health["profile_id"], json!(expected));
    assert_eq!(expected.len(), 20);
    assert!(!health.to_string().contains(temp.path().to_str().unwrap()));
}
