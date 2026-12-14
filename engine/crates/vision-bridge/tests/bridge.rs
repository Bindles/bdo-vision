//! Real-loopback HTTP tests for the shipped bridge contract.
//!
//! These are the Rust ports of `tests/test_bridge.py` and
//! `tests/test_bridge_security.py`, plus the P2 additions: `/durability`
//! revision slimming, the native reader queue/jobs, and SSE.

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
    root: std::path::PathBuf,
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
    std::fs::File::create(planner.with_file_name("loot-history.sqlite3")).unwrap();
    let bridge = start_bridge(&planner, vec![0]);
    Fixture {
        _temp: temp,
        root: planner.parent().unwrap().to_path_buf(),
        bridge,
    }
}

fn start_bridge(planner: &Path, ports: Vec<u16>) -> Bridge {
    let mut config = BridgeConfig::new(planner);
    config.ports = ports;
    config.profile_id = "test-profile".to_owned();
    config.profile = planner.parent().map(Path::to_path_buf);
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
    assert_eq!(get(port, "/app").status, 200);
    assert_eq!(get(port, "/app-state").json()["fairy"], json!(false));
}

#[test]
fn control_center_serves_its_assets_and_local_state_without_paths() {
    let fixture = fixture();
    let port = fixture.bridge.port();
    let db = rusqlite::Connection::open(fixture.root.join("loot-history.sqlite3")).unwrap();
    db.execute_batch(
        "CREATE TABLE loot (id INTEGER PRIMARY KEY, recorded_at TEXT NOT NULL, session TEXT NOT NULL, item TEXT NOT NULL, quantity INTEGER NOT NULL, source TEXT NOT NULL, kind TEXT NOT NULL);
         INSERT INTO loot VALUES (1,'2026-12-08T20:10:00+00:00','live','Ancient Spirit Dust',12,'OCR','Drop');",
    )
    .unwrap();

    let page = get(port, "/app");
    assert_eq!(page.status, 200);
    assert!(
        page.header("content-type")
            .unwrap()
            .starts_with("text/html")
    );
    let html = String::from_utf8_lossy(&page.body);
    assert!(html.contains("BDO <strong>VISION</strong>"));
    assert!(html.contains("src=\"/app.js\""));
    assert_security_headers(&page);

    let css = get(port, "/app.css");
    assert_eq!(css.status, 200);
    assert!(css.header("content-type").unwrap().starts_with("text/css"));
    assert!(String::from_utf8_lossy(&css.body).contains("--gold"));

    let js = get(port, "/app.js");
    assert_eq!(js.status, 200);
    assert!(
        js.header("content-type")
            .unwrap()
            .starts_with("text/javascript")
    );
    assert!(String::from_utf8_lossy(&js.body).contains("/app-state"));

    let state = get(port, "/app-state");
    assert_eq!(state.status, 200);
    assert_security_headers(&state);
    let value = state.json();
    assert_eq!(value["bridge"]["ok"], json!(true));
    assert_eq!(value["bridge"]["profile_id"], json!("test-profile"));
    assert_eq!(value["planner"], json!(true));
    assert_eq!(value["fairy"], json!(true));
    assert!(value["bridge"].get("pid").is_none());
    assert!(value["bridge"].get("profile").is_none());
    assert!(value.get("durability").is_none());
    assert!(!String::from_utf8_lossy(&state.body).contains(&fixture.root.display().to_string()));
    assert!(value["tool_reader"].is_object());
    assert_eq!(value["loot"]["available"], json!(true));
    assert_eq!(value["loot"]["count"], json!(1));
    assert_eq!(
        value["loot"]["recent"][0]["item"],
        json!("Ancient Spirit Dust")
    );
    assert!(value["loot"]["recent"][0].get("session").is_none());
}

#[test]
fn an_unreadable_ledger_is_reported_as_unavailable_not_zero() {
    let temp = tempfile::tempdir().unwrap();
    let planner = temp.path().join("bdo-market-intelligence.html");
    std::fs::write(&planner, "planner").unwrap();
    // The fixture opens successfully but has no loot table: it must not become
    // a truthful-looking zero-row history.
    std::fs::File::create(temp.path().join("loot-history.sqlite3")).unwrap();
    let bridge = start_bridge(&planner, vec![0]);
    let state = get(bridge.port(), "/app-state").json();
    assert_eq!(state["loot"]["available"], json!(false));
    assert_eq!(state["loot"]["count"], json!(null));
    assert_eq!(state["loot"]["recent"], json!([]));
}

