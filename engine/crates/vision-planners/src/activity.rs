//! Timer valuation and retained grind-session detail from `activity_data` and
//! `grind_ui`.

use crate::Error;
use crate::Result;
use crate::loot::{LootRow, Quotes, silver_snapshot, summarize};
use crate::market::canonical_item;
use chrono::DateTime;
use rusqlite::{Connection, params};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::path::Path;

fn connect(path: &Path) -> Result<Connection> {
    let db = Connection::open(path)?;
    db.busy_timeout(std::time::Duration::from_secs(5))?;
    Ok(db)
}

/// `activity_data.timer_earnings`. `now` is passed explicitly so the golden
/// fixtures can pin the observation window.
#[allow(clippy::too_many_arguments)]
pub fn timer_earnings(
    path: &Path,
    prices: &Quotes,
    after_id: i64,
    before: Option<f64>,
    since: Option<f64>,
    kind: Option<&str>,
    now: f64,
) -> Result<Value> {
    let after_id = after_id.max(0);
    let db = connect(path)?;
    if let Some(kind) = kind
        && kind != "craft"
    {
        return Err(Error::invalid("Invalid activity filter"));
    }
    if let Some(end) = before
        && !end.is_finite()
    {
        return Err(Error::invalid("Invalid end time"));
    }
    if let Some(start) = since
        && !start.is_finite()
    {
        return Err(Error::invalid("Invalid start time"));
    }
    let automatic = db
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE name='auto_craft_members'",
            [],
            |_| Ok(()),
        )
        .is_ok();
    let mut query = String::from(
        "SELECT id,recorded_at,item,quantity,source,session,kind FROM loot WHERE id>?",
    );
    let mut args: Vec<Box<dyn rusqlite::ToSql>> = vec![Box::new(after_id)];
    if kind == Some("craft") {
        query.push_str(if automatic {
            " AND (kind IN ('Crafted','Rare craft') OR id IN (SELECT loot_id FROM auto_craft_members))"
        } else {
            " AND kind IN ('Crafted','Rare craft')"
        });
    }
    if let Some(end) = before {
        query.push_str(" AND julianday(recorded_at)<=julianday(?,'unixepoch')");
        args.push(Box::new(end));
    }
    if let Some(start) = since {
        query.push_str(" AND julianday(recorded_at)>=julianday(?,'unixepoch')");
        args.push(Box::new(start));
    }
    let references: Vec<&dyn rusqlite::ToSql> = args.iter().map(|arg| arg.as_ref()).collect();
    let where_index = query
        .find(" WHERE ")
        .ok_or_else(|| Error::invalid("missing filter"))?;
    let where_clause = &query[where_index..];

    let mut rows = Vec::new();
    let latest;
    let observed;
    {
        let mut statement = db.prepare(&format!(
            "SELECT MAX(id),MAX(recorded_at),item,SUM(quantity),kind FROM loot{where_clause} GROUP BY item,kind"
        ))?;
        let groups = statement.query_map(references.as_slice(), |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, String>(4)?,
            ))
        })?;
        for group in groups {
            let (id, at, item, quantity, kind) = group?;
            rows.push(LootRow {
                id,
                recorded_at: at,
                item,
                quantity,
                source: String::new(),
                session: String::new(),
                kind,
            });
        }
        let mut statement = db.prepare(&format!("{query} ORDER BY id DESC LIMIT 12"))?;
        latest = statement
            .query_map(references.as_slice(), |row| {
                Ok(json!({
                    "id": row.get::<_, i64>(0)?,
                    "at": row.get::<_, String>(1)?,
                    "item": row.get::<_, String>(2)?,
                    "quantity": row.get::<_, i64>(3)?,
                    "kind": row.get::<_, String>(6)?,
                }))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        observed = if let Some(start) = since {
            let end = before.map_or(now, |before| now.min(before));
            if !start.is_finite() || start < 0.0 || start > end {
                return Err(Error::invalid("Invalid observation window"));
            }
            let spans = db
                .query_row(
                    "SELECT 1 FROM sqlite_master WHERE name='capture_spans'",
                    [],
                    |_| Ok(()),
                )
                .is_ok();
            if spans {
                db.query_row(
                    "SELECT COALESCE(SUM(MAX(0,MIN(ended_at,?)-MAX(started_at,?))),0) FROM capture_spans WHERE ended_at>? AND started_at<?",
                    params![end, start, start, end],
                    |row| row.get::<_, f64>(0),
                )?
            } else {
                0.0
            }
        } else {
            0.0
        };
    }
    let mut snapshot = silver_snapshot(&rows, prices);
    let event_count: i64 = {
        let mut statement = db.prepare(&format!("SELECT COUNT(*) FROM loot{where_clause}"))?;
        statement.query_row(references.as_slice(), |row| row.get(0))?
    };
    let last_event_id = rows.iter().map(|row| row.id).max().unwrap_or(after_id);
    let elapsed = if let Some(start) = since {
        let end = before.map_or(now, |before| now.min(before));
        end - start
    } else {
        0.0
    };
    let object = snapshot
        .as_object_mut()
        .ok_or_else(|| Error::invalid("snapshot is not an object"))?;
    object.insert("after_id".to_owned(), json!(after_id));
    object.insert("event_count".to_owned(), json!(event_count));
    object.insert("events".to_owned(), json!(event_count));
    object.insert("last_event_id".to_owned(), json!(last_event_id));
    object.insert("latest".to_owned(), Value::Array(latest));
    object.insert("observed_seconds".to_owned(), json!(observed));
    object.insert(
        "excluded_seconds".to_owned(),
        json!((elapsed - observed).max(0.0)),
    );
    Ok(snapshot)
}

