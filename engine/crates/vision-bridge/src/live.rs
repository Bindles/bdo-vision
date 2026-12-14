//! Live reader routes: `/stream`, the grind command queue, one-shot CP reads
//! and the bounded equipment OCR jobs.
//!
//! HTTP threads never capture or OCR. `/grind-command` and `/cp-read` only
//! validate and enqueue; the single live worker owns capture. `/gear/ocr` is
//! synchronous by contract, but it holds an exclusive reader gate so it cannot
//! overlap a CP read or a sweep. Every failure removes the pending state and
//! publishes an explicit rejection; no reader invents a value for a missed read.

use crate::{Shared, new_instance_id, now_seconds};
use serde_json::{Map, Value, json};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use vision_readers::{Error as ReaderError, cp, gear, sweep};

/// The exact Python `/stream` page. Markup and script are the same assets the
/// Python app reads, embedded by the native binary at compile time.
pub(crate) fn stream_page() -> String {
    include_str!("../../../../desktop/assets/stream-overlay.html").replace(
        "<!-- stream-overlay.js -->",
        include_str!("../../../../desktop/assets/stream-overlay.js"),
    )
}

pub(crate) type Reply = Result<Value, (u16, &'static str)>;

fn python_str(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => "None".to_owned(),
        Value::Bool(true) => "True".to_owned(),
        Value::Bool(false) => "False".to_owned(),
        Value::Number(number) => number.to_string(),
        other => other.to_string(),
    }
}

fn trimmed_100(value: &Value) -> String {
    python_str(value)
        .trim()
        .chars()
        .take(100)
        .collect::<String>()
}

fn python_int(value: &Value) -> Option<i64> {
    match value {
        Value::Bool(value) => Some(i64::from(*value)),
        Value::Number(number) => number
            .as_i64()
            .or_else(|| number.as_f64().map(|value| value.trunc() as i64)),
        Value::String(value) => value.trim().parse::<i64>().ok(),
        _ => None,
    }
}

/// `POST /grind-command`: the Python route only queues after checking the
/// instance, optional sharing and its exact action/goal bounds.
pub(crate) fn queue_grind(shared: &Shared, body: &Map<String, Value>) -> Reply {
    if body.get("instance_id").and_then(Value::as_str) != Some(shared.instance_id.as_str()) {
        return Err((409, "Unknown instance"));
    }
    if shared.crafting_loot().is_none() {
        return Err((403, "Optional loot sharing is off"));
    }
    let Some(action) = body.get("action").and_then(Value::as_str) else {
        return Err((400, "Invalid price or acknowledgment"));
    };
    if !matches!(action, "start" | "pause" | "finish") {
        return Err((400, "Invalid price or acknowledgment"));
    }
    let Some(goal) = body.get("goal").map_or(Some(1), python_int) else {
        return Err((400, "Invalid price or acknowledgment"));
    };
    if !(1..=1_000_000).contains(&goal) {
        return Err((400, "Invalid price or acknowledgment"));
    }
    let command = json!({
        "id": new_instance_id(),
        "action": action,
        "spot": body.get("spot").map_or_else(String::new, trimmed_100),
        "target": body.get("target").map_or_else(String::new, trimmed_100),
        "goal": goal,
    });
    let id = command["id"].as_str().unwrap_or("").to_owned();
    let mut live = shared
        .live
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if live.commands.len() >= 5 {
        return Err((429, "Command pending"));
    }
    live.commands.push(command);
    Ok(json!({"accepted": true, "id": id}))
}

/// `POST /cp-read`: one coherent snapshot request, a 15-second cooldown and a
/// hard queue bound. The actual capture happens in [`worker`].
pub(crate) fn queue_cp(shared: &Shared, body: &Map<String, Value>) -> Reply {
    if body.get("instance_id").and_then(Value::as_str) != Some(shared.instance_id.as_str()) {
        return Err((409, "Unknown instance"));
    }
    // Keep state before `live` as the one lock order. A concurrent command or
    // worker publication must not form a state/live cycle.
    let reading = shared.cp_reading();
    let mut live = shared
        .live
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if live.ocr_paused {
        return Err((
            403,
            "Lite Use stops extra OCR; disable it for a CP snapshot",
        ));
    }
    let waiting = reading.get("stage").and_then(Value::as_str) == Some("waiting");
    let cooldown = live
        .cp_request_at
        .is_some_and(|at| at.elapsed() < Duration::from_secs(15));
    if live.commands.len() >= 5 || cooldown || waiting {
        return Err((
            429,
            "CP snapshot pending or cooling down; no extra read queued",
        ));
    }
    let id = new_instance_id();
    live.cp_request_at = Some(Instant::now());
    live.cp_pending = Some(id.clone());
    live.commands.push(json!({"id": id, "action": "cp-read"}));
    drop(live);
    shared.set_cp_reading(json!({
        "stage": "waiting",
        "requestId": id,
        "message": "One CP snapshot queued",
    }));
    Ok(json!({"accepted": true, "id": id}))
}

