//! HTTP/1.x transport for the localhost bridge.
//!
//! One request per connection, no keep-alive and no chunked bodies. That keeps
//! request framing unambiguous: an ambiguous length, a transfer encoding or a
//! duplicated framing header is refused before a body is read.

use crate::routes::lookup;
use crate::{MAX_WORKERS, Shared};
use httparse::Status;
use serde_json::{Map, Value, json};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, Instant};

const READ_TIMEOUT: Duration = Duration::from_secs(3);
const HEADER_LIMIT: usize = 64 * 1024;
const HEADER_LINE_LIMIT: usize = 8 * 1024;
const MAX_HEADERS: usize = 100;
const SSE_KEEPALIVE: Duration = Duration::from_secs(20);
const SSE_POLL: Duration = Duration::from_millis(100);

const SECURITY_HEADERS: &str = concat!(
    "Cache-Control: no-store\r\n",
    "X-Content-Type-Options: nosniff\r\n",
    "X-Frame-Options: DENY\r\n",
    "Referrer-Policy: no-referrer\r\n",
    "Cross-Origin-Resource-Policy: same-origin\r\n",
    "Cross-Origin-Opener-Policy: same-origin\r\n",
    "X-Permitted-Cross-Domain-Policies: none\r\n",
    "X-XSS-Protection: 0\r\n",
    "Permissions-Policy: camera=(), microphone=(), geolocation=()\r\n",
    "Content-Security-Policy: frame-ancestors 'none'; object-src 'none'; base-uri 'none'\r\n",
    "Access-Control-Allow-Methods: GET, POST, OPTIONS\r\n",
    "Access-Control-Allow-Headers: Content-Type\r\n",
);

pub(crate) fn accept_loop(listener: TcpListener, shared: Arc<Shared>) {
    let _ = listener.set_nonblocking(true);
    loop {
        if shared.shutdown.load(Ordering::Relaxed) {
            break;
        }
        match listener.accept() {
            Ok((stream, _)) => {
                // The increment happens first, then the previous count is
                // compared: exactly eight requests fit, the ninth is refused.
                if shared.active.fetch_add(1, Ordering::AcqRel) >= MAX_WORKERS {
                    shared.active.fetch_sub(1, Ordering::AcqRel);
                    reject_busy(stream);
                    continue;
                }
                let worker = Arc::clone(&shared);
                let spawned = thread::Builder::new()
                    .name("vision-bridge-http".to_owned())
                    .spawn(move || {
                        let _guard = ActiveGuard(Arc::clone(&worker));
                        serve_connection(stream, worker);
                    });
                if spawned.is_err() {
                    shared.active.fetch_sub(1, Ordering::AcqRel);
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(5));
            }
            Err(_) => {
                if shared.shutdown.load(Ordering::Relaxed) {
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
        }
    }
}

struct ActiveGuard(Arc<Shared>);

impl Drop for ActiveGuard {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, Ordering::AcqRel);
    }
}

fn reject_busy(mut stream: TcpStream) {
    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
    let mut head = String::from(
        "HTTP/1.1 503 Service Unavailable\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: 0\r\n",
    );
    head.push_str(SECURITY_HEADERS);
    head.push_str("Connection: close\r\n\r\n");
    let _ = stream.write_all(head.as_bytes());
}