const TRASH: &[&str] = &["tungrad ruins fragment", "corrupt power source"];

fn early_trash_rate(
    items: &[Value],
    drop_counts: &HashMap<String, i64>,
    observed: f64,
    elapsed: f64,
) -> Option<f64> {
    if !(10.0..60.0).contains(&observed) || elapsed <= 0.0 || observed / elapsed < 0.65 {
        return None;
    }
    let verified: Vec<&Value> = items
        .iter()
        .filter(|item| {
            let name = item.get("item").and_then(Value::as_str).unwrap_or("");
            TRASH.contains(&name.to_lowercase().as_str())
                && item.get("value").is_some_and(|value| !value.is_null())
                && item
                    .get("source")
                    .and_then(Value::as_str)
                    .is_some_and(|source| source.starts_with("NPC vendor"))
        })
        .collect();
    if verified
        .iter()
        .map(|item| {
            drop_counts
                .get(
                    &item
                        .get("item")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_lowercase(),
                )
                .copied()
                .unwrap_or(0)
        })
        .sum::<i64>()
        < 3
    {
        return None;
    }
    Some(
        verified
            .iter()
            .filter_map(|item| item.get("value").and_then(Value::as_f64))
            .sum::<f64>()
            * 3600.0
            / observed,
    )
}

fn parse_seconds(value: &str) -> Option<f64> {
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|stamp| stamp.timestamp() as f64)
        .or_else(|| {
            DateTime::parse_from_str(value, "%Y-%m-%d %H:%M:%S%:z")
                .ok()
                .map(|stamp| stamp.timestamp() as f64)
        })
}

