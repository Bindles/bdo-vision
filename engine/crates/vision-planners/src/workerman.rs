//! Cached Workerman reference and discrete-job CP payback from `workerman`.
//!
//! Refresh downloads are intentionally absent. The bridge reads only the
//! verified cache the paired Windows app wrote; a missing or invalid cache
//! returns `Unavailable` and the client is told to refresh in Python.

use crate::Error;
use crate::Result;
use crate::cp;
use crate::loot::Quotes;
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

pub fn reference_path(profile: &Path) -> PathBuf {
    profile.join("workerman-reference.json")
}

/// The public reference URL recorded in the normalized cache.
pub const REFERENCE_SOURCE: &str = "https://github.com/shrddr/workermanjs";

/// `workerman.normalize`: reduce the fixed public repository payload to the
/// factual jobs the app uses. This is the transformation half of refresh; the
/// network download itself stays out of P3.
pub fn normalize(raw: &Value, revision: &str, fetched_at: f64) -> Result<Value> {
    if !revision_is_valid(revision) {
        return Err(Error::invalid("Invalid source revision"));
    }
    let graph = raw
        .get("nodes_links.json")
        .and_then(Value::as_object)
        .ok_or_else(|| Error::invalid("Unsupported public reference schema"))?;
    let regions = raw
        .get("regioninfo.json")
        .and_then(Value::as_object)
        .ok_or_else(|| Error::invalid("Unsupported public reference schema"))?;
    let names = raw
        .get("loc.json")
        .and_then(|loc| loc.get("en"))
        .ok_or_else(|| Error::invalid("Unsupported public reference schema"))?;
    let distances = raw
        .get("distances_tk2pzk.json")
        .and_then(Value::as_object)
        .ok_or_else(|| Error::invalid("Unsupported public reference schema"))?;
    let zones = raw
        .get("plantzone.json")
        .and_then(Value::as_object)
        .ok_or_else(|| Error::invalid("Unsupported public reference schema"))?;
    let drops = raw
        .get("manual/plantzone_drops.json")
        .and_then(Value::as_object)
        .ok_or_else(|| Error::invalid("Unsupported public reference schema"))?;

    let mut towns: std::collections::BTreeMap<String, String> = Default::default();
    for region in regions.values() {
        let character = region
            .get("npcWorkerCharacterKey")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let Some(town) = region.get("key") else {
            continue;
        };
        let town = match town {
            Value::String(text) => text.clone(),
            Value::Number(number) => number.to_string(),
            _ => continue,
        };
        let Some(waypoint) = region.get("waypoint") else {
            continue;
        };
        let node = match waypoint {
            Value::String(text) => text.clone(),
            Value::Number(number) => number.to_string(),
            _ => continue,
        };
        let is_town = graph
            .get(&node)
            .and_then(|node| node.get("is_base_town"))
            .is_some_and(|value| value.as_bool() == Some(true));
        if character > 0.0 && is_town {
            towns.insert(town, node);
        }
    }

    let mut routes: std::collections::BTreeMap<
        String,
        std::collections::HashMap<String, (i64, Vec<String>)>,
    > = Default::default();
    for (town, node) in &towns {
        let mut queue = std::collections::BinaryHeap::new();
        queue.push(std::cmp::Reverse((0i64, node.clone(), Vec::new())));
        let mut visited: std::collections::HashMap<String, (i64, Vec<String>)> = Default::default();
        while let Some(std::cmp::Reverse((cost, key, path))) = queue.pop() {
            if visited.contains_key(&key) {
                continue;
            }
            let mut current = path.clone();
            current.push(key.clone());
            visited.insert(key.clone(), (cost, current.clone()));
            let links = graph
                .get(&key)
                .and_then(|node| node.get("link_list"))
                .and_then(Value::as_array)
                .into_iter()
                .flatten();
            for link in links {
                let other = match link {
                    Value::String(text) => text.clone(),
                    Value::Number(number) => number.to_string(),
                    _ => continue,
                };
                if !graph.contains_key(&other) || visited.contains_key(&other) {
                    continue;
                }
                let weight = graph
                    .get(&other)
                    .and_then(|node| node.get("need_exploration_point"))
                    .cloned()
                    .unwrap_or_else(|| json!(0));
                let weight = match weight {
                    Value::Bool(value) => i64::from(value),
                    value => value
                        .as_f64()
                        .filter(|value| value.is_finite() && (0.0..=100.0).contains(value))
                        .ok_or_else(|| Error::invalid("Invalid connection CP"))?
                        as i64,
                };
                queue.push(std::cmp::Reverse((cost + weight, other, current.clone())));
            }
        }
        routes.insert(town.clone(), visited);
    }

    let node_name = |key: &str, fallback: String| {
        names
            .get("node")
            .and_then(|nodes| nodes.get(key))
            .and_then(Value::as_str)
            .map(str::to_owned)
            .unwrap_or(fallback)
    };
    let item_name = |key: &str| {
        names
            .get("item")
            .and_then(|items| items.get(key))
            .and_then(Value::as_str)
            .map(str::to_owned)
            .unwrap_or_else(|| format!("Item {key}"))
    };
    let mut jobs = Vec::new();
    for (ident, drop) in drops {
        let Some(zone) = zones.get(ident) else {
            continue;
        };
        let Some(unlucky) = drop.get("unlucky").and_then(Value::as_object) else {
            continue;
        };
        let mut options: Vec<(i64, f64, String, Vec<String>)> = Vec::new();
        for town in towns.keys() {
            let Some(route) = routes.get(town).and_then(|routes| routes.get(ident)) else {
                continue;
            };
            let distance = distances
                .get(town)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .find_map(|row| {
                    let row = row.as_array()?;
                    let point = match row.first()? {
                        Value::String(text) => text.clone(),
                        Value::Number(number) => number.to_string(),
                        _ => return None,
                    };
                    (point == *ident)
                        .then(|| row.get(1).and_then(Value::as_f64))
                        .flatten()
                });
            let Some(distance) = distance.filter(|value| (0.0..10_000_000.0).contains(value))
            else {
                continue;
            };
            options.push((route.0, distance, town.clone(), route.1.clone()));
        }
        let Some((cp, distance, town, path)) = options.into_iter().min_by(|left, right| {
            left.0
                .cmp(&right.0)
                .then_with(|| {
                    left.1
                        .partial_cmp(&right.1)
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .then_with(|| left.2.cmp(&right.2))
        }) else {
            continue;
        };

        let parent = zone.get("parent").map(|parent| match parent {
            Value::String(text) => text.clone(),
            Value::Number(number) => number.to_string(),
            _ => String::new(),
        });
        let label = parent
            .as_deref()
            .map(|parent| node_name(parent, format!("Node {parent}")))
            .unwrap_or_else(|| "Node ".to_owned());
        let mut outputs = Vec::new();
        for (key, value) in unlucky {
            let Some(quantity) = py_number(value).filter(|value| *value > 0.0) else {
                continue;
            };
            let giant = drop
                .get("unlucky_gi")
                .and_then(|giant| giant.get(key))
                .and_then(py_number)
                .unwrap_or(quantity);
            outputs.push(json!({
                "id": key,
                "name": item_name(key),
                "quantity": quantity,
                "giant": giant,
            }));
        }
        let Some(workload) = drop
            .get("workload")
            .filter(|value| py_number(value).is_some_and(|number| number > 0.0))
        else {
            continue;
        };
        if outputs.is_empty() {
            continue;
        }
        let output_names: Vec<&str> = outputs
            .iter()
            .filter_map(|output| output.get("name").and_then(Value::as_str))
            .collect();
        let town_node = towns
            .get(&town)
            .map(String::as_str)
            .unwrap_or(town.as_str());
        let town_label = node_name(town_node, format!("Town {town}"));
        jobs.push(json!({
            "id": ident,
            "name": format!("{label} · {}", output_names.join(", ")),
            "town": town_label,
            "townKey": town,
            "connectionCp": cp,
            "path": path,
            "distance": distance,
            "workload": workload,
            "samples": drop.get("rolls").cloned().unwrap_or_else(|| json!(0)),
            "outputs": outputs,
        }));
    }
    if !(1..=3000).contains(&jobs.len()) {
        return Err(Error::invalid("No supported Workerman jobs"));
    }
    Ok(json!({
        "schema": 1,
        "source": REFERENCE_SOURCE,
        "revision": revision,
        "fetchedAt": fetched_at,
        "jobs": jobs,
    }))
}

fn py_number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.as_f64().filter(|value| value.is_finite()),
        Value::Bool(value) => Some(f64::from(u8::from(*value))),
        _ => None,
    }
}

