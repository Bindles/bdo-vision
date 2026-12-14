//! The compiled control center served by `vision app`.
//!
//! This is a read-only projection over the bridge's own state and the local
//! profile. It is intentionally separate from the compatibility routes so the
//! dashboard can be tested and changed without growing the HTTP transport.

use crate::Shared;
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use vision_store::Store;

pub(crate) const HTML: &str = include_str!("../static/app.html");
pub(crate) const CSS: &str = include_str!("../static/app.css");
pub(crate) const JS: &str = include_str!("../static/app.js");

/// One display snapshot. It carries no absolute paths, process ids or raw
/// database errors. The ledger is available only when both the count and the
/// recent-row read succeed, so a corrupt/empty database cannot look like a
/// truthful zero.
pub(crate) fn state(shared: &Shared) -> Value {
    let health = shared.health();
    let reader = reader_view(shared.tool_status());
    let loot = loot(shared);

    json!({
        "bridge": {
            "ok": health.get("ok").cloned().unwrap_or(Value::Bool(false)),
            "bridge_version": health.get("bridge_version").cloned().unwrap_or(Value::Null),
            "app_version": health.get("app_version").cloned().unwrap_or(Value::Null),
            "instance_id": health.get("instance_id").cloned().unwrap_or(Value::Null),
            "port": health.get("port").cloned().unwrap_or(Value::Null),
            "signal": health.get("signal").cloned().unwrap_or(Value::Null),
            "profile_id": health.get("profile_id").cloned().unwrap_or(Value::Null),
        },
        "tool_reader": reader,
        "loot": loot,
        "planner": shared.config.planner.is_file(),
        "fairy": shared
            .config
            .planner
            .with_file_name("fairycodex.html")
            .is_file(),
    })
}

fn reader_view(reader: Value) -> Value {
    json!({
        "stage": reader.get("stage").cloned().unwrap_or(Value::Null),
        "title": reader.get("title").cloned().unwrap_or(Value::Null),
        "detail": reader.get("detail").cloned().unwrap_or(Value::Null),
        "tools": reader.get("tools").cloned().unwrap_or_else(|| json!([])),
        "active_id": reader.get("active_id").cloned().unwrap_or(Value::Null),
        "last_read_at": reader.get("last_read_at").cloned().unwrap_or(Value::Null),
        "scans": reader.get("scans").cloned().unwrap_or(Value::Null),
        "ocr_calls": reader.get("ocr_calls").cloned().unwrap_or(Value::Null),
        "last_seconds": reader.get("last_seconds").cloned().unwrap_or(Value::Null),
    })
}

/// The dashboard polls every second. A short cache keeps a long session from
/// reopening the ledger and running `COUNT(*)` on every tick; a capture write
/// becomes visible within two seconds, which is well inside the display's
/// refresh cadence for a local profile.
fn loot(shared: &Shared) -> Value {
    const TTL: Duration = Duration::from_secs(2);
    {
        let cache = shared
            .loot_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some((at, value)) = cache.as_ref()
            && at.elapsed() < TTL
        {
            return value.clone();
        }
    }

    let value = read_loot(shared);
    let mut cache = shared
        .loot_cache
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *cache = Some((Instant::now(), value.clone()));
    value
}

fn read_loot(shared: &Shared) -> Value {
    let (available, loot_count, recent) = match shared.history_path() {
        Some(path) => match Store::open_read_only(&path) {
            Ok(store) => match (store.count(), store.rows(12)) {
                (Ok(count), Ok(rows)) => (
                    true,
                    Some(count),
                    rows.into_iter()
                        .map(|row| {
                            json!({
                                "at": row.recorded_at,
                                "item": row.item,
                                "quantity": row.quantity,
                                "kind": row.kind,
                            })
                        })
                        .collect::<Vec<_>>(),
                ),
                _ => (false, None, Vec::new()),
            },
            Err(_) => (false, None, Vec::new()),
        },
        None => (false, None, Vec::new()),
    };

    json!({
        "available": available,
        "count": loot_count,
        "recent": recent,
    })
}