/// `grind_ui.grind_summary`. `available` is false for retained sessions, which
/// is exactly how Python avoids presenting a benchmark for an unmeasured run.
pub fn grind_summary(
    meta: &Map<String, Value>,
    rows: &[LootRow],
    prices: &Quotes,
    now: f64,
    available: bool,
    reason: &str,
) -> Value {
    let measured = meta
        .get("active_seconds")
        .and_then(Value::as_f64)
        .unwrap_or(0.0)
        .max(0.0);
    let created_at = meta
        .get("created_at")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let ended_at = meta
        .get("ended_at")
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite());
    let result = summarize(rows, prices, Some(measured));
    let elapsed = measured.max(ended_at.unwrap_or(now) - created_at);
    let mut drop_counts: HashMap<String, i64> = HashMap::new();
    for row in rows {
        *drop_counts
            .entry(canonical_item(&row.item).to_lowercase())
            .or_insert(0) += row.quantity;
    }
    let early_rate = available
        .then(|| {
            early_trash_rate(
                result["items"].as_array().map(Vec::as_slice).unwrap_or(&[]),
                &drop_counts,
                measured,
                elapsed,
            )
        })
        .flatten();
    let targets: Vec<String> = meta
        .get("targets")
        .and_then(Value::as_str)
        .and_then(|raw| serde_json::from_str(raw).ok())
        .unwrap_or_default();
    let target = targets.first().cloned().unwrap_or_default();
    let goal = meta.get("goal").and_then(Value::as_i64).unwrap_or(1).max(1);
    let target_count: i64 = rows
        .iter()
        .filter(|row| {
            !target.is_empty()
                && canonical_item(&row.item).to_lowercase()
                    == canonical_item(&target).to_lowercase()
        })
        .map(|row| row.quantity)
        .sum();
    let latest: Vec<Value> = rows
        .iter()
        .take(12)
        .map(|row| {
            json!({
                "id": row.id,
                "at": row.recorded_at,
                "item": canonical_item(&row.item),
                "quantity": row.quantity,
                "rare": row.kind == "Rare drop" || row.kind == "Rare craft",
            })
        })
        .collect();
    let span = elapsed.max(60.0);
    let mut pulse = [0i64; 24];
    let mut since_target = 0i64;
    let mut last_target: Option<String> = None;
    for row in rows {
        if let Some(stamp) = parse_seconds(&row.recorded_at) {
            let index = (((stamp - created_at) / span * 24.0) as i64).clamp(0, 23);
            pulse[index as usize] += row.quantity;
        }
        if !target.is_empty() && last_target.is_none() {
            if canonical_item(&row.item).to_lowercase() == canonical_item(&target).to_lowercase() {
                last_target = Some(row.recorded_at.clone());
            } else {
                since_target += 1;
            }
        }
    }
    let value = result.get("value").cloned().unwrap_or(Value::Null);
    json!({
        "id": meta.get("id").cloned().unwrap_or(Value::Null),
        "label": meta.get("label").and_then(Value::as_str).filter(|text| !text.is_empty()).unwrap_or("Untitled run"),
        "spot": meta.get("spot").and_then(Value::as_str).filter(|text| !text.is_empty()).or_else(|| meta.get("label").and_then(Value::as_str)).unwrap_or("Unspecified spot"),
        "started_at": created_at,
        "ended_at": ended_at,
        "observed_seconds": measured,
        "activity": meta.get("activity").and_then(Value::as_str).unwrap_or("Grinding"),
        "excluded_seconds": (elapsed - measured).max(0.0),
        "coverage": if elapsed != 0.0 { measured / elapsed } else { 0.0 },
        "available": available,
        "reason": reason,
        "value": if rows.is_empty() { json!(0) } else { value },
        "silver_hour": if rows.is_empty() && measured >= 60.0 { json!(0) } else { result.get("silver_hour").cloned().unwrap_or(Value::Null) },
        "early_silver_hour": early_rate,
        "units": result.get("quantity").cloned().unwrap_or(json!(0)),
        "events": result.get("events").cloned().unwrap_or(json!(0)),
        "rare": result.get("rare").cloned().unwrap_or(json!(0)),
        "unpriced": result.get("unpriced").cloned().unwrap_or(json!(0)),
        "priced": result.get("priced_types").cloned().unwrap_or(json!(0)),
        "items": result.get("items").cloned().unwrap_or(json!([])),
        "latest": latest,
        "target": target,
        "target_quantity": target_count,
        "goal": goal,
        // `min(1, count/goal)` returns the integer 1 once the goal is met and
        // a float ratio before that. Keep that Python type.
        "target_progress": if target.is_empty() {
            Value::Null
        } else if target_count >= goal {
            json!(1)
        } else {
            json!(target_count as f64 / goal as f64)
        },
        "pulse": pulse,
        "events_since_target": since_target,
        "last_target_at": last_target,
        "silver_goal": meta.get("silver_goal").and_then(Value::as_i64).unwrap_or(0),
    })
}