pub(crate) fn take_commands(shared: &Shared) -> Vec<Value> {
    let mut live = shared
        .live
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let commands = std::mem::take(&mut live.commands);
    // A caller that takes the CP command owns that read, exactly as the Python
    // app does. The internal worker must not run the same request again.
    if commands
        .iter()
        .any(|command| command.get("action").and_then(Value::as_str) == Some("cp-read"))
    {
        live.cp_pending = None;
    }
    commands
}

/// Take only grind commands, leaving a CP request for its dedicated worker.
/// The native session owner must never steal the CP command just because both
/// share Python's five-slot compatibility queue.
pub(crate) fn take_grind_commands(shared: &Shared) -> Vec<Value> {
    let mut live = shared
        .live
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut grind = Vec::new();
    live.commands.retain(|command| {
        if command.get("action").and_then(Value::as_str) == Some("cp-read") {
            true
        } else {
            grind.push(command.clone());
            false
        }
    });
    grind
}

/// Claim a queued CP request for the internal worker. Removing the command
/// here makes ownership exclusive: `take_commands` can no longer deliver it.
fn take_cp_pending(shared: &Shared) -> Option<String> {
    let mut live = shared
        .live
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let request_id = live.cp_pending.take()?;
    live.commands.retain(|command| {
        !(command.get("action").and_then(Value::as_str) == Some("cp-read")
            && command.get("id").and_then(Value::as_str) == Some(request_id.as_str()))
    });
    Some(request_id)
}

pub(crate) fn set_ocr_paused(shared: &Shared, paused: bool) {
    shared
        .live
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .ocr_paused = paused;
    if paused {
        shared.gear_cancel.store(true, Ordering::SeqCst);
        shared.live_wake.notify_all();
    }
}

pub(crate) fn ocr_paused(shared: &Shared) -> bool {
    shared
        .live
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .ocr_paused
}

/// Acquire the same exclusive gate Python calls `gear_ocr_gate`.
pub(crate) fn begin_gear(shared: &Shared) -> bool {
    let mut live = shared
        .live
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if live.gear_busy {
        return false;
    }
    live.gear_busy = true;
    shared.gear_cancel.store(false, Ordering::SeqCst);
    true
}

pub(crate) fn finish_gear(shared: &Shared) {
    let mut live = shared
        .live
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    live.gear_busy = false;
    shared.live_wake.notify_all();
}

pub(crate) fn gear_job(shared: &Shared, id: Option<&str>) -> Option<Value> {
    let live = shared
        .live
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    live.gear_job
        .as_ref()
        .filter(|job| id.is_some_and(|id| job.get("id").and_then(Value::as_str) == Some(id)))
        .cloned()
}

/// Start the native sweep only after the catalog has been validated by the
/// caller. The worker owns the gate until the job reaches a terminal stage.
pub(crate) fn queue_sweep(shared: &Shared, catalog: Vec<Value>) -> String {
    let id = new_instance_id();
    let mut live = shared
        .live
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    live.gear_job = Some(json!({
        "id": id,
        "stage": "waiting",
        "message": "Bring BDO to the front with equipment open.",
    }));
    live.gear_request = Some(catalog);
    shared.live_wake.notify_all();
    id
}

fn update_job(
    shared: &Shared,
    id: &str,
    stage: Option<&str>,
    message: Option<&str>,
    fields: &[(&str, Value)],
) {
    let mut live = shared
        .live
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let Some(job) = live.gear_job.as_mut() else {
        return;
    };
    if job.get("id").and_then(Value::as_str) != Some(id) {
        return;
    }
    if let Some(stage) = stage {
        job["stage"] = json!(stage);
    }
    if let Some(message) = message {
        job["message"] = json!(message.chars().take(180).collect::<String>());
    }
    for (key, value) in fields {
        job[*key] = value.clone();
    }
}

fn reject_cp(shared: &Shared, request_id: &str, message: &str, diagnostic: &str) {
    complete_cp_command(shared, request_id);
    shared.set_cp_reading(json!({
        "stage": "rejected",
        "requestId": request_id,
        "at": now_seconds(),
        "message": message,
        "diagnostic": diagnostic,
    }));
}

fn complete_cp_command(shared: &Shared, request_id: &str) {
    let mut live = shared
        .live
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    live.commands.retain(|command| {
        !(command.get("action").and_then(Value::as_str) == Some("cp-read")
            && command.get("id").and_then(Value::as_str) == Some(request_id))
    });
}

