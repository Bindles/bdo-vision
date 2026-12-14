//! The P2 localhost bridge for the shipped BDO Vision planner.
//!
//! This crate ports the transport and the state-owned part of
//! `desktop/planner_bridge.py`: the exact Host/Origin rules, the protective
//! headers and CSP, `GET /durability`, `GET /health`, the static planner and
//! Fairy pages, the read-only snapshots, `POST /ack`, `POST /show` and the
//! craft-panel event stream.
//!
//! P3 domain routes are served from the local profile through
//! `vision-planners`: cached market prices, activity/grind, craft models and
//! quotes, Workerman jobs and gear backup validation. P5 adds the native OBS
//! page, grind command queue, one-shot CP reader and bounded equipment OCR/sweep
//! jobs. Every registry route is served; a failed read publishes an explicit
//! rejection/error rather than inventing a value. The inventory is in
//! `routes.rs`; the worker is in `live.rs`.
//!
//! Security model: loopback only, one request per connection, a bounded
//! thread pool, a strict HTTP/1.x parser, exact paired Host/Origin values,
//! `Sec-Fetch-Site: cross-site` refusal, bounded bodies and JSON, and no
//! database or filesystem path supplied by the request.

mod app;
mod live;
mod routes;
mod server;

pub use routes::{RouteSpec, route_specs};

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use thiserror::Error;
use unicode_casefold::UnicodeCaseFold;
use vision_store::ProfileLock;

/// The shipped port search order (`PORTS = range(7283, 7293)`).
pub const DEFAULT_PORTS: &[u16] = &[7283, 7284, 7285, 7286, 7287, 7288, 7289, 7290, 7291, 7292];
/// `/health` and the initial `/durability` payload.
pub const BRIDGE_VERSION: u64 = 13;
/// The Python `send()` payload uses 12 for backward compatibility.
pub const SEND_BRIDGE_VERSION: u64 = 12;
/// At most eight concurrent request workers, as the shipped bridge reserves.
pub const MAX_WORKERS: usize = 8;
/// The stable app identity used by `storage.focus_existing`.
pub const APP_ID: &str = "bdo-vision";