fn revision_is_valid(revision: &str) -> bool {
    revision.len() == 40
        && revision
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

/// `WorkermanReference.cached`. Size, schema, job count, revision and fetch stamp
/// are all bounded exactly as in Python.
pub fn cached_reference(profile: &Path) -> Result<Value> {
    let path = reference_path(profile);
    let metadata = std::fs::metadata(&path)
        .map_err(|_| Error::unavailable("Workerman reference has not been cached"))?;
    if metadata.len() > 2_000_000 {
        return Err(Error::unavailable(
            "Cached Workerman reference is oversized",
        ));
    }
    let text = std::fs::read_to_string(&path)?;
    let value: Value = serde_json::from_str(&text)
        .map_err(|_| Error::unavailable("Cached Workerman reference is unreadable"))?;
    let valid = value.get("schema").and_then(Value::as_i64) == Some(1)
        && value
            .get("jobs")
            .and_then(Value::as_array)
            .is_some_and(|jobs| (1..=3000).contains(&jobs.len()))
        && value
            .get("revision")
            .and_then(Value::as_str)
            .is_some_and(revision_is_valid)
        && value
            .get("fetchedAt")
            .is_some_and(|stamp| stamp.is_number() && !stamp.is_boolean());
    if !valid {
        return Err(Error::unavailable("Cached Workerman reference is invalid"));
    }
    Ok(value)
}

fn identity_value(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::String(text)) if !text.is_empty() => Some(text.clone()),
        Some(Value::Number(number)) if number.as_f64() != Some(0.0) => Some(number.to_string()),
        _ => None,
    }
}