fn serve_connection(mut stream: TcpStream, shared: Arc<Shared>) {
    // Windows accepts sockets in the listener's nonblocking mode. Put the
    // request socket back into blocking mode so the read timeout, not an
    // immediate WouldBlock, decides when a partial request is abandoned.
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(READ_TIMEOUT));
    let _ = stream.set_write_timeout(Some(READ_TIMEOUT));
    let _ = stream.set_nodelay(true);

    let (head_bytes, rest) = match read_head(&mut stream) {
        Ok(Some(head)) => head,
        Ok(None) => return,
        Err(HeadError::Timeout) => {
            let _ = send_json(
                &mut stream,
                408,
                &json!({"error": "Request headers timed out"}),
                None,
            );
            return;
        }
        Err(HeadError::TooLarge | HeadError::Malformed) => {
            let _ = send_json(
                &mut stream,
                400,
                &json!({"error": "Malformed request"}),
                None,
            );
            return;
        }
        Err(HeadError::Io) => return,
    };

    let head = match parse_head(&head_bytes) {
        Ok(head) => head,
        Err(()) => {
            let _ = send_json(
                &mut stream,
                400,
                &json!({"error": "Malformed request"}),
                None,
            );
            return;
        }
    };
    let security = match check_security(&head, &shared) {
        Ok(security) => security,
        Err((status, message)) => {
            let _ = send_json(&mut stream, status, &json!({ "error": message }), None);
            return;
        }
    };
    let cors = security.cors.as_deref();

    // No request in this bridge may use chunked framing. Refusing it for every
    // method also keeps a GET from being interpreted differently by a proxy.
    if !head.values("transfer-encoding").is_empty() {
        let _ = send_json(
            &mut stream,
            400,
            &json!({"error": "Encoded request bodies are not supported"}),
            cors,
        );
        return;
    }

    let result = match head.method.as_str() {
        "OPTIONS" => send_response(
            &mut stream,
            204,
            "application/json; charset=utf-8",
            &[],
            cors,
            &[],
        ),
        "GET" => handle_get(&mut stream, &head, &shared, cors),
        "POST" => handle_post(&mut stream, &head, &shared, rest, cors),
        _ => send_response(
            &mut stream,
            405,
            "application/json; charset=utf-8",
            &serde_json::to_vec(&json!({"error": "Method not allowed"})).unwrap_or_default(),
            cors,
            &[("Allow", "GET, POST, OPTIONS")],
        ),
    };
    let _ = result;
    // A write-side close publishes the response before the socket is dropped.
    // Without it Windows can turn the final close into an RST while the client
    // is still reading a perfectly valid response.
    let _ = stream.shutdown(Shutdown::Write);
}

struct Head {
    method: String,
    target: String,
    headers: Vec<(String, Vec<u8>)>,
}

impl Head {
    fn values(&self, name: &str) -> Vec<&[u8]> {
        self.headers
            .iter()
            .filter(|(header, _)| header.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_slice())
            .collect()
    }
}

enum HeadError {
    Timeout,
    TooLarge,
    Malformed,
    Io,
}

type HeadAndRest = (Vec<u8>, Vec<u8>);

fn read_head(stream: &mut TcpStream) -> Result<Option<HeadAndRest>, HeadError> {
    let mut buffer = Vec::with_capacity(8 * 1024);
    let mut chunk = [0u8; 4096];
    loop {
        if let Some(end) = find_header_end(&buffer) {
            if end + 4 > HEADER_LIMIT {
                return Err(HeadError::TooLarge);
            }
            let rest = buffer[end + 4..].to_vec();
            buffer.truncate(end + 4);
            return Ok(Some((buffer, rest)));
        }
        if buffer.len() >= HEADER_LIMIT {
            return Err(HeadError::TooLarge);
        }
        match stream.read(&mut chunk) {
            Ok(0) if buffer.is_empty() => return Ok(None),
            Ok(0) => return Err(HeadError::Malformed),
            Ok(read) => buffer.extend_from_slice(&chunk[..read]),
            Err(error)
                if error.kind() == std::io::ErrorKind::TimedOut
                    || error.kind() == std::io::ErrorKind::WouldBlock =>
            {
                return Err(HeadError::Timeout);
            }
            Err(_) => return Err(HeadError::Io),
        }
    }
}