#[derive(Debug, Error)]
pub enum BridgeError {
    #[error("all local bridge ports are busy: {0}")]
    PortsBusy(String),
    #[error("invalid bridge configuration: {0}")]
    Config(String),
    #[error("invalid bridge state: {0}")]
    State(String),
    #[error("capture profile is unavailable: {0}")]
    Capture(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

#[derive(Debug, Clone)]
pub struct BridgeConfig {
    /// The legacy planner HTML served at `/` and `/planner`.
    pub planner: PathBuf,
    pub current: i64,
    pub maximum: i64,
    pub seconds_per_craft: f64,
    /// Ports tried in order. `0` asks the OS for an ephemeral port.
    pub ports: Vec<u16>,
    /// The non-reversible profile fingerprint reported by `/health`.
    pub profile_id: String,
    /// Profile root for the local SQLite history, gear backup and Workerman
    /// cache. `None` keeps every domain route at its explicit unavailable
    /// answer instead of guessing a path.
    pub profile: Option<PathBuf>,
    pub app_version: String,
}

impl BridgeConfig {
    pub fn new(planner: impl Into<PathBuf>) -> Self {
        Self {
            planner: planner.into(),
            current: 1000,
            maximum: 3000,
            seconds_per_craft: 1.0,
            ports: DEFAULT_PORTS.to_vec(),
            profile_id: String::new(),
            profile: None,
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
        }
    }
}

/// One accepted tool reading. `None` keeps the `/durability` field out of the
/// payload, exactly as `send(crafting_loot=None, guild_quest=None)` does.
#[derive(Debug, Clone)]
pub struct Reading {
    pub current: i64,
    pub maximum: i64,
    pub seconds_per_craft: f64,
    pub observed_at: Option<f64>,
    pub session_id: Option<String>,
    pub source: Option<String>,
    pub crafting_loot: Option<Value>,
    pub guild_quest: Option<Map<String, Value>>,
}

impl Reading {
    pub fn new(current: i64, maximum: i64, seconds_per_craft: f64) -> Self {
        Self {
            current,
            maximum,
            seconds_per_craft,
            observed_at: None,
            session_id: None,
            source: None,
            crafting_loot: None,
            guild_quest: None,
        }
    }
}

const GUILD_RECEIPT_KEYS: &[&str] = &[
    "current",
    "target",
    "label",
    "objective",
    "last_at",
    "complete",
    "completion_at",
    "completion_basis",
];
const COMPANION_KEYS: &[&str] = &[
    "remaining",
    "maximum",
    "seconds",
    "running",
    "has_reading",
    "updated_at",
    "observed_at",
    "name",
    "source",
    "session_id",
    "lite",
];
const TOOL_KEYS: &[&str] = &[
    "stage",
    "title",
    "detail",
    "tools",
    "active_id",
    "unreadable",
    "last_read_at",
    "scans",
    "ocr_calls",
    "cache_hits",
    "last_seconds",
    "revision",
    "recent",
];
const GUILD_KEYS: &[&str] = &[
    "current",
    "target",
    "label",
    "objective",
    "available",
    "last_at",
    "percent",
    "remaining",
    "eta",
    "complete",
    "reason",
    "enabled",
    "threshold",
    "completion_at",
    "completion_seen_at",
    "completion_basis",
    "completion_evidence",
    "read_stage",
    "next_action",
    "read_attempts",
    "last_read_seconds",
    "reminder",
];

struct State {
    signal: u64,
    ack_signal: u64,
    ack_at: f64,
    data: Map<String, Value>,
    companion: Value,
    guild_status: Value,
    tool_status: Value,
    cp_reading: Value,
    cp_plan: Value,
    stream_enabled: bool,
    stream_snapshot: Value,
    show_requested: bool,
    craft_panel_request: Option<Value>,
    craft_panel_result: Option<Value>,
    craft_stream_token: Option<String>,
    inventory_snapshot: Value,
}

/// The bounded command/job side of the live routes. `commands` is the Python
/// compatibility queue (grind commands and CP requests). A CP request has one
/// owner: whichever of the internal worker or `take_commands` claims it first.
/// The worker removes the command when it claims it; `take_commands` clears
/// `cp_pending` when it returns the request to an external consumer.
pub(crate) struct LiveState {
    pub(crate) commands: Vec<Value>,
    pub(crate) cp_request_at: Option<Instant>,
    pub(crate) cp_pending: Option<String>,
    pub(crate) gear_job: Option<Value>,
    pub(crate) gear_busy: bool,
    pub(crate) gear_request: Option<Vec<Value>>,
    pub(crate) ocr_paused: bool,
}

pub(crate) struct Shared {
    pub(crate) config: BridgeConfig,
    pub(crate) instance_id: String,
    pub(crate) port: u16,
    pub(crate) base_url: String,
    pub(crate) state: Mutex<State>,
    pub(crate) live: Mutex<LiveState>,
    pub(crate) live_wake: std::sync::Condvar,
    /// Stop flag for the explicit equipment sweep, as Python's `gear_stop`.
    pub(crate) gear_cancel: AtomicBool,
    /// Serializes gear backup reads/writes, as Python's `gear_store_lock` does.
    pub(crate) gear_lock: Mutex<()>,
    /// The profile ownership held by an in-process capture producer. Domain
    /// writes skip their per-request lock while this bridge already owns it;
    /// otherwise they would refuse their own capture process.
    pub(crate) capture_lock: Mutex<Option<ProfileLock>>,
    /// Short-lived local-ledger view for the one-second control-center poll.
    /// Capture writes are external, so this is invalidated by age, not events.
    pub(crate) loot_cache: Mutex<Option<(Instant, Value)>>,
    pub(crate) shutdown: AtomicBool,
    pub(crate) active: AtomicUsize,
}

impl Shared {
    pub(crate) fn lock(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn health(&self) -> Value {
        let state = self.lock();
        json!({
            "ok": true,
            "bridge_version": BRIDGE_VERSION,
            "app_version": self.config.app_version,
            "instance_id": self.instance_id,
            "signal": state.signal,
            "last_ack_signal": state.ack_signal,
            "last_ack_at": state.ack_at,
            "port": self.port,
            "planner_exists": self.config.planner.is_file(),
            "app_id": APP_ID,
            "pid": std::process::id(),
            "profile_id": self.config.profile_id,
        })
    }

    pub(crate) fn durability(&self, loot_revision: Option<&str>) -> Value {
        let state = self.lock();
        let mut value = state.data.clone();
        value.insert("companion".to_owned(), state.companion.clone());
        value.insert(
            "craft_panel_request".to_owned(),
            state.craft_panel_request.clone().unwrap_or(Value::Null),
        );
        value.insert(
            "inventory_snapshot".to_owned(),
            state.inventory_snapshot.clone(),
        );
        value.insert("guild_status".to_owned(), state.guild_status.clone());

        if let Some(revision) = loot_revision.filter(|revision| !revision.is_empty())
            && let Some(shared) = value.get("crafting_loot")
            && shared
                .get("summary_revision")
                .and_then(Value::as_str)
                .is_some_and(|saved| saved == revision)
            && let Some(map) = shared.as_object()
        {
            let mut slim = map.clone();
            slim.remove("items");
            slim.insert("items_unchanged".to_owned(), Value::Bool(true));
            value.insert("crafting_loot".to_owned(), Value::Object(slim));
        }
        Value::Object(value)
    }

    pub(crate) fn tool_status(&self) -> Value {
        self.lock().tool_status.clone()
    }

    /// True while this process's capture producer owns the profile lock.
    pub(crate) fn owns_capture(&self) -> bool {
        self.capture_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .is_some()
    }

    pub(crate) fn guild_status(&self) -> Value {
        self.lock().guild_status.clone()
    }

    pub(crate) fn cp_reading(&self) -> Value {
        self.lock().cp_reading.clone()
    }

    pub(crate) fn set_cp_reading(&self, reading: Value) {
        self.lock().cp_reading = reading;
    }

    pub(crate) fn cp_plan(&self) -> Value {
        let plan = self.lock().cp_plan.clone();
        json!({ "plan": plan })
    }

    pub(crate) fn profile(&self) -> Option<&Path> {
        self.config.profile.as_deref()
    }

    /// The profile history file, only when it already exists. Domain routes must
    /// never create a database just because a browser asked a question.
    pub(crate) fn history_path(&self) -> Option<PathBuf> {
        let path = self.profile()?.join("loot-history.sqlite3");
        path.is_file().then_some(path)
    }

    pub(crate) fn crafting_loot(&self) -> Option<Value> {
        self.lock().data.get("crafting_loot").cloned()
    }

    pub(crate) fn craft_panel_request(&self) -> Option<Value> {
        self.lock().craft_panel_request.clone()
    }

    pub(crate) fn craft_panel_result(&self) -> Option<Value> {
        self.lock().craft_panel_result.clone()
    }

    /// Store the validated browser reply and mark its request as started, as
    /// Python's `craft_panel_result` packet does. The native panel polls this
    /// exact `{id, at, result}` shape.
    pub(crate) fn accept_craft_panel_result(&self, id: &str, result: Value) -> bool {
        let mut state = self.lock();
        let Some(request) = state.craft_panel_request.as_mut() else {
            return false;
        };
        if request.get("id").and_then(Value::as_str) != Some(id) {
            return false;
        }
        request["start"] = Value::Bool(false);
        state.craft_panel_result = Some(json!({
            "id": id,
            "at": now_seconds(),
            "result": result,
        }));
        true
    }

    pub(crate) fn stream_state(&self) -> Option<Value> {
        let state = self.lock();
        state.stream_enabled.then(|| state.stream_snapshot.clone())
    }

    pub(crate) fn acknowledge(&self, instance_id: &str, signal: u64) -> bool {
        let mut state = self.lock();
        if instance_id != self.instance_id || signal == 0 || signal > state.signal {
            return false;
        }
        state.ack_signal = state.ack_signal.max(signal);
        state.ack_at = now_seconds();
        true
    }

    pub(crate) fn request_show(&self, instance_id: &str) -> bool {
        let mut state = self.lock();
        if instance_id != self.instance_id {
            return false;
        }
        state.show_requested = true;
        true
    }

    /// Assign a new stream owner. The previous SSE loop observes the changed
    /// token and closes, as Python's `craft_stream_token` takeover does.
    pub(crate) fn begin_craft_stream(&self) -> String {
        let token = new_instance_id();
        self.lock().craft_stream_token = Some(token.clone());
        token
    }

    pub(crate) fn craft_stream_current(&self, token: &str) -> bool {
        self.lock().craft_stream_token.as_deref() == Some(token)
    }

    pub(crate) fn craft_event(&self) -> (String, Value) {
        let state = self.lock();
        let request = state.craft_panel_request.clone().unwrap_or(Value::Null);
        let id = request
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("ready")
            .to_owned();
        (
            id,
            json!({
                "instance_id": self.instance_id,
                "craft_panel_request": request,
            }),
        )
    }
}

/// A running loopback bridge. Dropping it closes the listener and asks open
/// request threads to return.
pub struct Bridge {
    shared: Arc<Shared>,
    accept_thread: Mutex<Option<JoinHandle<()>>>,
}

impl Bridge {
    pub fn start(config: BridgeConfig) -> Result<Self, BridgeError> {
        Self::start_with_capture(config, None)
    }

    /// Start the bridge with an optional capture producer already owning the
    /// profile. The lock is taken before the listener starts, so no request can
    /// slip in, take the profile and make the producer fail to start.
    pub fn start_with_capture(
        mut config: BridgeConfig,
        capture_profile: Option<&Path>,
    ) -> Result<Self, BridgeError> {
        if config.ports.is_empty() {
            return Err(BridgeError::Config("no ports were configured".to_owned()));
        }
        if !config.seconds_per_craft.is_finite() {
            return Err(BridgeError::Config(
                "seconds_per_craft must be finite".to_owned(),
            ));
        }
        if let Some(capture) = capture_profile {
            if let Some(profile) = config.profile.as_deref() {
                if normalized_path(capture) != normalized_path(profile) {
                    return Err(BridgeError::Config(
                        "capture profile must match the bridge profile".to_owned(),
                    ));
                }
            } else {
                config.profile = Some(capture.to_path_buf());
            }
        }
        let capture = match capture_profile {
            Some(root) => Some(
                ProfileLock::acquire(root)
                    .map_err(|error| BridgeError::Capture(error.to_string()))?,
            ),
            None => None,
        };

        let mut listener = None;
        let mut last_error = String::new();
        for port in &config.ports {
            match TcpListener::bind((Ipv4Addr::LOCALHOST, *port)) {
                Ok(bound) => {
                    listener = Some(bound);
                    break;
                }
                Err(error) => last_error = error.to_string(),
            }
        }
        let listener = listener.ok_or_else(|| {
            BridgeError::PortsBusy(format!(
                "{} (last error: {last_error})",
                config
                    .ports
                    .iter()
                    .map(u16::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            ))
        })?;
        let port = listener.local_addr()?.port();
        let base_url = format!("http://127.0.0.1:{port}");
        let instance_id = new_instance_id();

        let initial_data = initial_durability(&config, &instance_id);
        let shared = Arc::new(Shared {
            config,
            instance_id,
            port,
            base_url,
            state: Mutex::new(State {
                signal: 0,
                ack_signal: 0,
                ack_at: 0.0,
                data: initial_data,
                companion: json!({}),
                guild_status: json!({
                    "enabled": false,
                    "available": false,
                    "current": null,
                    "target": null,
                }),
                tool_status: json!({
                    "stage": "idle",
                    "title": "Waiting for the native reader",
                    "tools": [],
                }),
                cp_reading: json!({
                    "stage": "idle",
                    "message": "No CP snapshot requested",
                }),
                cp_plan: json!({}),
                stream_enabled: false,
                stream_snapshot: json!({}),
                show_requested: false,
                craft_panel_request: None,
                craft_panel_result: None,
                craft_stream_token: None,
                inventory_snapshot: json!({}),
            }),
            live: Mutex::new(LiveState {
                commands: Vec::new(),
                cp_request_at: None,
                cp_pending: None,
                gear_job: None,
                gear_busy: false,
                gear_request: None,
                ocr_paused: false,
            }),
            live_wake: std::sync::Condvar::new(),
            gear_cancel: AtomicBool::new(false),
            gear_lock: Mutex::new(()),
            capture_lock: Mutex::new(capture),
            loot_cache: Mutex::new(None),
            shutdown: AtomicBool::new(false),
            active: AtomicUsize::new(0),
        });

        let live_shared = Arc::clone(&shared);
        thread::Builder::new()
            .name("vision-live-reader".to_owned())
            .spawn(move || live::worker(live_shared))?;

        let accept_shared = Arc::clone(&shared);
        let handle = thread::Builder::new()
            .name("vision-bridge-accept".to_owned())
            .spawn(move || server::accept_loop(listener, accept_shared))?;

        Ok(Self {
            shared,
            accept_thread: Mutex::new(Some(handle)),
        })
    }

    pub fn port(&self) -> u16 {
        self.shared.port
    }

    pub fn base_url(&self) -> &str {
        &self.shared.base_url
    }

    pub fn instance_id(&self) -> &str {
        &self.shared.instance_id
    }

    /// Number of request workers currently alive. Used by diagnostics and the
    /// worker-limit regression; it is not exposed over HTTP.
    pub fn active_connections(&self) -> usize {
        self.shared.active.load(Ordering::Acquire)
    }

    pub fn owns_capture(&self) -> bool {
        self.shared.owns_capture()
    }

    pub fn health(&self) -> Value {
        self.shared.health()
    }

    /// The latest filtered `/tool-reader` status. The desktop shell reads this
    /// snapshot on the UI thread; it never touches capture directly.
    pub fn tool_status(&self) -> Value {
        self.shared.tool_status()
    }

    /// Accept one reading. Invalid receipts and non-finite times are rejected
    /// before the signal changes, so a failed publish cannot skip an event.
    pub fn publish_reading(&self, reading: Reading) -> Result<Value, BridgeError> {
        if !reading.seconds_per_craft.is_finite() {
            return Err(BridgeError::State(
                "seconds_per_craft must be finite".to_owned(),
            ));
        }
        // Python treats a zero timestamp as "not supplied" (`observed_at or
        // time.time()`), so preserve that compatibility instead of dating an
        // event at the Unix epoch.
        let observed_at = reading
            .observed_at
            .filter(|value| *value != 0.0)
            .unwrap_or_else(now_seconds);
        if !observed_at.is_finite() {
            return Err(BridgeError::State("observed_at must be finite".to_owned()));
        }
        let session_id = bounded_text(reading.session_id.unwrap_or_default(), 256, "session_id")?;
        let source = bounded_text(
            reading.source.unwrap_or_else(|| "manual".to_owned()),
            64,
            "source",
        )?;
        let guild_quest = match reading.guild_quest {
            Some(quest) => Some(filter_status(&quest, GUILD_RECEIPT_KEYS, 2_000)?),
            None => None,
        };

        let mut state = self.shared.lock();
        state.signal += 1;
        let mut data = durability_payload(PayloadValues {
            current: reading.current,
            maximum: reading.maximum,
            seconds_per_craft: reading.seconds_per_craft,
            signal: state.signal,
            sent_at: json!(now_seconds()),
            observed_at: json!(observed_at),
            instance_id: &self.shared.instance_id,
            session_id: &session_id,
            source: Some(&source),
            bridge_version: SEND_BRIDGE_VERSION,
        });
        if let Some(loot) = reading.crafting_loot {
            data.insert("crafting_loot".to_owned(), loot);
        }
        if let Some(quest) = guild_quest {
            data.insert("guild_quest".to_owned(), quest);
        }
        state.data = data;
        Ok(Value::Object(state.data.clone()))
    }

    pub fn update_companion_status(&self, status: &Map<String, Value>) -> Result<(), BridgeError> {
        let value = filter_status(status, COMPANION_KEYS, 1_500)?;
        self.shared.lock().companion = value;
        Ok(())
    }

    pub fn update_tool_status(&self, status: &Map<String, Value>) -> Result<(), BridgeError> {
        let value = filter_status(status, TOOL_KEYS, 16_000)?;
        self.shared.lock().tool_status = value;
        Ok(())
    }

    pub fn update_guild_status(&self, status: &Map<String, Value>) -> Result<(), BridgeError> {
        let value = filter_status(status, GUILD_KEYS, 4_000)?;
        self.shared.lock().guild_status = value;
        Ok(())
    }

    pub fn set_cp_reading(&self, reading: Value) -> Result<(), BridgeError> {
        require_object(&reading, "cp reading")?;
        self.shared.lock().cp_reading = reading;
        Ok(())
    }

    pub fn set_cp_plan(&self, plan: Value) -> Result<(), BridgeError> {
        require_object(&plan, "cp plan")?;
        self.shared.lock().cp_plan = plan;
        Ok(())
    }

    pub fn set_inventory_snapshot(&self, snapshot: Value) -> Result<(), BridgeError> {
        require_object(&snapshot, "inventory snapshot")?;
        self.shared.lock().inventory_snapshot = snapshot;
        Ok(())
    }

    pub fn set_stream(&self, enabled: bool, snapshot: Value) -> Result<(), BridgeError> {
        require_object(&snapshot, "stream snapshot")?;
        let mut state = self.shared.lock();
        state.stream_enabled = enabled;
        state.stream_snapshot = snapshot;
        Ok(())
    }

    /// Read and clear the Python-compatible control queue. The bridge worker
    /// may already have claimed a CP request; grind commands are left for the
    /// native app that owns session state, exactly as `PlannerBridge.consume_commands`.
    pub fn take_commands(&self) -> Vec<Value> {
        live::take_commands(&self.shared)
    }

    /// Take only grind commands; a CP request stays owned by the bridge worker.
    /// The native session controller uses this so it cannot race `/cp-read`.
    pub fn take_grind_commands(&self) -> Vec<Value> {
        live::take_grind_commands(&self.shared)
    }

    /// Mirror Python's `ocr_paused` switch. Enabling Lite Use also cancels an
    /// in-flight explicit sweep instead of letting it finish in the background.
    pub fn set_ocr_paused(&self, paused: bool) {
        live::set_ocr_paused(&self.shared, paused);
    }

    pub fn ocr_paused(&self) -> bool {
        live::ocr_paused(&self.shared)
    }

    /// Create a validated browser panel request, as `request_craft_panel` does:
    /// the recipe must exist, the body is bounded, and the identity/created
    /// stamp are chosen by the bridge rather than the caller.
    pub fn request_craft_panel(&self, body: &Map<String, Value>) -> Result<String, BridgeError> {
        let Some(recipe) = body.get("recipe").and_then(Value::as_str) else {
            return Err(BridgeError::State("Unknown recipe".to_owned()));
        };
        if vision_planners::craft::recipe(recipe).is_none() {
            return Err(BridgeError::State("Unknown recipe".to_owned()));
        }
        let mut request = body.clone();
        let id = new_instance_id();
        request.insert("id".to_owned(), Value::String(id.clone()));
        request.insert("created".to_owned(), json!(now_seconds()));
        self.set_craft_panel_request(Some(Value::Object(request)))?;
        Ok(id)
    }

    pub fn set_craft_panel_request(&self, request: Option<Value>) -> Result<(), BridgeError> {
        if let Some(value) = &request {
            require_object(value, "craft panel request")?;
            let size = serde_json::to_vec(value)?.len();
            if size > 4_000 {
                return Err(BridgeError::State(
                    "craft panel request exceeds 4000 bytes".to_owned(),
                ));
            }
        }
        let mut state = self.shared.lock();
        state.craft_panel_request = request;
        state.craft_panel_result = None;
        Ok(())
    }

    /// The last validated browser reply, or `None` until one is accepted.
    pub fn craft_panel_result(&self) -> Option<Value> {
        self.shared.craft_panel_result()
    }

    /// Replace the optional shared-loot snapshot without advancing the craft
    /// signal, matching Python's `update_crafting_loot`.
    pub fn update_crafting_loot(&self, snapshot: Value) {
        self.shared
            .lock()
            .data
            .insert("crafting_loot".to_owned(), snapshot);
    }

    /// Remove the optional shared-loot snapshot immediately, matching Python's
    /// `clear_crafting_loot`; the next craft reading stays untouched.
    pub fn clear_crafting_loot(&self) {
        self.shared.lock().data.remove("crafting_loot");
    }

    pub fn take_show_request(&self) -> bool {
        let mut state = self.shared.lock();
        let requested = state.show_requested;
        state.show_requested = false;
        requested
    }

    /// Stop the listener and wait briefly for request workers to leave.
    pub fn shutdown(&self) {
        if self.shared.shutdown.swap(true, Ordering::SeqCst) {
            return;
        }
        self.shared.gear_cancel.store(true, Ordering::SeqCst);
        self.shared.live_wake.notify_all();
        if let Some(handle) = self
            .accept_thread
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
        {
            let _ = handle.join();
        }
        for _ in 0..100 {
            if self.shared.active.load(Ordering::Acquire) == 0 {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct PayloadValues<'a> {
    current: i64,
    maximum: i64,
    seconds_per_craft: f64,
    signal: u64,
    sent_at: Value,
    observed_at: Value,
    instance_id: &'a str,
    session_id: &'a str,
    source: Option<&'a str>,
    bridge_version: u64,
}

fn durability_payload(values: PayloadValues<'_>) -> Map<String, Value> {
    let mut data = Map::new();
    data.insert("current".to_owned(), json!(values.current));
    data.insert("maximum".to_owned(), json!(values.maximum));
    data.insert(
        "seconds_per_craft".to_owned(),
        json!(values.seconds_per_craft),
    );
    data.insert("signal".to_owned(), json!(values.signal));
    data.insert("sent_at".to_owned(), values.sent_at);
    data.insert("observed_at".to_owned(), values.observed_at);
    data.insert("instance_id".to_owned(), json!(values.instance_id));
    data.insert("session_id".to_owned(), json!(values.session_id));
    data.insert("bridge_version".to_owned(), json!(values.bridge_version));
    if let Some(source) = values.source {
        data.insert("source".to_owned(), json!(source));
    }
    data
}

fn initial_durability(config: &BridgeConfig, instance_id: &str) -> Map<String, Value> {
    durability_payload(PayloadValues {
        current: config.current,
        maximum: config.maximum,
        seconds_per_craft: config.seconds_per_craft,
        signal: 0,
        sent_at: json!(0),
        observed_at: json!(0),
        instance_id,
        session_id: "",
        source: None,
        bridge_version: BRIDGE_VERSION,
    })
}

fn filter_status(
    status: &Map<String, Value>,
    keys: &[&str],
    limit: usize,
) -> Result<Value, BridgeError> {
    let mut filtered = Map::new();
    for key in keys {
        if let Some(value) = status.get(*key) {
            filtered.insert((*key).to_owned(), value.clone());
        }
    }
    let value = Value::Object(filtered);
    let size = serde_json::to_vec(&value)?.len();
    if size > limit {
        return Err(BridgeError::State(format!(
            "bridge status exceeds {limit} bytes"
        )));
    }
    Ok(value)
}

fn bounded_text(text: String, limit: usize, what: &str) -> Result<String, BridgeError> {
    if text.len() > limit {
        return Err(BridgeError::State(format!("{what} exceeds {limit} bytes")));
    }
    Ok(text)
}

fn require_object(value: &Value, what: &str) -> Result<(), BridgeError> {
    if value.is_object() {
        Ok(())
    } else {
        Err(BridgeError::State(format!("{what} must be a JSON object")))
    }
}

fn normalized_path(path: &Path) -> String {
    let resolved = std::fs::canonicalize(path)
        .or_else(|_| std::path::absolute(path))
        .unwrap_or_else(|_| path.to_path_buf());
    fold_profile_path(&resolved.to_string_lossy())
}

/// The Python `storage.profile_id`: SHA-256 of the resolved path, case-folded,
/// first 20 hexadecimal characters. The path itself never reaches `/health`.
pub fn profile_id(root: &Path) -> String {
    let resolved = std::fs::canonicalize(root)
        .or_else(|_| std::path::absolute(root))
        .unwrap_or_else(|_| root.to_path_buf());
    let normalized = fold_profile_path(&resolved.to_string_lossy());
    let digest = Sha256::digest(normalized.as_bytes());
    hex(&digest)[..20].to_owned()
}

/// Strip the Windows verbatim prefix and apply Unicode case folding, matching
/// Python's `str(Path.resolve()).casefold()`. The UNC form keeps both leading
/// backslashes; a plain verbatim drive path drops only the `\\?\` prefix.
fn fold_profile_path(path: &str) -> String {
    let normalized = if let Some(rest) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = path.strip_prefix(r"\\?\") {
        rest.to_owned()
    } else {
        path.to_owned()
    };
    normalized.case_fold().collect()
}

fn new_instance_id() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let mut hasher = Sha256::new();
    hasher.update(std::process::id().to_le_bytes());
    hasher.update(now_nanos().to_le_bytes());
    hasher.update(COUNTER.fetch_add(1, Ordering::Relaxed).to_le_bytes());
    hex(&hasher.finalize())[..32].to_owned()
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(text, "{byte:02x}");
    }
    text
}

fn now_seconds() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs_f64())
        .unwrap_or(0.0)
}

fn now_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_ids_are_stable_short_and_path_free() {
        let folder = tempfile::tempdir().unwrap();
        let first = profile_id(folder.path());
        let second = profile_id(folder.path());
        assert_eq!(first, second);
        assert_eq!(first.len(), 20);
        assert!(first.bytes().all(|byte| byte.is_ascii_hexdigit()));

        let other = tempfile::tempdir().unwrap();
        assert_ne!(first, profile_id(other.path()));
        assert!(!first.contains(folder.path().to_string_lossy().as_ref()));
    }

    #[test]
    fn instance_ids_are_unique_and_hex() {
        let first = new_instance_id();
        let second = new_instance_id();
        assert_ne!(first, second);
        assert_eq!(first.len(), 32);
        assert!(first.bytes().all(|byte| byte.is_ascii_hexdigit()));
    }

    #[test]
    fn profile_folding_matches_python_unc_and_casefold_rules() {
        assert_eq!(
            fold_profile_path(r"\\?\UNC\Server\Share"),
            r"\\server\share"
        );
        assert_eq!(fold_profile_path(r"\\?\C:\Temp\Straße"), r"c:\temp\strasse");
    }

    #[test]
    fn filters_keep_only_the_python_keys_and_reject_oversized_state() {
        let mut status = Map::new();
        status.insert("remaining".to_owned(), json!(90));
        status.insert("image".to_owned(), json!("never exposed"));
        let filtered = filter_status(&status, COMPANION_KEYS, 1_500).unwrap();
        assert_eq!(filtered["remaining"], json!(90));
        assert!(filtered.get("image").is_none());

        let mut huge = Map::new();
        huge.insert("detail".to_owned(), json!("x".repeat(17_000)));
        assert!(filter_status(&huge, TOOL_KEYS, 16_000).is_err());

        let mut companion = Map::new();
        companion.insert("name".to_owned(), json!("x".repeat(1_600)));
        assert!(filter_status(&companion, COMPANION_KEYS, 1_500).is_err());

        let mut guild = Map::new();
        guild.insert("objective".to_owned(), json!("x".repeat(5_000)));
        assert!(filter_status(&guild, GUILD_KEYS, 4_000).is_err());
    }

    #[test]
    fn nonfinite_readings_do_not_advance_the_signal() {
        let folder = tempfile::tempdir().unwrap();
        let planner = folder.path().join("planner.html");
        std::fs::write(&planner, "planner").unwrap();
        let mut config = BridgeConfig::new(&planner);
        config.ports = vec![0];
        let bridge = Bridge::start(config).unwrap();
        let before = bridge.health()["signal"].clone();
        let mut reading = Reading::new(1, 2, f64::NAN);
        reading.source = Some("ocr".to_owned());
        assert!(bridge.publish_reading(reading).is_err());
        assert_eq!(bridge.health()["signal"], before);
    }

    #[test]
    fn show_requests_are_instance_bound_and_consumed_once() {
        let folder = tempfile::tempdir().unwrap();
        let planner = folder.path().join("planner.html");
        std::fs::write(&planner, "planner").unwrap();
        let mut config = BridgeConfig::new(&planner);
        config.ports = vec![0];
        let bridge = Bridge::start(config).unwrap();
        let id = bridge.instance_id().to_owned();
        assert!(!bridge.take_show_request());
        assert!(!bridge.shared.request_show("not-this-instance"));
        assert!(!bridge.take_show_request());
        assert!(bridge.shared.request_show(&id));
        assert!(bridge.take_show_request());
        assert!(!bridge.take_show_request());
    }
}