fn identity(quote: &Value) -> Option<String> {
    // Python uses `q.get('item_id') or q.get('id') or ''`, so a zero or empty
    // item_id falls through instead of becoming an identity.
    identity_value(quote.get("item_id")).or_else(|| identity_value(quote.get("id")))
}

/// `workerman.quote_ids`: exact identities only; conflicting aliases are
/// removed instead of choosing one of the prices.
pub fn quote_ids(quotes: &Quotes) -> Map<String, Value> {
    let mut result: std::collections::BTreeMap<String, Value> = Default::default();
    let mut conflicts = std::collections::BTreeSet::new();
    for quote in quotes.values() {
        let Some(ident) = identity(quote) else {
            continue;
        };
        let Some(price_value) = quote
            .get("unit_price")
            .or_else(|| quote.get("price"))
            .filter(|price| !price.is_boolean())
        else {
            continue;
        };
        let Some(price) = price_value
            .as_f64()
            .filter(|price| price.is_finite() && *price > 0.0)
        else {
            continue;
        };
        if quote.get("price_basis").and_then(Value::as_str) == Some("npc_vendor") {
            continue;
        }
        if let Some(saved) = result.get(&ident)
            && saved.get("price").and_then(Value::as_f64) != Some(price)
        {
            conflicts.insert(ident.clone());
        }
        result.insert(
            ident,
            json!({
                "price": price_value,
                "at": quote.get("updated_at").cloned().unwrap_or_else(|| json!("")),
                "source": quote.get("source").and_then(Value::as_str).unwrap_or("Cached market quote"),
            }),
        );
    }
    result
        .into_iter()
        .filter(|(ident, _)| !conflicts.contains(ident))
        .collect()
}

fn number(
    assumptions: &Map<String, Value>,
    key: &str,
    default: f64,
    low: f64,
    high: f64,
) -> Result<f64> {
    if assumptions.get(key).is_none() {
        return Ok(default);
    }
    cp::number(assumptions.get(key), low, high)
}

fn integer(
    assumptions: &Map<String, Value>,
    key: &str,
    default: f64,
    low: f64,
    high: f64,
) -> Result<i64> {
    if assumptions.get(key).is_none() {
        let value = cp::number(Some(&json!(default)), low, high)?;
        if value.fract() != 0.0 {
            return Err(Error::invalid("Enter a whole number"));
        }
        return Ok(value as i64);
    }
    cp::integer(assumptions.get(key), low, high)
}