fn parse_head(bytes: &[u8]) -> Result<Head, ()> {
    if bytes.len() < 4 {
        return Err(());
    }
    for line in bytes[..bytes.len() - 4].split(|byte| *byte == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.len() > HEADER_LINE_LIMIT {
            return Err(());
        }
    }

    let mut headers = [httparse::EMPTY_HEADER; MAX_HEADERS];
    let mut request = httparse::Request::new(&mut headers);
    match request.parse(bytes) {
        Ok(Status::Complete(_)) => {}
        Ok(Status::Partial) | Err(_) => return Err(()),
    }
    let method = request.method.ok_or(())?.to_owned();
    let target = request.path.ok_or(())?.to_owned();
    // OPTIONS * is the one shipped non-path target; Python's preflight handler
    // accepts it, while every other request must name an absolute path.
    if !target.starts_with('/') && !(method == "OPTIONS" && target == "*") {
        return Err(());
    }
    let headers = request
        .headers
        .iter()
        .map(|header| (header.name.to_owned(), header.value.to_vec()))
        .collect();
    Ok(Head {
        method,
        target,
        headers,
    })
}

fn find_header_end(bytes: &[u8]) -> Option<usize> {
    bytes.windows(4).position(|window| window == b"\r\n\r\n")
}

struct Security {
    cors: Option<String>,
}

fn check_security(head: &Head, shared: &Shared) -> Result<Security, (u16, &'static str)> {
    let hosts = head.values("host");
    if hosts.len() != 1 {
        return Err((403, "Use the paired localhost planner"));
    }
    let host = std::str::from_utf8(hosts[0])
        .map_err(|_| (403, "Use the paired localhost planner"))?
        .trim();
    let loopback = format!("127.0.0.1:{}", shared.port);
    let localhost = format!("localhost:{}", shared.port);
    if !host.eq_ignore_ascii_case(&loopback) && !host.eq_ignore_ascii_case(&localhost) {
        return Err((403, "Use the paired localhost planner"));
    }

    let origins = head.values("origin");
    if origins.len() > 1 {
        return Err((403, "Origin not allowed; open the planner from Vision"));
    }
    let origin = match origins.first() {
        None => "",
        Some(value) => std::str::from_utf8(value)
            .map_err(|_| (403, "Origin not allowed; open the planner from Vision"))?
            .trim(),
    };
    let localhost_origin = format!("http://localhost:{}", shared.port);
    let allowed = origin.is_empty()
        || origin == shared.base_url.as_str()
        || origin == localhost_origin.as_str();
    if !allowed {
        return Err((403, "Origin not allowed; open the planner from Vision"));
    }

    for value in head.values("sec-fetch-site") {
        let site = std::str::from_utf8(value)
            .map_err(|_| (403, "Origin not allowed; open the planner from Vision"))?
            .trim();
        if site == "cross-site" {
            return Err((403, "Origin not allowed; open the planner from Vision"));
        }
    }

    Ok(Security {
        cors: (!origin.is_empty()).then(|| origin.to_owned()),
    })
}