#[test]
fn p3_routes_serve_the_profile_without_network_guesses() {
    let fixture = fixture();
    let port = fixture.bridge.port();
    let prices = get(port, "/prices");
    assert_eq!(prices.status, 200);
    assert_eq!(prices.json()["prices"], json!({}));
    assert_security_headers(&prices);
    let db = rusqlite::Connection::open(fixture.root.join("loot-history.sqlite3")).unwrap();
    let tables: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE name='market_quotes'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(tables, 0, "a read must not create the price schema");

    let foreign = get_headers(port, "/prices", &[("Origin", "https://untrusted.example")]);
    assert_eq!(foreign.status, 403);

    let stream = get(port, "/stream");
    assert_eq!(stream.status, 200);
    assert!(
        stream
            .header("content-type")
            .is_some_and(|value| value.starts_with("text/html"))
    );
    let stream_body = String::from_utf8_lossy(&stream.body);
    assert!(stream_body.contains("textContent"));
    assert!(!stream_body.contains("<!-- stream-overlay.js -->"));
    assert!(stream_body.contains("BDO VISION · LIVE"));
    assert_security_headers(&stream);

    let model = post_json(
        port,
        "/craft-model",
        json!({"recipe_id": "x", "region": "NA"}),
    );
    assert_eq!(model.status, 409);
    let model = post_json(
        port,
        "/craft-model",
        json!({"instance_id": fixture.bridge.instance_id(), "recipe_id": "x", "region": "NA"}),
    );
    assert_eq!(model.status, 400);
    assert_eq!(model.json()["error"], json!("Invalid price model"));

    let gear = post_json(port, "/gear/builds", json!({}));
    assert_eq!(gear.status, 400);
    assert_eq!(gear.json()["error"], json!("Invalid gear backup"));

    let panel = post_json(port, "/craft-panel-result", json!({}));
    assert_eq!(panel.status, 409);

    let quotes = post_json(port, "/craft-quotes", json!({"region": "NA", "ids": [1]}));
    assert_eq!(quotes.status, 503);
    assert_eq!(
        quotes.json()["error"],
        json!("Market lookup unavailable; cached values retained")
    );
}

#[test]
fn capture_is_locked_before_the_listener_starts() {
    let temp = tempfile::tempdir().unwrap();
    let planner = temp.path().join("planner.html");
    std::fs::write(&planner, "planner").unwrap();
    let profile = temp.path().join("profile");
    std::fs::create_dir_all(&profile).unwrap();

    let held = vision_store::ProfileLock::acquire(&profile).unwrap();
    let mut config = BridgeConfig::new(&planner);
    config.ports = vec![0];
    let refused = Bridge::start_with_capture(config, Some(&profile));
    assert!(
        matches!(refused, Err(vision_bridge::BridgeError::Capture(_))),
        "a busy capture profile must stop the bridge before it listens"
    );
    drop(held);

    let mut config = BridgeConfig::new(&planner);
    config.ports = vec![0];
    let bridge = Bridge::start_with_capture(config, Some(&profile)).unwrap();
    assert!(bridge.owns_capture());
    assert!(matches!(
        vision_store::ProfileLock::acquire(&profile),
        Err(vision_store::StoreError::AlreadyRunning(_))
    ));
}

#[test]
fn a_capture_owner_keeps_its_own_domain_writes_available() {
    let temp = tempfile::tempdir().unwrap();
    let planner = temp.path().join("planner.html");
    std::fs::write(&planner, "planner").unwrap();
    std::fs::File::create(temp.path().join("loot-history.sqlite3")).unwrap();
    let mut config = BridgeConfig::new(&planner);
    config.ports = vec![0];
    config.profile = Some(temp.path().to_path_buf());
    let bridge = Bridge::start_with_capture(config, Some(temp.path())).unwrap();
    assert!(bridge.owns_capture());
    assert!(matches!(
        vision_store::ProfileLock::acquire(temp.path()),
        Err(vision_store::StoreError::AlreadyRunning(_))
    ));

    // This bridge already owns the profile for its tool reader. A domain write
    // must not try to take the same lock a second time and refuse itself.
    let body = json!({
        "items": [{"id": 7003, "name": "Potato", "price": 2000, "category": 1}],
        "region": "NA"
    });
    let saved = post_json(bridge.port(), "/market-prices", body);
    assert_eq!(saved.status, 200, "{}", saved.json());
}