/// `workerman.model_job(job, calculate(state), quotes, assumptions)`.
pub fn model_job(
    job: &Value,
    report: &Value,
    quotes: &Quotes,
    assumptions: Option<&Value>,
) -> Result<Value> {
    let book = quote_ids(quotes);
    let plan = cp::target_plan(report)?;
    let completion = &plan["completion"];
    let modeled = model_job_fields(job, report, &book, assumptions, completion)?;
    // The shipped response reports the raw modeled day rate, while the
    // timeline only credits it when the whole job is eligible.
    let timeline_daily = if modeled.eligible {
        modeled.daily.unwrap_or(0.0)
    } else {
        0.0
    };
    let days = report["days"].as_f64().unwrap_or(0.0);
    let delay = report["delay"].as_f64().unwrap_or(0.0);
    let ramp = report["ramp"].as_f64().unwrap_or(0.0);
    let timeline: Vec<Value> = (0..25)
        .map(|index| {
            let day = days * index as f64 / 24.0;
            let earned = timeline_daily * cp::productive_days(day, delay, ramp);
            json!({
                "day": day,
                "earned": earned,
                "difference": modeled.investment.map(|investment| earned - investment),
            })
        })
        .collect();
    let unassigned = (modeled.gained - modeled.required_cp).max(0);
    let opportunity_cost = modeled.cost;
    let operating_cost = modeled.costs;
    let assumptions = json!({
        "workSpeed": modeled.speed,
        "moveSpeed": modeled.movement,
        "productivity": modeled.productivity * 100.0,
        "giant": modeled.giant,
    });
    let difference_at_horizon = if modeled.eligible && modeled.known {
        timeline
            .last()
            .and_then(|row| row["difference"].as_f64())
            .map(|value| json!(value))
            .unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    let mut result = modeled.into_summary();
    result.insert("job".to_owned(), job.clone());
    result.insert("unassignedCp".to_owned(), json!(unassigned));
    result.insert("opportunityCost".to_owned(), json!(opportunity_cost));
    result.insert(
        "shortageItems".to_owned(),
        completion["shortageItems"].clone(),
    );
    result.insert("ownedOnly".to_owned(), completion["ownedOnly"].clone());
    result.insert("differenceAtHorizon".to_owned(), difference_at_horizon);
    result.insert("timeline".to_owned(), Value::Array(timeline));
    result.insert("operatingCost".to_owned(), json!(operating_cost));
    result.insert("assumptions".to_owned(), assumptions);
    Ok(Value::Object(result))
}

/// Report and quote data shared by every job in one native Workerman load.
///
/// Building the quote index and CP completion plan once avoids repeating them
/// for each job. The compact summary skips the bridge's 25-point payback
/// timeline, which the native list and detail rail never draw.
pub struct WorkermanContext<'a> {
    report: &'a Value,
    book: Map<String, Value>,
    completion: Value,
}

impl<'a> WorkermanContext<'a> {
    pub fn new(report: &'a Value, quotes: &Quotes) -> Result<Self> {
        let plan = cp::target_plan(report)?;
        Ok(Self {
            report,
            book: quote_ids(quotes),
            completion: plan["completion"].clone(),
        })
    }

    pub fn model_job_summary(&self, job: &Value) -> Result<Value> {
        let modeled = model_job_fields(job, self.report, &self.book, None, &self.completion)?;
        Ok(Value::Object(modeled.into_summary()))
    }
}