fn handle_get(
    stream: &mut TcpStream,
    head: &Head,
    shared: &Shared,
    cors: Option<&str>,
) -> std::io::Result<()> {
    let route = route_path(&head.target);
    match route {
        "/" | "/planner" => match std::fs::read(&shared.config.planner) {
            Ok(body) => send_response(stream, 200, "text/html; charset=utf-8", &body, cors, &[]),
            Err(_) => send_json(
                stream,
                404,
                &json!({"error": "Planner HTML not found beside the app"}),
                cors,
            ),
        },
        "/fairy" => {
            let path = shared.config.planner.with_file_name("fairycodex.html");
            match std::fs::read(path) {
                Ok(body) => {
                    send_response(stream, 200, "text/html; charset=utf-8", &body, cors, &[])
                }
                Err(_) => send_json(
                    stream,
                    404,
                    &json!({"error": "Fairy Codex is not included in this build"}),
                    cors,
                ),
            }
        }
        "/health" => send_json(stream, 200, &shared.health(), cors),
        "/durability" => {
            let revision = query_param(&head.target, "loot_revision");
            send_json(stream, 200, &shared.durability(revision.as_deref()), cors)
        }
        "/tool-reader" => send_json(stream, 200, &shared.tool_status(), cors),
        "/guild-quest" => send_json(stream, 200, &shared.guild_status(), cors),
        "/cp-reading" => send_json(stream, 200, &shared.cp_reading(), cors),
        "/cp-plan" => send_json(stream, 200, &shared.cp_plan(), cors),
        "/stream-state" => match shared.stream_state() {
            Some(snapshot) => send_json(stream, 200, &snapshot, cors),
            None => send_json(stream, 403, &json!({"error": "OBS sharing is off"}), cors),
        },
        "/craft-panel-events" => serve_sse(stream, shared, cors),
        "/favicon.ico" => send_response(
            stream,
            204,
            "application/json; charset=utf-8",
            &[],
            cors,
            &[],
        ),
        _ => {
            if let Some(spec) = lookup("GET", route)
                && let Some(dependency) = spec.python_dependency
            {
                return send_python_only(stream, route, dependency, cors);
            }
            send_json(stream, 404, &json!({"error": "Unknown endpoint"}), cors)
        }
    }
}

fn handle_post(
    stream: &mut TcpStream,
    head: &Head,
    shared: &Shared,
    rest: Vec<u8>,
    cors: Option<&str>,
) -> std::io::Result<()> {
    let route = route_path(&head.target);
    let Some(spec) = lookup("POST", route) else {
        return send_json(stream, 404, &json!({"error": "Unknown endpoint"}), cors);
    };

    let content_types = head.values("content-type");
    if content_types.len() != 1 {
        return send_json(stream, 415, &json!({"error": "JSON required"}), cors);
    }
    let content_type = std::str::from_utf8(content_types[0]).unwrap_or("");
    if content_type.split(';').next().unwrap_or("").trim() != "application/json" {
        return send_json(stream, 415, &json!({"error": "JSON required"}), cors);
    }

    let encodings = head.values("content-encoding");
    if encodings.len() > 1
        || encodings
            .first()
            .is_some_and(|value| std::str::from_utf8(value).unwrap_or("").trim() != "identity")
    {
        return send_json(
            stream,
            400,
            &json!({"error": "Encoded request bodies are not supported"}),
            cors,
        );
    }

    let lengths = head.values("content-length");
    let Some(length) = parse_content_length(&lengths) else {
        return send_json(stream, 400, &json!({"error": "Invalid body length"}), cors);
    };
    if length == 0 || length > spec.body_limit {
        return send_json(stream, 400, &json!({"error": "Invalid body length"}), cors);
    }

    let body = match read_body(stream, &rest, length) {
        Ok(body) => body,
        Err(BodyError::Timeout) => {
            return send_json(
                stream,
                408,
                &json!({"error": "Request body timed out"}),
                cors,
            );
        }
        Err(BodyError::Short) => {
            return send_json(stream, 400, &json!({"error": "Invalid body length"}), cors);
        }
        Err(BodyError::Io) => return Ok(()),
    };

    let parsed: Value = match serde_json::from_slice(&body) {
        Ok(value) => value,
        Err(_) => {
            return send_json(
                stream,
                400,
                &json!({"error": "Invalid price or acknowledgment"}),
                cors,
            );
        }
    };
    let Some(object) = parsed.as_object() else {
        return send_json(stream, 400, &json!({"error": "JSON object required"}), cors);
    };

    if let Some(dependency) = spec.python_dependency {
        return send_python_only(stream, route, dependency, cors);
    }

    match route {
        "/ack" => handle_ack(stream, object, shared, cors),
        "/show" => handle_show(stream, object, shared, cors),
        _ => send_json(stream, 404, &json!({"error": "Unknown endpoint"}), cors),
    }
}