/// `activity_data.grind_session_detail`; `None` means the session is absent or
/// is not a grind/treasure session, which the route answers as `404`.
pub fn grind_session_detail(
    path: &Path,
    prices: &Quotes,
    session_id: &str,
    now: f64,
) -> Result<Option<Value>> {
    let db = connect(path)?;
    let meta: Option<Map<String, Value>> = {
        let mut statement = db.prepare("SELECT * FROM insight_sessions WHERE id=?")?;
        let columns: Vec<String> = statement.column_names().map(str::to_owned).collect();
        statement
            .query_row([session_id], |row| {
                let mut map = Map::new();
                for (index, column) in columns.iter().enumerate() {
                    map.insert(column.clone(), sql_value(row, index));
                }
                Ok(map)
            })
            .ok()
    };
    let Some(mut meta) = meta else {
        return Ok(None);
    };
    if !matches!(
        meta.get("activity").and_then(Value::as_str),
        Some("Grinding" | "Treasure hunt")
    ) {
        return Ok(None);
    }
    if let Ok(detail) = db.query_row(
        "SELECT spot,goal FROM grind_details WHERE session=?",
        [session_id],
        |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
    ) {
        meta.insert("spot".to_owned(), json!(detail.0));
        meta.insert("goal".to_owned(), json!(detail.1));
    }
    let rows = {
        let mut statement = db.prepare(
            "SELECT loot.id,loot.recorded_at,loot.item,loot.quantity,loot.source,loot.session,loot.kind FROM loot JOIN insight_members ON loot.id=insight_members.loot_id WHERE insight_members.session=? ORDER BY loot.id DESC",
        )?;
        statement
            .query_map([session_id], LootRow::from_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    let ended = meta.get("ended_at").is_some_and(|value| !value.is_null());
    let prices = if ended {
        let raw = meta
            .get("price_snapshot")
            .and_then(Value::as_str)
            .unwrap_or("");
        // A malformed frozen snapshot is an unavailable result, not a reason to
        // substitute today's prices into a completed session.
        serde_json::from_str::<Quotes>(raw)?
    } else {
        prices.clone()
    };
    Ok(Some(grind_summary(
        &meta,
        &rows,
        &prices,
        now,
        false,
        if ended {
            "Session completed"
        } else {
            "Retained session"
        },
    )))
}

fn sql_value(row: &rusqlite::Row<'_>, index: usize) -> Value {
    match row.get_ref(index) {
        Ok(rusqlite::types::ValueRef::Null) => Value::Null,
        Ok(rusqlite::types::ValueRef::Integer(value)) => json!(value),
        Ok(rusqlite::types::ValueRef::Real(value)) => json!(value),
        Ok(rusqlite::types::ValueRef::Text(value)) => {
            json!(String::from_utf8_lossy(value))
        }
        Ok(rusqlite::types::ValueRef::Blob(_)) | Err(_) => Value::Null,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trash_projection_waits_for_a_short_but_covered_sample() {
        let items = vec![
            json!({"item":"Tungrad Ruins Fragment","value":100.0,"source":"NPC vendor (BDO Codex)"}),
        ];
        let counts = HashMap::from([("tungrad ruins fragment".to_owned(), 3)]);
        assert_eq!(
            early_trash_rate(&items, &counts, 30.0, 30.0),
            Some(12_000.0)
        );
        assert_eq!(early_trash_rate(&items, &counts, 5.0, 5.0), None);
        assert_eq!(early_trash_rate(&items, &counts, 30.0, 60.0), None);
    }
}