#[test]
fn a_capture_profile_must_match_the_bridge_profile() {
    let temp = tempfile::tempdir().unwrap();
    let planner = temp.path().join("planner.html");
    std::fs::write(&planner, "planner").unwrap();
    let first = temp.path().join("first");
    let second = temp.path().join("second");
    std::fs::create_dir_all(&first).unwrap();
    std::fs::create_dir_all(&second).unwrap();
    let mut config = BridgeConfig::new(&planner);
    config.ports = vec![0];
    config.profile = Some(first);
    let refused = Bridge::start_with_capture(config, Some(&second));
    assert!(matches!(
        refused,
        Err(vision_bridge::BridgeError::Config(message)) if message.contains("capture profile")
    ));
}

#[test]
fn writes_refuse_a_profile_held_by_another_process() {
    let fixture = fixture();
    let port = fixture.bridge.port();
    let lock = vision_store::ProfileLock::acquire(&fixture.root).unwrap();
    let body = json!({
        "items": [{"id": 7003, "name": "Potato", "price": 2000, "category": 1}],
        "region": "NA"
    });
    let refused = post_json(port, "/market-prices", body.clone());
    assert_eq!(refused.status, 503);
    assert_eq!(
        refused.json()["error"],
        json!("Profile is in use by another app; retry when it closes")
    );
    drop(lock);
    assert_eq!(post_json(port, "/market-prices", body).status, 200);
}

