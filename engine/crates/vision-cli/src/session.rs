//! The native app's local grind-session owner.
//!
//! The controller starts with the bridge, publishes an explicit empty loot
//! snapshot and a no-active-run stream snapshot, then consumes grind commands.
//! It never reads pixels and never invents loot: a native session has a timer
//! and operator-supplied labels only, so its captured rows stay empty.

use serde_json::{Map, Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use vision_bridge::Bridge;

const MAX_HISTORY: usize = 20;
const POLL_INTERVAL: Duration = Duration::from_millis(100);
static NEXT_SESSION: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone)]
struct Run {
    id: String,
    label: String,
    spot: String,
    target: String,
    goal: i64,
    started_at: f64,
    active: f64,
    running_since: Option<Instant>,
    ended_at: Option<f64>,
}

impl Run {
    fn new(command: &Map<String, Value>, now: f64) -> Self {
        let next = NEXT_SESSION.fetch_add(1, Ordering::Relaxed);
        Self {
            id: format!("native-{next:x}-{:x}", now as u64),
            label: "Native run".to_owned(),
            spot: command
                .get("spot")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            target: command
                .get("target")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            goal: command
                .get("goal")
                .and_then(Value::as_i64)
                .unwrap_or(1)
                .clamp(1, 1_000_000),
            started_at: now,
            active: 0.0,
            running_since: Some(Instant::now()),
            ended_at: None,
        }
    }

    fn running(&self) -> bool {
        self.running_since.is_some()
    }

    fn observed(&self) -> f64 {
        self.active
            + self
                .running_since
                .map(|since| since.elapsed().as_secs_f64())
                .unwrap_or(0.0)
    }

    fn pause(&mut self) {
        if let Some(since) = self.running_since.take() {
            self.active += since.elapsed().as_secs_f64();
        }
    }

    fn resume(&mut self) {
        if self.ended_at.is_none() && self.running_since.is_none() {
            self.running_since = Some(Instant::now());
        }
    }

    fn finish(&mut self, now: f64) {
        self.pause();
        self.ended_at.get_or_insert(now);
    }

    fn spot(&self) -> &str {
        if self.spot.trim().is_empty() {
            "Unspecified spot"
        } else {
            self.spot.trim()
        }
    }
}

/// Pure session state. Keeping it separate from the bridge makes the command
/// transitions and both published shapes testable without a listener.
#[derive(Debug, Default)]
struct SessionState {
    current: Option<Run>,
    history: Vec<Value>,
    revision: u64,
}

impl SessionState {
    fn apply(&mut self, command: &Value, now: f64) {
        let Some(object) = command.as_object() else {
            return;
        };
        match object.get("action").and_then(Value::as_str) {
            Some("start") => {
                if let Some(mut old) = self.current.take()
                    && old.ended_at.is_none()
                {
                    old.finish(now);
                    self.push_history(old, now);
                }
                self.current = Some(Run::new(object, now));
                self.revision += 1;
            }
            Some("pause") => {
                if let Some(run) = self.current.as_mut().filter(|run| run.ended_at.is_none()) {
                    if run.running() {
                        run.pause();
                    } else {
                        run.resume();
                    }
                    self.revision += 1;
                }
            }
            Some("finish") => {
                if let Some(mut run) = self.current.take()
                    && run.ended_at.is_none()
                {
                    run.finish(now);
                    self.push_history(run, now);
                    self.revision += 1;
                }
            }
            _ => {}
        }
    }

    fn push_history(&mut self, run: Run, now: f64) {
        self.history
            .insert(0, summary(&run, false, "Session completed", now));
        self.history.truncate(MAX_HISTORY);
    }

    fn snapshots(&self, now: f64) -> (Value, Value) {
        let current = self.current.as_ref();
        let active = current.is_some_and(|run| run.running() && run.ended_at.is_none());
        let current_summary = current.map(|run| {
            summary(
                run,
                active,
                if active {
                    "Live native timer"
                } else if run.ended_at.is_some() {
                    "Session completed"
                } else {
                    "Manual pause"
                },
                now,
            )
        });
        let run_state = if active {
            "current"
        } else if current.is_some_and(|run| run.ended_at.is_none()) {
            "paused"
        } else if current.is_some() {
            "completed"
        } else {
            "idle"
        };
        let loot = json!({
            "scope": "All recorded loot",
            "available": active,
            "status": run_state,
            "reason": if active { "Live native timer" } else if current.is_some() { "No active native run" } else { "No native run" },
            "updated_at": now,
            "last_capture_at": null,
            "history_id": current.map(|run| run.id.clone()).unwrap_or_default(),
            "summary_revision": self.revision.to_string(),
            "items": [],
            "value": 0,
            "quantity": 0,
            "events": 0,
            "rare": 0,
            "unpriced": 0,
            "priced_types": 0,
            "grind": {
                "current": current_summary,
                "history": self.history,
            },
        });
        let stream = if let Some(run) = current.filter(|run| run.ended_at.is_none()) {
            let observed = run.observed();
            let wall = (now - run.started_at).max(observed);
            let excluded = (wall - observed).max(0.0);
            json!({
                "available": active,
                "status": if active {
                    format!("Observing · {}", run.spot())
                } else {
                    format!("Paused · manual pause · {}", run.spot())
                },
                "value": 0,
                "rate": null,
                "earlyRate": null,
                "time": format!("{} / {}", duration(observed), duration(excluded)),
                "goal": run.target,
                "count": 0,
                "required": run.goal,
                "progress": if run.target.trim().is_empty() { Value::Null } else { json!(0.0) },
                "sessionActive": true,
                "unpriced": 0,
                "latest": [],
                "updatedAt": now,
                "silverGoal": 0,
            })
        } else {
            json!({
                "available": false,
                "status": "No active run",
                "updatedAt": now,
            })
        };
        (loot, stream)
    }
}

