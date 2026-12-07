//! End-to-end smoke test for `vision bridge`: the binary binds loopback, serves
//! `/health`, and exits when its parent test kills it.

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