fn publish_cp(shared: &Shared, request_id: &str, outcome: Result<cp::CpOutcome, ReaderError>) {
    let reading = match outcome {
        Ok(outcome) => match outcome.values {
            Some(values) => {
                cp::accepted_reading(request_id, &values, &outcome.diagnostic, now_seconds())
            }
            None => json!({
                "stage": "rejected",
                "requestId": request_id,
                "at": now_seconds(),
                "message": format!(
                    "No agreed CP reading. Inputs preserved. {}",
                    outcome.diagnostic.chars().take(250).collect::<String>()
                ),
                "diagnostic": outcome.diagnostic.chars().take(800).collect::<String>(),
            }),
        },
        Err(error) => {
            let detail = match error {
                ReaderError::Invalid(detail)
                | ReaderError::Unavailable(detail)
                | ReaderError::NoAgreement(detail) => detail,
                other => other.to_string(),
            };
            json!({
                "stage": "rejected",
                "requestId": request_id,
                "at": now_seconds(),
                "message": format!(
                    "No agreed CP reading. Inputs preserved. {}",
                    detail.chars().take(250).collect::<String>()
                ),
                "diagnostic": detail.chars().take(800).collect::<String>(),
            })
        }
    };
    complete_cp_command(shared, request_id);
    shared.set_cp_reading(reading);
}

fn run_cp(shared: &Arc<Shared>, request_id: String) {
    shared.set_cp_reading(json!({
        "stage": "waiting",
        "requestId": request_id,
        "message": "Bring BDO to the front · snapshot in 3 seconds",
    }));
    // Keep the Python UX: the user has three seconds to bring BDO forward.
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if shared.shutdown.load(Ordering::SeqCst) {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    if ocr_paused(shared) {
        reject_cp(
            shared,
            &request_id,
            "Lite Use enabled during read; values preserved.",
            "Lite Use enabled during read; no CP capture taken.",
        );
        return;
    }
    if !begin_gear(shared) {
        reject_cp(
            shared,
            &request_id,
            "No agreed CP reading. Inputs preserved. Equipment OCR is busy. No additional reader was started.",
            "Equipment OCR is busy. No additional reader was started.",
        );
        return;
    }
    let executable = vision_readers::default_tesseract(shared.profile());
    let outcome = cp::capture_once(&executable);
    finish_gear(shared);
    // Python discards a completed snapshot if Lite Use was enabled while OCR
    // was running. Never publish values after the user has opted out.
    if ocr_paused(shared) {
        reject_cp(
            shared,
            &request_id,
            "Lite Use enabled during read; values preserved.",
            "Lite Use enabled during read; the completed snapshot was discarded.",
        );
        return;
    }
    publish_cp(shared, &request_id, outcome);
}

fn run_sweep(shared: &Arc<Shared>, catalog: Vec<Value>) {
    let id = shared
        .live
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .gear_job
        .as_ref()
        .and_then(|job| job.get("id").and_then(Value::as_str).map(str::to_owned))
        .unwrap_or_default();
    let executable = vision_readers::default_tesseract(shared.profile());
    let items = match gear::validate_catalog(&catalog) {
        Ok(items) => items,
        Err(error) => {
            update_job(shared, &id, Some("error"), Some(&error.to_string()), &[]);
            finish_gear(shared);
            return;
        }
    };
    let worker = Arc::clone(shared);
    let job_id = id.clone();
    let result = sweep::tooltip_sweep(
        &items,
        &executable,
        &shared.gear_cancel,
        move |stage, message, captured, processed| {
            update_job(
                &worker,
                &job_id,
                Some(stage),
                Some(message),
                &[
                    ("captured", json!(captured)),
                    ("processed", json!(processed)),
                ],
            );
        },
    );
    match result {
        Ok(result) => update_job(
            shared,
            &id,
            Some("review"),
            Some("Review recognized equipment"),
            &[("result", result)],
        ),
        Err(ReaderError::Unavailable(message)) | Err(ReaderError::Invalid(message))
            if message.contains("cancelled") =>
        {
            update_job(
                shared,
                &id,
                Some("cancelled"),
                Some("Import cancelled"),
                &[],
            )
        }
        Err(error) => update_job(shared, &id, Some("error"), Some(&error.to_string()), &[]),
    }
    finish_gear(shared);
}

/// The single reader worker. It is deliberately not joined on shutdown: a
/// bounded OCR call may already be in flight, and it must never block exit.
pub(crate) fn worker(shared: Arc<Shared>) {
    loop {
        if shared.shutdown.load(Ordering::SeqCst) {
            return;
        }
        let task = if let Some(request_id) = take_cp_pending(&shared) {
            Some(Task::Cp(request_id))
        } else {
            let mut live = shared
                .live
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(catalog) = live.gear_request.take() {
                Some(Task::Sweep(catalog))
            } else {
                let (guard, _) = shared
                    .live_wake
                    .wait_timeout(live, Duration::from_millis(200))
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                drop(guard);
                None
            }
        };
        let Some(task) = task else { continue };
        match task {
            Task::Cp(request_id) => run_cp(&shared, request_id),
            Task::Sweep(catalog) => run_sweep(&shared, catalog),
        }
    }
}

enum Task {
    Cp(String),
    Sweep(Vec<Value>),
}