fn handle_ack(
    stream: &mut TcpStream,
    body: &Map<String, Value>,
    shared: &Shared,
    cors: Option<&str>,
) -> std::io::Result<()> {
    let Some(signal) = body.get("signal").and_then(json_u64) else {
        return send_json(
            stream,
            400,
            &json!({"error": "Invalid price or acknowledgment"}),
            cors,
        );
    };
    let Some(instance_id) = body.get("instance_id").and_then(Value::as_str) else {
        return send_json(
            stream,
            400,
            &json!({"error": "Invalid price or acknowledgment"}),
            cors,
        );
    };
    if !shared.acknowledge(instance_id, signal) {
        return send_json(stream, 409, &json!({"error": "Unknown event"}), cors);
    }
    send_json(
        stream,
        200,
        &json!({"ok": true, "acknowledged_signal": signal}),
        cors,
    )
}

fn handle_show(
    stream: &mut TcpStream,
    body: &Map<String, Value>,
    shared: &Shared,
    cors: Option<&str>,
) -> std::io::Result<()> {
    let Some(instance_id) = body.get("instance_id").and_then(Value::as_str) else {
        return send_json(
            stream,
            400,
            &json!({"error": "Invalid price or acknowledgment"}),
            cors,
        );
    };
    if !shared.request_show(instance_id) {
        return send_json(stream, 409, &json!({"error": "Unknown instance"}), cors);
    }
    send_json(stream, 200, &json!({"ok": true}), cors)
}

fn send_python_only(
    stream: &mut TcpStream,
    route: &str,
    dependency: &str,
    cors: Option<&str>,
) -> std::io::Result<()> {
    send_json(
        stream,
        501,
        &json!({
            "error": format!("{route} is not available in the Rust bridge yet"),
            "python_dependency": dependency,
            "rust_status": "not_ported",
        }),
        cors,
    )
}

enum BodyError {
    Timeout,
    Short,
    Io,
}

fn read_body(stream: &mut TcpStream, rest: &[u8], length: usize) -> Result<Vec<u8>, BodyError> {
    let mut body = Vec::with_capacity(length.min(64 * 1024));
    let from_head = rest.len().min(length);
    body.extend_from_slice(&rest[..from_head]);
    let mut remaining = length - from_head;
    let mut chunk = [0u8; 8192];
    while remaining > 0 {
        let wanted = remaining.min(chunk.len());
        match stream.read(&mut chunk[..wanted]) {
            Ok(0) => return Err(BodyError::Short),
            Ok(read) => {
                body.extend_from_slice(&chunk[..read]);
                remaining -= read;
            }
            Err(error)
                if error.kind() == std::io::ErrorKind::TimedOut
                    || error.kind() == std::io::ErrorKind::WouldBlock =>
            {
                return Err(BodyError::Timeout);
            }
            Err(_) => return Err(BodyError::Io),
        }
    }
    Ok(body)
}