fn model_job_fields(
    job: &Value,
    report: &Value,
    book: &Map<String, Value>,
    assumptions: Option<&Value>,
    completion: &Value,
) -> Result<ModeledJob> {
    let empty = Map::new();
    let assumptions = match assumptions {
        Some(Value::Object(map)) => map,
        Some(_) => return Err(Error::invalid("Invalid CP / worker scenario")),
        None => &empty,
    };
    let speed = number(assumptions, "workSpeed", 150.0, 1.0, 1000.0)?;
    let movement = number(assumptions, "moveSpeed", 7.5, 0.1, 100.0)?;
    let productivity = number(assumptions, "productivity", 0.0, 0.0, 100.0)? / 100.0;
    let costs = number(assumptions, "operatingCost", 0.0, 0.0, 1e12)?;
    let connection = job
        .get("connectionCp")
        .and_then(Value::as_f64)
        .ok_or_else(|| Error::invalid("Invalid Workerman job"))?;
    let required = integer(assumptions, "additionalCp", connection, 0.0, 600.0)?;
    let giant = match assumptions.get("giant") {
        None => false,
        Some(Value::Bool(value)) => *value,
        Some(_) => return Err(Error::invalid("Giant yields must be a checkbox")),
    };
    let workload = job
        .get("workload")
        .and_then(Value::as_f64)
        .filter(|workload| workload.is_finite() && *workload > 0.0)
        .ok_or_else(|| Error::invalid("Invalid Workerman job"))?;
    let distance = job
        .get("distance")
        .and_then(Value::as_f64)
        .filter(|distance| distance.is_finite() && *distance >= 0.0)
        .ok_or_else(|| Error::invalid("Invalid Workerman job"))?;
    let work = (workload * (2.0 - productivity) / speed).ceil();
    let cycle = 10.0 * work + 2.0 * distance / movement / 60.0;
    let cycles = 1440.0 / cycle;
    let mut outputs = Vec::new();
    let mut known = true;
    for output in job
        .get("outputs")
        .and_then(Value::as_array)
        .ok_or_else(|| Error::invalid("Invalid Workerman job"))?
    {
        let Some(output) = output.as_object() else {
            return Err(Error::invalid("Invalid Workerman job"));
        };
        let Some(id) = output.get("id").map(|id| match id {
            Value::String(text) => text.clone(),
            Value::Number(number) => number.to_string(),
            _ => String::new(),
        }) else {
            return Err(Error::invalid("Invalid Workerman job"));
        };
        let quantity = output
            .get("quantity")
            .and_then(Value::as_f64)
            .filter(|value| value.is_finite() && *value >= 0.0)
            .ok_or_else(|| Error::invalid("Invalid Workerman output quantity"))?;
        // A missing giant yield is not the normal yield. That fallback would
        // publish a plausible number the cached reference never supplied.
        let per_day = if giant {
            output
                .get("giant")
                .and_then(Value::as_f64)
                .filter(|value| value.is_finite() && *value >= 0.0)
                .ok_or_else(|| Error::invalid("Invalid Workerman giant yield"))?
        } else {
            quantity
        } * cycles;
        let quote = book.get(&id).cloned();
        let gross = quote
            .as_ref()
            .and_then(|quote| quote.get("price"))
            .and_then(Value::as_f64)
            .map(|price| per_day * price);
        if gross.is_none() {
            known = false;
        }
        let mut row = output.clone();
        row.insert("perDay".to_owned(), json!(per_day));
        row.insert("quote".to_owned(), quote.unwrap_or(Value::Null));
        row.insert("gross".to_owned(), json!(gross));
        outputs.push(Value::Object(row));
    }
    let gross = known.then(|| {
        outputs
            .iter()
            .filter_map(|output| output["gross"].as_f64())
            .sum::<f64>()
    });
    let retention = report["retention"].as_f64().unwrap_or(0.0);
    let net = gross.map(|gross| gross * retention - costs);
    let utilization = report["utilization"].as_f64().unwrap_or(0.0);
    let daily = net.map(|net| net * utilization / 100.0);
    let gained = completion["result"]["gained"].as_i64().unwrap_or(0);
    let cost = completion["opportunityCost"].as_f64();
    let eligible = required > 0 && gained as f64 >= required as f64;
    let investment = cost
        .filter(|_| gained != 0)
        .map(|cost| cost + report["setup"].as_f64().unwrap_or(0.0));
    let payback = if eligible {
        match (investment, daily) {
            (Some(investment), Some(daily)) if daily > 0.0 => cp::payback_days(
                investment,
                daily,
                report["delay"].as_f64().unwrap_or(0.0),
                report["ramp"].as_f64().unwrap_or(0.0),
            ),
            _ => None,
        }
    } else {
        None
    };
    let status = if required == 0 {
        "Existing CP can fund this job; do not credit its income to a byproduct turn-in."
    } else if !eligible {
        "Target does not unlock enough new CP for this whole job. No partial-job income credited."
    } else if completion["ownedOnly"] != json!(true) {
        "Hypothetical until you obtain the additional byproducts shown in the target plan."
    } else if !known {
        "Unpriced output: refresh shared market prices; no zero-price fallback."
    } else if daily.unwrap_or(0.0) <= 0.0 {
        "No positive modeled net income under these assumptions."
    } else if cost.is_none() {
        "Byproduct opportunity cost is unpriced; payback cannot be calculated."
    } else {
        "Modeled extra income, not recorded loot or guaranteed sales."
    };
    Ok(ModeledJob {
        cycle_minutes: cycle,
        cycles_per_day: cycles,
        outputs,
        gross,
        net,
        daily,
        required_cp: required,
        minimum_target: report["cp"].as_i64().unwrap_or(0) + required,
        eligible,
        investment,
        break_even_days: payback,
        status,
        known,
        gained,
        cost,
        costs,
        speed,
        movement,
        productivity,
        giant,
    })
}