#[test]
fn p3_price_activity_craft_workerman_and_gear_round_trip() {
    let fixture = fixture();
    let port = fixture.bridge.port();
    let quotes = json!([
        {"id": 7003, "name": "Potato", "price": 2000, "category": 1},
        {"id": 9701, "name": "Clear Liquid Reagent", "price": 12000, "category": 2},
        {"id": 9501, "name": "Milk", "price": 10000, "category": 1},
        {"id": 9001, "name": "Stonetail Fodder", "price": 4000000, "category": 4},
        {"id": 7011, "name": "Special Wheat", "price": 5000, "category": 1}
    ]);
    let saved = post_json(
        port,
        "/market-prices",
        json!({"items": quotes, "region": "NA"}),
    );
    assert_eq!(saved.status, 200);
    assert_eq!(saved.json()["quotes_received"], json!(5));
    let prices = get(port, "/prices").json();
    assert_eq!(prices["prices"]["Potato"]["item_id"], json!(7003));
    assert_eq!(prices["prices"]["Potato"]["unit_price"], json!(2000));

    let db = rusqlite::Connection::open(fixture.root.join("loot-history.sqlite3")).unwrap();
    db.execute_batch(
        "CREATE TABLE loot (id INTEGER PRIMARY KEY, recorded_at TEXT NOT NULL, item TEXT NOT NULL, quantity INTEGER NOT NULL, source TEXT NOT NULL, session TEXT NOT NULL, kind TEXT NOT NULL);
         CREATE TABLE insight_sessions (id TEXT PRIMARY KEY, created_at REAL NOT NULL, active_seconds REAL NOT NULL, label TEXT NOT NULL DEFAULT '', activity TEXT NOT NULL DEFAULT 'Other', recipe TEXT NOT NULL DEFAULT '', targets TEXT NOT NULL DEFAULT '[]', ended_at REAL, price_snapshot TEXT NOT NULL DEFAULT '{}');
         CREATE TABLE insight_members (session TEXT NOT NULL, loot_id INTEGER NOT NULL, PRIMARY KEY(session,loot_id));
         CREATE TABLE grind_details (session TEXT PRIMARY KEY, spot TEXT NOT NULL, goal INTEGER NOT NULL);
         INSERT INTO loot VALUES (1,'2026-12-07T00:00:00+00:00','Potato',3,'Grind','s1','Drop');
         INSERT INTO loot VALUES (2,'2026-12-07T00:00:10+00:00','Clear Liquid Reagent',2,'Craft','s1','Crafted');",
    )
    .unwrap();
    drop(db);
    let mut reading = Reading::new(1000, 3000, 1.0);
    reading.crafting_loot = Some(json!({"history_id": "h1", "summary_revision": "r1"}));
    fixture.bridge.publish_reading(reading).unwrap();
    let wrong = get(port, "/timer-earnings?history=old");
    assert_eq!(wrong.status, 409);
    let timer = get(port, "/timer-earnings?history=h1&region=NA");
    assert_eq!(timer.status, 200);
    assert_eq!(timer.json()["history_id"], json!("h1"));
    assert_eq!(timer.json()["event_count"], json!(2));
    assert_eq!(timer.json()["market_silver"], json!(30000));
    assert_eq!(get(port, "/grind-session?id=missing").status, 404);

    let recipe = "recipe:568:b720f3c10d63";
    let model = post_json(
        port,
        "/craft-model",
        json!({"instance_id": fixture.bridge.instance_id(), "recipe_id": recipe, "yield": 1, "retention": 84.5, "extra": 0}),
    );
    assert_eq!(model.status, 200);
    assert_eq!(model.json()["model"]["recipe_id"], json!(recipe));

    let request_id = fixture
        .bridge
        .request_craft_panel(json!({"recipe": recipe}).as_object().unwrap())
        .unwrap();
    assert!(fixture.bridge.craft_panel_result().is_none());
    let bad_panel = post_json(
        port,
        "/craft-panel-result",
        json!({"instance_id": fixture.bridge.instance_id(), "id": request_id, "result": {"recipe": "wrong"}}),
    );
    assert_eq!(bad_panel.status, 400);
    let panel = post_json(
        port,
        "/craft-panel-result",
        json!({"instance_id": fixture.bridge.instance_id(), "id": request_id, "result": {
            "recipe": recipe, "batches": 1, "maxCrafts": 2, "seconds": 10, "output": 1,
            "gross": null, "profit": null, "perHour": null, "peak": 0, "rows": [], "fits": true
        }}),
    );
    assert_eq!(panel.status, 200, "{}", panel.json());
    let packet = fixture
        .bridge
        .craft_panel_result()
        .expect("validated packet");
    assert_eq!(packet["id"], json!(request_id));
    assert_eq!(packet["result"]["recipe"], json!(recipe));
    assert!(packet["at"].as_f64().is_some_and(|at| at > 0.0));

    let backup = json!({"version": 1, "builds": [{"id": "a", "name": "A", "current": {"helmet": {"id": 11013, "name": "Giath's Helmet", "enhance": 5}}, "target": {}}]});
    assert_eq!(post_json(port, "/gear/builds", backup.clone()).status, 200);
    assert_eq!(post_json(port, "/gear/builds", backup.clone()).status, 200);
    let loaded = get(port, "/gear/builds");
    assert_eq!(loaded.status, 200);
    assert_eq!(loaded.json()["data"]["builds"][0]["name"], json!("A"));
    assert!(fixture.root.join("gear-builds.previous.json").is_file());
    assert_eq!(get(port, "/gear/extras").json()["items"], json!([]));

    std::fs::write(
        fixture.root.join("workerman-reference.json"),
        json!({
            "schema": 1,
            "source": "test",
            "revision": "a".repeat(40),
            "fetchedAt": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64(),
            "jobs": [{"id": "131", "name": "Farm", "connectionCp": 2, "distance": 180, "workload": 200, "outputs": [{"id": "7003", "name": "Potato", "quantity": 16.5, "giant": 27.2}]}]
        })
        .to_string(),
    )
    .unwrap();
    let modeled = post_json(
        port,
        "/workerman",
        json!({"action": "model", "node": "131", "state": {"cp": 490, "percent": 19.26, "target": 492, "counts": {}}, "assumptions": {}}),
    );
    assert_eq!(modeled.status, 200, "{}", modeled.json());
    assert_eq!(modeled.json()["job"]["id"], json!("131"));
    assert_eq!(modeled.json()["outputs"][0]["quote"]["price"], json!(2000));

    let names = post_json(
        port,
        "/craft-quotes",
        json!({"region": "NA", "names": ["Potato"]}),
    );
    assert_eq!(names.status, 200);
    assert_eq!(names.json()["items"][0]["price"], json!(2000));
    let ids = post_json(
        port,
        "/craft-quotes",
        json!({"region": "NA", "ids": [7003]}),
    );
    assert_eq!(ids.status, 200, "{}", ids.json());
    assert_eq!(ids.json()["items"][0]["price"], json!(2000));
    let market = post_json(port, "/craft-market", json!({"region": "NA"}));
    assert_eq!(market.status, 200, "{}", market.json());
    let ids: Vec<i64> = market.json()["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|item| item["id"].as_i64())
        .collect();
    assert!(ids.contains(&7003) && ids.contains(&7011), "{ids:?}");
    assert_eq!(market.json()["complete"], json!(false));
    assert!(
        market.json()["missing"]
            .as_array()
            .is_some_and(|missing| missing.len() > 1)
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
fn big_drops_route_reads_a_disposable_profile() {
    let owned = fixture();
    let port = owned.bridge.port();
    let ledger = owned.root.join("loot-history.sqlite3");
    let db = rusqlite::Connection::open(&ledger).unwrap();
    db.execute_batch(
        "CREATE TABLE loot (id INTEGER PRIMARY KEY, recorded_at TEXT NOT NULL, item TEXT NOT NULL, quantity INTEGER NOT NULL, source TEXT NOT NULL, session TEXT NOT NULL, kind TEXT NOT NULL);
         CREATE TABLE big_drop_moments (loot_id INTEGER PRIMARY KEY, session_id TEXT, observed_seconds REAL);
         CREATE TABLE market_quotes (region TEXT NOT NULL, item TEXT NOT NULL, unit_price INTEGER NOT NULL, updated_at TEXT NOT NULL, PRIMARY KEY(region,item));
         CREATE TABLE market_context (id INTEGER PRIMARY KEY CHECK(id=1), region TEXT NOT NULL);
         CREATE TABLE market_items (region TEXT NOT NULL, id INTEGER NOT NULL, name TEXT NOT NULL, category INTEGER, PRIMARY KEY(region,id));
         CREATE TABLE market_quote_details (region TEXT NOT NULL, id INTEGER NOT NULL, payload TEXT NOT NULL, PRIMARY KEY(region,id));
         CREATE TABLE vendor_quotes (id INTEGER PRIMARY KEY,name TEXT NOT NULL,unit_price INTEGER NOT NULL,updated_at TEXT NOT NULL,source_url TEXT NOT NULL);
         CREATE TABLE vendor_checks (id INTEGER PRIMARY KEY,checked_at REAL NOT NULL);
         INSERT INTO market_context VALUES (1,'NA');
         INSERT INTO market_quotes VALUES ('NA','Test Huge Drop',12000000000,'2026-12-09T00:00:00+00:00');
         INSERT INTO loot VALUES (1,'2026-12-09T10:00:00+00:00','Cheap Stack',1000000,'Grind','s1','Drop');
         INSERT INTO loot VALUES (2,'2026-12-09T10:01:00+00:00','Test Huge Drop',2,'Grind','s1','Drop');
         INSERT INTO loot VALUES (3,'2026-12-09T10:02:00+00:00','Kabua''s Artifact',1,'Grind','s1','Drop');
         INSERT INTO loot VALUES (4,'2026-12-09T10:03:00+00:00','Archaeologist''s Map Piece',1,'Grind','s1','Drop');
         INSERT INTO loot VALUES (5,'2026-12-09T10:04:00+00:00','Test Huge Drop',1,'Craft','s1','Crafted');
         INSERT INTO loot VALUES (6,'2026-12-09T10:05:00+00:00','Kabua''s Fragment',1,'Grind','s1','Drop');
         INSERT INTO big_drop_moments VALUES (4,'run-1',123.5);",
    )
    .unwrap();
    drop(db);
    share_loot(&owned);

    let view = get(port, "/big-drops");
    assert_eq!(view.status, 200, "{}", view.json());
    let body = view.json();
    let entries = body["entries"].as_array().unwrap();
    assert_eq!(
        entries.len(),
        3,
        "only accepted qualifying rows enter the journal"
    );
    assert_eq!(entries[0]["id"], json!(4));
    assert_eq!(entries[0]["category"], json!("Treasure"));
    assert_eq!(entries[0]["observed_seconds"], json!(123.5));
    assert_eq!(entries[0]["session_id"], json!("run-1"));
    assert!(entries[0]["unit_price"].is_null() && entries[0]["value"].is_null());
    assert_eq!(entries[0]["price_source"], json!("Unpriced"));
    let huge = entries
        .iter()
        .find(|entry| entry["id"] == json!(2))
        .unwrap();
    assert_eq!(huge["category"], json!("Huge Drop"));
    assert_eq!(huge["value"], json!(24_000_000_000_i64));
    assert_eq!(huge["price_source"], json!("Central Market (NA)"));
    assert!(huge["observed_seconds"].is_null() && huge["session_id"].is_null());
    let artifact = entries
        .iter()
        .find(|entry| entry["id"] == json!(3))
        .unwrap();
    assert_eq!(artifact["category"], json!("Spotlight"));
    assert!(artifact["global_odds"].is_null());
    assert!(
        entries
            .iter()
            .all(|entry| entry["item"] != json!("Cheap Stack"))
    );
    assert_eq!(body["latest"]["id"], json!(4));
    assert_eq!(body["lifetime_events"], json!(3));
    assert_eq!(body["lifetime_units"], json!(4));
    assert!(
        body["basis"]
            .as_str()
            .unwrap()
            .contains("not a global drop probability")
    );
}

#[test]
fn big_drops_route_keeps_unavailable_data_explicit() {
    // No loot table: unavailable, never a truthful zero.
    let missing = fixture();
    share_loot(&missing);
    let view = get(missing.bridge.port(), "/big-drops");
    assert_eq!(view.status, 503, "{}", view.json());
    assert_eq!(
        std::fs::metadata(missing.root.join("loot-history.sqlite3"))
            .unwrap()
            .len(),
        0,
        "the read must not create or migrate a ledger"
    );

    // A valid, empty loot table is a real zero.
    let empty = fixture();
    {
        let db = rusqlite::Connection::open(empty.root.join("loot-history.sqlite3")).unwrap();
        db.execute_batch(
            "CREATE TABLE loot (id INTEGER PRIMARY KEY, recorded_at TEXT NOT NULL, item TEXT NOT NULL, quantity INTEGER NOT NULL, source TEXT NOT NULL, session TEXT NOT NULL, kind TEXT NOT NULL);",
        )
        .unwrap();
    }
    share_loot(&empty);
    let view = get(empty.bridge.port(), "/big-drops");
    assert_eq!(view.status, 200, "{}", view.json());
    assert_eq!(view.json()["lifetime_events"], json!(0));

    // No quote table: curated treasures stay meaningful and unpriced.
    let catalog = fixture();
    {
        let db = rusqlite::Connection::open(catalog.root.join("loot-history.sqlite3")).unwrap();
        db.execute_batch(
            "CREATE TABLE loot (id INTEGER PRIMARY KEY, recorded_at TEXT NOT NULL, item TEXT NOT NULL, quantity INTEGER NOT NULL, source TEXT NOT NULL, session TEXT NOT NULL, kind TEXT NOT NULL);
             INSERT INTO loot VALUES (1,'2026-12-09T10:00:00+00:00','Archaeologist''s Map Piece',1,'Grind','s1','Drop');",
        )
        .unwrap();
    }
    share_loot(&catalog);
    let view = get(catalog.bridge.port(), "/big-drops");
    assert_eq!(view.status, 200, "{}", view.json());
    let body = view.json();
    assert_eq!(body["entries"][0]["category"], json!("Treasure"));
    assert!(body["entries"][0]["value"].is_null());
    assert_eq!(body["entries"][0]["price_source"], json!("Unpriced"));

    // A partial quote cache is unavailable, not an empty market.
    let broken = fixture();
    {
        let db = rusqlite::Connection::open(broken.root.join("loot-history.sqlite3")).unwrap();
        db.execute_batch(
            "CREATE TABLE loot (id INTEGER PRIMARY KEY, recorded_at TEXT NOT NULL, item TEXT NOT NULL, quantity INTEGER NOT NULL, source TEXT NOT NULL, session TEXT NOT NULL, kind TEXT NOT NULL);
             CREATE TABLE market_quotes (region TEXT NOT NULL, item TEXT NOT NULL, unit_price INTEGER NOT NULL, updated_at TEXT NOT NULL, PRIMARY KEY(region,item));",
        )
        .unwrap();
    }
    share_loot(&broken);
    let view = get(broken.bridge.port(), "/big-drops");
    assert_eq!(view.status, 503, "{}", view.json());
}

fn share_loot(fixture: &Fixture) {
    let mut reading = Reading::new(1000, 3000, 1.0);
    reading.crafting_loot = Some(json!({"history_id": "h1", "summary_revision": "r1"}));
    fixture.bridge.publish_reading(reading).unwrap();
}

#[test]
fn every_shipped_route_is_owned_by_the_rust_bridge() {
    assert_eq!(
        vision_bridge::route_specs().len(),
        37,
        "the six live readers and every older route must stay native"
    );
}

#[test]
fn every_served_route_has_a_handler() {
    let fixture = fixture();
    let port = fixture.bridge.port();
    for spec in vision_bridge::route_specs() {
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
                    "/stream-state" | "/timer-earnings" | "/grind-session" | "/big-drops" => 403,
                    "/gear/builds" | "/gear/sweep" => 404,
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
                let expected = match spec.path {
                    "/craft-model" | "/craft-panel-result" | "/grind-command" | "/cp-read" => 409,
                    _ => 400,
                };
                let response = post_json(port, spec.path, json!({}));
                assert_eq!(
                    response.status, expected,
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

#[test]
fn grind_commands_preserve_validation_queue_and_text_bounds() {
    let fixture = fixture();
    let port = fixture.bridge.port();
    let instance = fixture.bridge.instance_id();

    let off = post_json(
        port,
        "/grind-command",
        json!({"instance_id": instance, "action": "start"}),
    );
    assert_eq!(off.status, 403);
    assert_eq!(off.json()["error"], json!("Optional loot sharing is off"));
    assert!(fixture.bridge.take_commands().is_empty());

    fixture
        .bridge
        .update_crafting_loot(json!({"history_id": "history-1", "items": []}));

    let stale = post_json(
        port,
        "/grind-command",
        json!({"instance_id": "old", "action": "start"}),
    );
    assert_eq!(stale.status, 409);
    assert_eq!(stale.json()["error"], json!("Unknown instance"));

    let invalid = post_json(
        port,
        "/grind-command",
        json!({"instance_id": instance, "action": "rewind"}),
    );
    assert_eq!(invalid.status, 400);
    assert_eq!(
        invalid.json()["error"],
        json!("Invalid price or acknowledgment")
    );

    let goal = post_json(
        port,
        "/grind-command",
        json!({"instance_id": instance, "action": "start", "goal": 0}),
    );
    assert_eq!(goal.status, 400);

    let long_spot = "  ".to_owned() + &"x".repeat(150);
    let accepted = post_json(
        port,
        "/grind-command",
        json!({
            "instance_id": instance,
            "action": "start",
            "spot": long_spot,
            "target": "  Shining Powder  ",
            "goal": 2,
        }),
    );
    assert_eq!(accepted.status, 202, "{}", accepted.json());
    assert_eq!(accepted.json()["accepted"], json!(true));
    let first = &fixture.bridge.take_commands()[0];
    assert_eq!(first["action"], json!("start"));
    assert_eq!(first["spot"].as_str().unwrap().chars().count(), 100);
    assert_eq!(first["target"], json!("Shining Powder"));
    assert_eq!(first["goal"], json!(2));

    for _ in 0..5 {
        let response = post_json(
            port,
            "/grind-command",
            json!({"instance_id": instance, "action": "pause"}),
        );
        assert_eq!(response.status, 202);
    }
    let capped = post_json(
        port,
        "/grind-command",
        json!({"instance_id": instance, "action": "finish"}),
    );
    assert_eq!(capped.status, 429);
    assert_eq!(capped.json()["error"], json!("Command pending"));
}

#[test]
fn cp_read_queues_one_shot_and_keeps_missed_reads_pending_then_rejected() {
    let fixture = fixture();
    let port = fixture.bridge.port();
    let instance = fixture.bridge.instance_id();

    let stale = post_json(port, "/cp-read", json!({"instance_id": "old"}));
    assert_eq!(stale.status, 409);
    assert_eq!(stale.json()["error"], json!("Unknown instance"));

    let accepted = post_json(port, "/cp-read", json!({"instance_id": instance}));
    assert_eq!(accepted.status, 202, "{}", accepted.json());
    let id = accepted.json()["id"].as_str().unwrap().to_owned();
    assert_eq!(
        fixture.bridge.take_commands(),
        vec![json!({"id": id, "action": "cp-read"})]
    );
    let reading = get(port, "/cp-reading").json();
    assert_eq!(reading["stage"], json!("waiting"));
    assert_eq!(reading["requestId"], json!(id));

    let repeated = post_json(port, "/cp-read", json!({"instance_id": instance}));
    assert_eq!(repeated.status, 429);
    assert_eq!(
        repeated.json()["error"],
        json!("CP snapshot pending or cooling down; no extra read queued")
    );

    fixture.bridge.set_ocr_paused(true);
    let paused = post_json(port, "/cp-read", json!({"instance_id": instance}));
    assert_eq!(paused.status, 403);
    assert_eq!(
        paused.json()["error"],
        json!("Lite Use stops extra OCR; disable it for a CP snapshot")
    );
}

#[test]
fn cp_worker_clears_its_command_after_a_rejection() {
    let fixture = fixture();
    let port = fixture.bridge.port();
    let instance = fixture.bridge.instance_id();

    let accepted = post_json(port, "/cp-read", json!({"instance_id": instance}));
    assert_eq!(accepted.status, 202, "{}", accepted.json());
    let id = accepted.json()["id"].as_str().unwrap().to_owned();
    // The worker's three-second grace ends in a Lite Use rejection. The point
    // of this test is that the queue is empty even though no capture ran.
    fixture.bridge.set_ocr_paused(true);

    let mut reading = Value::Null;
    for _ in 0..80 {
        reading = get(port, "/cp-reading").json();
        if reading["requestId"] == json!(id) && reading["stage"] == json!("rejected") {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(reading["stage"], json!("rejected"), "{reading}");
    assert_eq!(reading["requestId"], json!(id));
    assert!(
        fixture.bridge.take_commands().is_empty(),
        "a rejected CP read must not keep a command slot"
    );
}

#[test]
fn cp_read_and_grind_share_the_five_command_bound() {
    let fixture = fixture();
    let port = fixture.bridge.port();
    let instance = fixture.bridge.instance_id();
    fixture
        .bridge
        .update_crafting_loot(json!({"history_id": "history-1", "items": []}));
    for _ in 0..5 {
        assert_eq!(
            post_json(
                port,
                "/grind-command",
                json!({"instance_id": instance, "action": "pause"}),
            )
            .status,
            202
        );
    }
    let cp = post_json(port, "/cp-read", json!({"instance_id": instance}));
    assert_eq!(cp.status, 429);
    assert_eq!(
        cp.json()["error"],
        json!("CP snapshot pending or cooling down; no extra read queued")
    );
}

#[test]
fn cp_read_rejects_a_body_over_the_python_limit() {
    let fixture = fixture();
    let oversized = json!({
        "instance_id": fixture.bridge.instance_id(),
        "padding": "x".repeat(5000),
    });
    let response = post_json(fixture.bridge.port(), "/cp-read", oversized);
    assert_eq!(response.status, 400);
    assert_eq!(response.json()["error"], json!("Invalid body length"));
}

#[test]
fn gear_sweep_validates_the_catalog_and_polls_the_job() {
    let fixture = fixture();
    let port = fixture.bridge.port();
    assert_eq!(get(port, "/gear/sweep").status, 404);
    assert_eq!(get(port, "/gear/sweep?id=missing").status, 404);
    let invalid = post_json(port, "/gear/sweep", json!({}));
    assert_eq!(invalid.status, 400);
    assert_eq!(
        invalid.json()["error"],
        json!("Use a valid cropped equipment image and loaded gear catalog")
    );

    let accepted = post_json(
        port,
        "/gear/sweep",
        json!({"catalog": [{"id": 12294, "name": "Kharazad Belt", "mainCategory": 20}]}),
    );
    assert_eq!(accepted.status, 202, "{}", accepted.json());
    let id = accepted.json()["id"].as_str().unwrap().to_owned();
    assert_eq!(accepted.json()["stage"], json!("waiting"));
    let job = get(port, &format!("/gear/sweep?id={id}"));
    assert_eq!(job.status, 200);
    assert_eq!(job.json()["id"], json!(id));
    assert_eq!(job.json()["stage"], json!("waiting"));
    assert_eq!(get(port, &format!("/gear/sweep?id={id}-other")).status, 404);

    let busy = post_json(
        port,
        "/gear/sweep",
        json!({"catalog": [{"id": 12294, "name": "Kharazad Belt", "mainCategory": 20}]}),
    );
    assert_eq!(busy.status, 429);
    assert_eq!(busy.json()["error"], json!("Equipment reader is busy"));
}

#[test]
fn gear_ocr_validates_before_tesseract_and_honors_lite_use() {
    let fixture = fixture();
    let port = fixture.bridge.port();
    let invalid = post_json(port, "/gear/ocr", json!({}));
    assert_eq!(invalid.status, 400);

    let catalog_only = post_json(
        port,
        "/gear/ocr",
        json!({"catalog": [{"id": 12294, "name": "Kharazad Belt", "mainCategory": 20}]}),
    );
    assert_eq!(catalog_only.status, 400);

    let bad_image = post_json(
        port,
        "/gear/ocr",
        json!({
            "catalog": [{"id": 12294, "name": "Kharazad Belt", "mainCategory": 20}],
            "image": "data:image/png;base64,not-base64",
        }),
    );
    assert_eq!(bad_image.status, 400);

    fixture.bridge.set_ocr_paused(true);
    let paused = post_json(
        port,
        "/gear/ocr",
        json!({"catalog": [{"id": 12294, "name": "Kharazad Belt", "mainCategory": 20}]}),
    );
    assert_eq!(paused.status, 403);
    assert_eq!(
        paused.json()["error"],
        json!("Lite Use is enabled; equipment OCR is paused")
    );
}

#[test]
fn gear_ocr_without_a_profile_does_not_invent_a_reader() {
    let temp = tempfile::tempdir().unwrap();
    let planner = temp.path().join("planner.html");
    std::fs::write(&planner, "planner").unwrap();
    let mut config = BridgeConfig::new(&planner);
    config.ports = vec![0];
    let bridge = Bridge::start(config).unwrap();
    let response = post_json(
        bridge.port(),
        "/gear/ocr",
        json!({"catalog": [{"id": 12294, "name": "Kharazad Belt", "mainCategory": 20}]}),
    );
    assert_eq!(response.status, 503);
    assert_eq!(
        response.json()["error"],
        json!("Open the paired Windows app for equipment OCR")
    );
}