fn parse_content_length(values: &[&[u8]]) -> Option<usize> {
    if values.len() != 1 {
        return None;
    }
    let text = std::str::from_utf8(values[0]).ok()?.trim();
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

fn json_u64(value: &Value) -> Option<u64> {
    match value {
        Value::Number(number) => number.as_u64().or_else(|| {
            let float = number.as_f64()?;
            (float.is_finite() && float >= 0.0 && float.fract() == 0.0 && float <= u64::MAX as f64)
                .then_some(float as u64)
        }),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

fn serve_sse(stream: &mut TcpStream, shared: &Shared, cors: Option<&str>) -> std::io::Result<()> {
    let token = shared.begin_craft_stream();
    let mut head = String::from("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n");
    head.push_str(SECURITY_HEADERS);
    if let Some(origin) = cors {
        head.push_str(&format!(
            "Access-Control-Allow-Origin: {origin}\r\nVary: Origin\r\nAccess-Control-Allow-Private-Network: true\r\n"
        ));
    }
    head.push_str("Connection: close\r\n\r\n");
    stream.write_all(head.as_bytes())?;
    stream.flush()?;

    let mut first = true;
    let mut last_id: Option<String> = None;
    let mut last_sent = Instant::now();
    loop {
        if shared.shutdown.load(Ordering::Relaxed) || !shared.craft_stream_current(&token) {
            return Ok(());
        }
        let (id, event) = shared.craft_event();
        let changed = last_id.as_deref() != Some(id.as_str());
        if first || changed || last_sent.elapsed() >= SSE_KEEPALIVE {
            let body = serde_json::to_vec(&event).unwrap_or_default();
            stream.write_all(b"data: ")?;
            stream.write_all(&body)?;
            stream.write_all(b"\n\n")?;
            stream.flush()?;
            first = false;
            last_id = Some(id);
            last_sent = Instant::now();
        }
        thread::sleep(SSE_POLL);
    }
}

fn send_json(
    stream: &mut TcpStream,
    status: u16,
    value: &Value,
    cors: Option<&str>,
) -> std::io::Result<()> {
    let body = serde_json::to_vec(value)
        .unwrap_or_else(|_| b"{\"error\":\"Internal serialization error\"}".to_vec());
    send_response(
        stream,
        status,
        "application/json; charset=utf-8",
        &body,
        cors,
        &[],
    )
}

fn send_response(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &[u8],
    cors: Option<&str>,
    extra: &[(&str, &str)],
) -> std::io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n",
        reason(status),
        body.len()
    );
    head.push_str(SECURITY_HEADERS);
    if let Some(origin) = cors {
        head.push_str(&format!(
            "Access-Control-Allow-Origin: {origin}\r\nVary: Origin\r\nAccess-Control-Allow-Private-Network: true\r\n"
        ));
    }
    for (name, value) in extra {
        head.push_str(name);
        head.push_str(": ");
        head.push_str(value);
        head.push_str("\r\n");
    }
    head.push_str("Connection: close\r\n\r\n");
    stream.write_all(head.as_bytes())?;
    if !body.is_empty() {
        stream.write_all(body)?;
    }
    stream.flush()
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        409 => "Conflict",
        415 => "Unsupported Media Type",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        503 => "Service Unavailable",
        _ => "Response",
    }
}

fn route_path(target: &str) -> &str {
    target.split('?').next().unwrap_or(target)
}

fn query_param(target: &str, name: &str) -> Option<String> {
    let query = target.split_once('?')?.1;
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        if decode_query(key) == name {
            return Some(decode_query(value));
        }
    }
    None
}

fn decode_query(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => decoded.push(b' '),
            b'%' if index + 2 < bytes.len() => {
                if let (Some(high), Some(low)) =
                    (hex_value(bytes[index + 1]), hex_value(bytes[index + 2]))
                {
                    decoded.push(high * 16 + low);
                    index += 2;
                } else {
                    decoded.push(b'%');
                }
            }
            byte => decoded.push(byte),
        }
        index += 1;
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_values_decode_percent_and_plus() {
        assert_eq!(
            query_param("/durability?loot_revision=rev%2Da+b", "loot_revision").as_deref(),
            Some("rev-a b")
        );
        assert_eq!(
            query_param(
                "/durability?x=1&loot_revision=first&loot_revision=second",
                "loot_revision"
            )
            .as_deref(),
            Some("first")
        );
        assert!(query_param("/durability", "loot_revision").is_none());
        assert_eq!(
            query_param("/durability?loot_revision=", "loot_revision").as_deref(),
            Some("")
        );
    }

    #[test]
    fn framing_lengths_are_strict() {
        assert_eq!(parse_content_length(&[b"12"]), Some(12));
        assert_eq!(parse_content_length(&[b" 12 "]), Some(12));
        assert_eq!(parse_content_length(&[b"12", b"12"]), None);
        assert_eq!(parse_content_length(&[b"-1"]), None);
        assert_eq!(parse_content_length(&[b"1.5"]), None);
        assert_eq!(parse_content_length(&[]), None);
    }
}