struct ModeledJob {
    cycle_minutes: f64,
    cycles_per_day: f64,
    outputs: Vec<Value>,
    gross: Option<f64>,
    net: Option<f64>,
    daily: Option<f64>,
    required_cp: i64,
    minimum_target: i64,
    eligible: bool,
    investment: Option<f64>,
    break_even_days: Option<f64>,
    status: &'static str,
    known: bool,
    gained: i64,
    cost: Option<f64>,
    costs: f64,
    speed: f64,
    movement: f64,
    productivity: f64,
    giant: bool,
}

impl ModeledJob {
    /// The compact row payload shared by the native planner and the prefix of
    /// the full bridge response. Consumes the model so outputs move instead of
    /// cloning the whole JSON tree.
    fn into_summary(self) -> Map<String, Value> {
        let mut result = Map::new();
        result.insert("cycleMinutes".to_owned(), json!(self.cycle_minutes));
        result.insert("cyclesPerDay".to_owned(), json!(self.cycles_per_day));
        result.insert("outputs".to_owned(), Value::Array(self.outputs));
        result.insert("grossPerDay".to_owned(), json!(self.gross));
        result.insert("netPerDay".to_owned(), json!(self.net));
        result.insert("effectivePerDay".to_owned(), json!(self.daily));
        result.insert("requiredCp".to_owned(), json!(self.required_cp));
        result.insert("minimumTarget".to_owned(), json!(self.minimum_target));
        result.insert("eligible".to_owned(), json!(self.eligible));
        result.insert("investment".to_owned(), json!(self.investment));
        result.insert("breakEvenDays".to_owned(), json!(self.break_even_days));
        result.insert("status".to_owned(), json!(self.status));
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_identity_conflicts_are_removed() {
        let quotes = Quotes::from([
            ("a".to_owned(), json!({"item_id": 1, "unit_price": 5})),
            ("b".to_owned(), json!({"item_id": 1, "unit_price": 9})),
            ("c".to_owned(), json!({"item_id": 2, "unit_price": 7})),
        ]);
        let book = quote_ids(&quotes);
        assert!(!book.contains_key("1"));
        assert_eq!(book["2"]["price"], 7.0);
    }

    #[test]
    fn shared_quote_book_summary_matches_the_full_model() {
        let quotes = Quotes::from([("Wheat".to_owned(), json!({"item_id": 1, "unit_price": 100}))]);
        let report = cp::calculate(&json!({"counts": {}}), &quotes).unwrap();
        let job = json!({
            "id": "1", "connectionCp": 2, "distance": 180, "workload": 200,
            "outputs": [{"id": 1, "name": "Wheat", "quantity": 2.0}]
        });
        let context = WorkermanContext::new(&report, &quotes).unwrap();
        let full = model_job(&job, &report, &quotes, None).unwrap();
        let summary = context.model_job_summary(&job).unwrap();
        for key in [
            "cycleMinutes",
            "cyclesPerDay",
            "outputs",
            "grossPerDay",
            "netPerDay",
            "effectivePerDay",
            "requiredCp",
            "minimumTarget",
            "eligible",
            "investment",
            "breakEvenDays",
            "status",
        ] {
            assert_eq!(summary[key], full[key], "{key}");
        }
        assert!(summary.get("job").is_none());
        assert!(summary.get("timeline").is_none());
    }

    #[test]
    fn missing_reference_yields_are_rejected_not_zero_filled() {
        let report = cp::calculate(&json!({"counts": {}}), &Quotes::default()).unwrap();
        let job = json!({
            "id": "1", "connectionCp": 2, "distance": 180, "workload": 200,
            "outputs": [{"id": "1", "name": "Output"}]
        });
        assert!(model_job(&job, &report, &Quotes::default(), None).is_err());

        let job = json!({
            "id": "1", "connectionCp": 2, "distance": 180, "workload": 200,
            "outputs": [{"id": "1", "name": "Output", "quantity": 2.0}]
        });
        assert!(
            model_job(
                &job,
                &report,
                &Quotes::default(),
                Some(&json!({"giant": true}))
            )
            .is_err()
        );
    }
}
