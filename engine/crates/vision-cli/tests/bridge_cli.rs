//! End-to-end tests for the native app and bridge: the binary binds loopback,
//! serves the stream page and health, applies grind commands, and exits when
//! its parent test kills it.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn response(port: u16, method: &str, path: &str, body: Option<&str>) -> (u16, String) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let body = body.unwrap_or("");
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut response = Vec::new();
    if let Err(error) = stream.read_to_end(&mut response) {
        assert!(
            matches!(
                error.kind(),
                std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted
            ),
            "reading {path} failed: {error}"
        );
    }
    let text = String::from_utf8(response).expect("UTF-8 HTTP response");
    let status = text
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or(0);
    let body = text
        .split_once("\r\n\r\n")
        .map(|(_, body)| body.to_owned())
        .unwrap_or_default();
    (status, body)
}

fn request(port: u16, method: &str, path: &str, body: Option<&str>) -> String {
    let (status, body) = response(port, method, path, body);
    assert!(
        (200..300).contains(&status),
        "response for {path}: {status} {body}"
    );
    body
}

fn wait_json(
    port: u16,
    path: &str,
    predicate: impl Fn(&serde_json::Value) -> bool,
) -> serde_json::Value {
    for _ in 0..60 {
        let (status, body) = response(port, "GET", path, None);
        // 403 means the bridge is listening but the native session has not
        // published its first snapshot yet.
        if status == 200 {
            let value: serde_json::Value = serde_json::from_str(&body).unwrap();
            if predicate(&value) {
                return value;
            }
        } else if status != 403 {
            panic!("{path} returned {status}: {body}");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("{path} did not reach the expected native-session state");
}

#[test]
fn the_native_app_publishes_snapshots_and_applies_grind_commands() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let planner = manifest.join("../../../bdo-market-intelligence.html");
    let profile = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_vision"))
        .args([
            "app",
            "--planner",
            planner.to_str().unwrap(),
            "--profile",
            profile.path().to_str().unwrap(),
            "--port",
            "0",
            "--no-open",
            "--no-tool-reader",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let _guard = ChildGuard(child);
    let mut reader = BufReader::new(stdout);
    let mut first = String::new();
    reader.read_line(&mut first).unwrap();
    let base = first.trim().strip_prefix("bridge: ").expect("bridge URL");
    let port: u16 = base.rsplit(':').next().unwrap().parse().unwrap();

    let page = request(port, "GET", "/stream", None);
    assert!(page.contains("BDO VISION · LIVE"), "stream page title");
    assert!(
        page.contains("/stream-state"),
        "stream page polls the native snapshot"
    );

    let initial = wait_json(port, "/stream-state", |value| {
        value["status"] == "No active run"
    });
    assert_eq!(initial["available"], false);
    let health: serde_json::Value =
        serde_json::from_str(&request(port, "GET", "/health", None)).unwrap();
    let instance = health["instance_id"].as_str().unwrap().to_owned();
    let durability: serde_json::Value =
        serde_json::from_str(&request(port, "GET", "/durability", None)).unwrap();
    assert!(durability["crafting_loot"].is_object());
    assert_eq!(durability["crafting_loot"]["items"], serde_json::json!([]));

    let start = serde_json::json!({
        "instance_id": instance,
        "action": "start",
        "spot": "Gyfin Underground",
        "target": "Tungrad Ruins Fragment",
        "goal": 20
    });
    let accepted = request(port, "POST", "/grind-command", Some(&start.to_string()));
    assert!(accepted.contains("\"accepted\":true"), "{accepted}");
    let observing = wait_json(port, "/stream-state", |value| value["available"] == true);
    assert_eq!(observing["goal"], "Tungrad Ruins Fragment");
    assert_eq!(observing["required"], 20);
    let live: serde_json::Value =
        serde_json::from_str(&request(port, "GET", "/durability", None)).unwrap();
    assert_eq!(
        live["crafting_loot"]["grind"]["current"]["spot"],
        "Gyfin Underground"
    );
    assert_eq!(live["crafting_loot"]["grind"]["current"]["units"], 0);
    for key in [
        "value",
        "quantity",
        "events",
        "rare",
        "unpriced",
        "priced_types",
    ] {
        assert_eq!(live["crafting_loot"][key], 0, "start {key}");
    }
    assert_eq!(observing["value"], 0);
    assert_eq!(observing["count"], 0);

    let pause = serde_json::json!({"instance_id": instance, "action": "pause"});
    request(port, "POST", "/grind-command", Some(&pause.to_string()));
    let paused = wait_json(port, "/stream-state", |value| value["available"] == false);
    assert!(paused["status"].as_str().unwrap().contains("Paused"));

    let finish = serde_json::json!({"instance_id": instance, "action": "finish"});
    request(port, "POST", "/grind-command", Some(&finish.to_string()));
    let ended = wait_json(port, "/stream-state", |value| {
        value["status"] == "No active run"
    });
    assert_eq!(ended["available"], false);
    let final_loot: serde_json::Value =
        serde_json::from_str(&request(port, "GET", "/durability", None)).unwrap();
    assert_eq!(
        final_loot["crafting_loot"]["grind"]["history"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    for key in [
        "value",
        "quantity",
        "events",
        "rare",
        "unpriced",
        "priced_types",
    ] {
        assert_eq!(final_loot["crafting_loot"][key], 0, "finish {key}");
    }
    assert_eq!(final_loot["crafting_loot"]["items"], serde_json::json!([]));
    assert_eq!(final_loot["crafting_loot"]["available"], false);
}

#[test]
fn the_cli_starts_a_bridge_and_answers_health() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let planner = manifest.join("../../../bdo-market-intelligence.html");
    assert!(
        planner.is_file(),
        "the shipped planner must exist at {}",
        planner.display()
    );
    let profile = tempfile::tempdir().unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_vision"))
        .args([
            "bridge",
            "--planner",
            planner.to_str().unwrap(),
            "--profile",
            profile.path().to_str().unwrap(),
            "--port",
            "0",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut guard = ChildGuard(child);

    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        let mut first = true;
        loop {
            let mut line = String::new();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) if first => {
                    first = false;
                    let _ = sender.send(line);
                }
                Ok(_) => {}
            }
        }
    });
    let first = receiver
        .recv_timeout(Duration::from_secs(10))
        .expect("vision bridge printed its URL");
    let base = first
        .trim()
        .strip_prefix("bridge: ")
        .expect("the first line is the bridge URL");
    let port: u16 = base
        .rsplit(':')
        .next()
        .and_then(|text| text.parse().ok())
        .expect("bridge URL ends in a port");
    assert!(base.starts_with("http://127.0.0.1:"));

    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        stream,
        "GET /health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"
    )
    .unwrap();
    let mut response = Vec::new();
    if let Err(error) = stream.read_to_end(&mut response) {
        // Windows may report a reset after the complete response when the
        // server closes; the body assertions below still decide the result.
        assert!(
            matches!(
                error.kind(),
                std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted
            ),
            "reading /health failed: {error}"
        );
    }
    let text = String::from_utf8_lossy(&response);
    assert!(text.starts_with("HTTP/1.1 200 OK"), "response: {text}");
    assert!(text.contains("\"app_id\":\"bdo-vision\""));
    assert!(text.contains("\"planner_exists\":true"));

    // Kill before the guard runs, so the assertion below proves the child was
    // still serving rather than a stale process on the port.
    guard.0.kill().unwrap();
    guard.0.wait().unwrap();
}