fn summary(run: &Run, available: bool, reason: &str, now: f64) -> Value {
    let observed = run.observed();
    let wall = run.ended_at.unwrap_or(now).max(run.started_at) - run.started_at;
    let excluded = (wall - observed).max(0.0);
    json!({
        "id": run.id,
        "label": run.label,
        "spot": run.spot(),
        "started_at": run.started_at,
        "ended_at": run.ended_at,
        "observed_seconds": observed,
        "activity": "Grinding",
        "excluded_seconds": excluded,
        "coverage": if wall > 0.0 { observed / wall } else { 0.0 },
        "available": available,
        "reason": reason,
        "value": 0,
        "silver_hour": null,
        "early_silver_hour": null,
        "units": 0,
        "events": 0,
        "rare": 0,
        "unpriced": 0,
        "priced": 0,
        "items": [],
        "latest": [],
        "target": run.target,
        "target_quantity": 0,
        "goal": run.goal,
        "target_progress": if run.target.trim().is_empty() { Value::Null } else { json!(0.0) },
        "pulse": vec![0; 24],
        "events_since_target": 0,
        "last_target_at": null,
        "silver_goal": 0,
    })
}

fn duration(seconds: f64) -> String {
    let seconds = seconds.max(0.0).floor() as u64;
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        (seconds / 60) % 60,
        seconds % 60
    )
}

fn now_seconds() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs_f64())
        .unwrap_or(0.0)
}

struct LiveSession {
    bridge: Arc<Bridge>,
    state: SessionState,
}

impl LiveSession {
    fn publish(&mut self) {
        let now = now_seconds();
        let (loot, stream) = self.state.snapshots(now);
        self.bridge.update_crafting_loot(loot);
        let _ = self.bridge.set_stream(true, stream);
    }

    fn pump(&mut self) {
        for command in self.bridge.take_grind_commands() {
            self.state.apply(&command, now_seconds());
        }
        self.publish();
    }
}

/// Start the native session owner. The first snapshots are published before
/// this returns, so an immediate `/stream-state` or `/grind-command` sees a
/// ready native app rather than a test-only bridge.
pub fn start(bridge: Arc<Bridge>, running: Arc<AtomicBool>) -> std::io::Result<JoinHandle<()>> {
    let mut live = LiveSession {
        bridge,
        state: SessionState::default(),
    };
    live.publish();
    thread::Builder::new()
        .name("vision-native-session".to_owned())
        .spawn(move || {
            while running.load(Ordering::SeqCst) {
                live.pump();
                thread::sleep(POLL_INTERVAL);
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(action: &str) -> Value {
        json!({
            "id": "command-1",
            "action": action,
            "spot": "Gyfin Underground",
            "target": "Tungrad Ruins Fragment",
            "goal": 20
        })
    }

    #[test]
    fn a_native_start_publishes_labels_and_zero_loot() {
        let mut state = SessionState::default();
        state.apply(&command("start"), 100.0);
        let (loot, stream) = state.snapshots(101.0);
        assert_eq!(stream["available"], json!(true));
        assert_eq!(stream["goal"], json!("Tungrad Ruins Fragment"));
        assert_eq!(stream["required"], json!(20));
        assert_eq!(stream["sessionActive"], json!(true));
        assert_eq!(loot["available"], json!(true));
        assert_eq!(loot["items"], json!([]));
        assert_eq!(loot["grind"]["current"]["spot"], json!("Gyfin Underground"));
        assert_eq!(loot["grind"]["current"]["units"], json!(0));
    }

    #[test]
    fn pause_finish_and_restart_preserve_history() {
        let mut state = SessionState::default();
        state.apply(&command("start"), 100.0);
        state.apply(&command("pause"), 102.0);
        let (_, paused) = state.snapshots(103.0);
        assert_eq!(paused["available"], json!(false));
        assert!(
            paused["status"]
                .as_str()
                .unwrap()
                .starts_with("Paused · manual pause")
        );
        state.apply(&command("pause"), 104.0);
        let (_, resumed) = state.snapshots(105.0);
        assert_eq!(resumed["available"], json!(true));
        state.apply(&command("finish"), 106.0);
        let (loot, ended) = state.snapshots(107.0);
        assert_eq!(ended["available"], json!(false));
        assert_eq!(ended["status"], json!("No active run"));
        assert_eq!(loot["grind"]["history"].as_array().unwrap().len(), 1);
        assert_eq!(loot["grind"]["current"], Value::Null);
        state.apply(&command("start"), 108.0);
        let (loot, stream) = state.snapshots(109.0);
        assert_eq!(stream["available"], json!(true));
        assert_eq!(loot["grind"]["history"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn an_empty_command_does_not_start_a_session() {
        let mut state = SessionState::default();
        state.apply(&json!({}), 100.0);
        let (loot, stream) = state.snapshots(101.0);
        assert_eq!(stream["status"], json!("No active run"));
        assert_eq!(loot["status"], json!("idle"));
        assert_eq!(loot["items"], json!([]));
    }
}
