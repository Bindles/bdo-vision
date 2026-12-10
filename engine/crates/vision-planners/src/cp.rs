//! The bounded, side-effect-free CP decision model from `cp_planner` and
//! `cp_forecast`, plus the inverse target plan Workerman needs.

use crate::Error;
use crate::Result;
use crate::assets;
use serde_json::{Map, Value, json};

pub fn productive_days(day: f64, delay: f64, ramp: f64) -> f64 {
    let active = (day - delay).max(0.0);
    if ramp <= 0.0 {
        return active;
    }
    if active < ramp {
        active * active / (2.0 * ramp)
    } else {
        active - ramp / 2.0
    }
}
fn integral_json(value: f64) -> Value {
    if value.fract() == 0.0 && value.abs() <= i64::MAX as f64 {
        json!(value as i64)
    } else {
        json!(value)
    }
}

pub fn payback_days(investment: f64, daily: f64, delay: f64, ramp: f64) -> Option<f64> {
    if investment <= 0.0 {
        return Some(0.0);
    }
    if daily <= 0.0 {
        return None;
    }
    let needed = investment / daily;
    let active = if ramp > 0.0 && needed <= ramp / 2.0 {
        (2.0 * ramp * needed).sqrt()
    } else {
        needed + ramp / 2.0
    };
    Some(delay + active)
}

pub fn number(value: Option<&Value>, low: f64, high: f64) -> Result<f64> {
    let Some(value) = value else {
        return Err(Error::invalid("Enter a valid number"));
    };
    if value.is_boolean() {
        return Err(Error::invalid("Use a number, not a checkbox value"));
    }
    let number = match value {
        Value::Number(_) => value.as_f64(),
        Value::String(text) => text.trim().parse::<f64>().ok(),
        _ => None,
    }
    .filter(|value| value.is_finite())
    .ok_or_else(|| Error::invalid("Enter a valid number"))?;
    if !(low..=high).contains(&number) {
        return Err(Error::invalid(format!(
            "Enter a number from {low} to {high}"
        )));
    }
    Ok(number)
}

pub fn integer(value: Option<&Value>, low: f64, high: f64) -> Result<i64> {
    let number = number(value, low, high)?;
    if number.fract() != 0.0 {
        return Err(Error::invalid(format!(
            "Enter a whole number from {low} to {high}"
        )));
    }
    Ok(number as i64)
}

fn curve() -> &'static [(i64, i64)] {
    static CURVE: std::sync::OnceLock<Vec<(i64, i64)>> = std::sync::OnceLock::new();
    CURVE.get_or_init(|| {
        assets::cp()["curve"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|point| {
                Some((
                    point.as_array()?.first()?.as_i64()?,
                    point.as_array()?.get(1)?.as_i64()?,
                ))
            })
            .collect()
    })
}

pub fn max_cp() -> i64 {
    assets::cp()["maxCp"].as_i64().unwrap_or(600)
}

pub fn xp_per_cp(cp: i64) -> Option<i64> {
    if !(0..max_cp()).contains(&cp) {
        return None;
    }
    curve()
        .iter()
        .rev()
        .find(|(start, _)| cp >= *start)
        .map(|(_, xp)| *xp)
}

fn xp_starts() -> &'static [f64] {
    static STARTS: std::sync::OnceLock<Vec<f64>> = std::sync::OnceLock::new();
    STARTS.get_or_init(|| {
        let mut starts = vec![0.0];
        for cp in 0..max_cp() {
            starts.push(starts.last().copied().unwrap_or(0.0) + xp_per_cp(cp).unwrap_or(0) as f64);
        }
        starts
    })
}

/// `advance(cp, percent, gained)`, including the exact 1e-7 tolerance.
pub fn advance(cp: i64, percent: f64, gained: f64) -> Value {
    let start = cp.clamp(0, max_cp());
    let position = xp_starts()[start as usize]
        + xp_per_cp(start).unwrap_or(0) as f64 * percent / 100.0
        + gained;
    let mut reached = xp_starts()
        .partition_point(|start| *start <= position + 1e-7)
        .saturating_sub(1) as i64;
    reached = reached.min(max_cp());
    let remaining = position - xp_starts()[reached as usize];
    let required = xp_per_cp(reached);
    json!({
        "cp": reached,
        "percent": required.map(|required| remaining / required as f64 * 100.0),
        "gained": reached - start,
        "unmodeledXp": if required.is_none() {
            integral_json(remaining.max(0.0))
        } else {
            json!(0)
        },
    })
}

pub fn to_target(cp: i64, percent: f64, target: i64) -> f64 {
    if target <= cp {
        return 0.0;
    }
    let target = target.clamp(0, max_cp());
    (xp_starts()[target as usize]
        - xp_starts()[cp.clamp(0, max_cp()) as usize]
        - xp_per_cp(cp.clamp(0, max_cp())).unwrap_or(0) as f64 * percent / 100.0)
        .max(0.0)
}

fn first_max<'a>(
    routes: impl Iterator<Item = &'a Value>,
    value: impl Fn(&Value) -> f64,
) -> Option<&'a Value> {
    routes.fold(None, |best, route| match best {
        Some(best) if value(route) <= value(best) => Some(best),
        _ => Some(route),
    })
}

/// `cp_planner.calculate(state, quotes)`. Unknown prices stay `null` and the
/// aggregate cash total is withheld (`cashComplete: false`) rather than counting
/// an exchange at zero.
pub fn calculate(state: &Value, quotes: &crate::loot::Quotes) -> Result<Value> {
    let Some(state) = state.as_object() else {
        return Err(Error::invalid("Invalid CP scenario"));
    };
    let cp = integer(state.get("cp").or(Some(&json!(490))), 0.0, 599.0)?;
    let percent = number(state.get("percent").or(Some(&json!(19.26))), 0.0, 99.9999)?;
    let target = integer(state.get("target").or(Some(&json!(500))), 0.0, 600.0)?;
    let retention = number(state.get("retention").or(Some(&json!(84.5))), 0.0, 100.0)? / 100.0;
    let horizon = integer(state.get("days").or(Some(&json!(90))), 1.0, 3650.0)?;
    let income = number(state.get("income").or(Some(&json!(0))), 0.0, 1e12)?;
    let deploy = integer(state.get("deploy").or(Some(&json!(100))), 0.0, 600.0)?;
    let delay = number(state.get("delay").or(Some(&json!(0))), 0.0, 3650.0)?;
    let split = number(state.get("split").or(Some(&json!(50))), 0.0, 100.0)?;
    let utilization = number(state.get("utilization").or(Some(&json!(100))), 0.0, 100.0)?;
    let ramp = number(state.get("ramp").or(Some(&json!(0))), 0.0, 3650.0)?;
    let setup = number(state.get("setup").or(Some(&json!(0))), 0.0, 1e15)?;
    let reserve = number(state.get("reserve").or(Some(&json!(0))), 0.0, 1e15)?;
    let grind_rate = number(state.get("grindRate").or(Some(&json!(0))), 0.0, 1e12)?;
    // An absent key takes the default; an explicit null, number or boolean is
    // a caller mistake, not a request to assume a mode.
    let income_mode = match state.get("incomeMode") {
        None => "per_cp",
        Some(Value::String(mode)) if mode == "per_cp" || mode == "project" => mode,
        Some(_) => return Err(Error::invalid("Choose per-CP or whole-project income")),
    };
    let policy = match state.get("cashPolicy") {
        None => "market",
        Some(Value::String(policy))
            if policy == "market" || policy == "best" || policy == "vendor" =>
        {
            policy
        }
        Some(_) => {
            return Err(Error::invalid(
                "Choose market exchange or optional NPC sale",
            ));
        }
    };
    let counts = state.get("counts").cloned().unwrap_or_else(|| json!({}));
    let Some(counts) = counts.as_object() else {
        return Err(Error::invalid("Invalid byproduct counts"));
    };

    let mut products = Vec::new();
    let mut all_routes = Vec::new();
    let mut missing = std::collections::BTreeSet::new();
    for product in assets::cp()["products"].as_array().into_iter().flatten() {
        let key = product["key"].as_str().unwrap_or_default();
        let count = integer(counts.get(key).or(Some(&json!(0))), 0.0, 1_000_000_000.0)?;
        let batch = product["batch"].as_i64().unwrap_or(10);
        let xp = product["xp"].as_i64().unwrap_or(900);
        let vendor_unit = product["vendor"].as_i64().unwrap_or(0);
        let batches = count / batch;
        let leftover = count % batch;
        let vendor_per_batch = batch * vendor_unit;
        let mut routes = Vec::new();
        let vendor_gross = vendor_per_batch * batches + leftover * vendor_unit;
        routes.push(json!({
            "item": "Direct NPC sale",
            "units": batch,
            "unit": vendor_unit,
            "gross": vendor_gross,
            "net": vendor_gross,
            "perBatch": vendor_per_batch,
            "source": "NPC · no market tax",
            "updated_at": "2026-11-02",
            "known": true,
            "npc": true,
        }));
        for reward in product["rewards"].as_array().into_iter().flatten() {
            let name = reward[0].as_str().unwrap_or_default();
            let units = reward[1].as_i64().unwrap_or(0);
            let quote = quotes.get(name);
            let value = quote
                .and_then(|quote| quote.get("unit_price"))
                .and_then(Value::as_i64)
                .filter(|value| (*value > 0) && *value <= 1_000_000_000_000)
                .filter(|_| {
                    quote
                        .and_then(|quote| quote.get("price_basis"))
                        .and_then(Value::as_str)
                        != Some("npc_vendor")
                });
            if count > 0 && value.is_none() {
                missing.insert(name.to_owned());
            }
            let gross = value.map(|value| value * units * batches);
            let volume = quote
                .and_then(|quote| quote.get("daily_volume"))
                .and_then(Value::as_f64)
                .filter(|volume| volume.is_finite() && *volume > 0.0);
            routes.push(json!({
                "item": name,
                "units": units,
                "unit": value,
                "gross": gross,
                "net": gross.map(|gross| gross as f64 * retention + if policy == "market" { 0.0 } else { leftover as f64 * vendor_unit as f64 }),
                "perBatch": value.map(|value| value as f64 * units as f64 * retention),
                "known": value.is_some(),
                "npc": false,
                "source": quote.and_then(|quote| quote.get("source")).and_then(Value::as_str).unwrap_or("Unpriced"),
                "updated_at": quote.and_then(|quote| quote.get("updated_at")).and_then(Value::as_str).unwrap_or(""),
                "dailyVolume": volume,
                "marketVolumeDays": volume.map(|volume| units as f64 * batches as f64 / volume),
            }));
        }
        let best = if policy == "market" {
            first_max(
                routes.iter().filter(|route| {
                    route.get("known") == Some(&json!(true))
                        && route.get("npc") == Some(&json!(false))
                }),
                |route| route.get("perBatch").and_then(Value::as_f64).unwrap_or(0.0),
            )
            .cloned()
            .unwrap_or_else(|| {
                json!({"item": "Market quote required", "perBatch": 0, "net": 0, "known": false})
            })
        } else if policy == "best" {
            first_max(
                routes
                    .iter()
                    .filter(|route| route.get("known") == Some(&json!(true))),
                |route| route.get("perBatch").and_then(Value::as_f64).unwrap_or(0.0),
            )
            .cloned()
            .unwrap_or_else(|| json!({"item": "NPC route", "perBatch": vendor_per_batch, "net": vendor_gross, "known": true}))
        } else {
            routes[0].clone()
        };
        if count > 0 {
            for route in &routes {
                let mut row = Map::new();
                row.insert("product".to_owned(), product["name"].clone());
                row.insert("batches".to_owned(), json!(batches));
                row.insert("leftover".to_owned(), json!(leftover));
                if let Some(route) = route.as_object() {
                    for (key, value) in route {
                        row.insert(key.clone(), value.clone());
                    }
                }
                all_routes.push(Value::Object(row));
            }
        }
        let mut entry = product.as_object().cloned().unwrap_or_default();
        entry.insert("count".to_owned(), json!(count));
        entry.insert("batches".to_owned(), json!(batches));
        entry.insert("leftover".to_owned(), json!(leftover));
        entry.insert("best".to_owned(), best);
        entry.insert("routes".to_owned(), Value::Array(routes));
        entry.insert("xp".to_owned(), json!(xp));
        products.push(Value::Object(entry));
    }
    // The shipped report keeps the asset order; only `target_plan` and
    // `build_route` sort a copy by per-batch value.
    let total_batches: i64 = products
        .iter()
        .filter_map(|product| product["batches"].as_i64())
        .sum();
    let cash: f64 = products
        .iter()
        .filter_map(|product| product["best"]["net"].as_f64())
        .sum();
    let complete = products.iter().all(|product| {
        product["batches"].as_i64().unwrap_or(0) == 0 || product["best"]["known"] == json!(true)
    });
    let need = to_target(cp, percent, target);
    let target_batches = ((need - 1e-7).max(0.0) / 900.0).ceil() as i64;

    let current = xp_per_cp(cp).unwrap_or(0);
    let next_xp = current as f64 * (1.0 - percent / 100.0);
    let mut report = Map::new();
    report.insert("cp".to_owned(), json!(cp));
    report.insert("percent".to_owned(), json!(percent));
    report.insert("target".to_owned(), json!(target));
    report.insert("days".to_owned(), json!(horizon));
    report.insert("retention".to_owned(), json!(retention));
    report.insert("income".to_owned(), json!(income));
    report.insert("deploy".to_owned(), json!(deploy));
    report.insert("delay".to_owned(), json!(delay));
    report.insert("split".to_owned(), json!(split));
    report.insert("cashPolicy".to_owned(), json!(policy));
    report.insert("nextXp".to_owned(), json!(next_xp));
    report.insert(
        "nextBatches".to_owned(),
        json!(((next_xp - 1e-7).max(0.0) / 900.0).ceil() as i64),
    );
    report.insert("targetXp".to_owned(), json!(need));
    report.insert("targetBatches".to_owned(), json!(target_batches));
    report.insert(
        "targetReachable".to_owned(),
        json!(target_batches <= total_batches),
    );
    report.insert("totalXp".to_owned(), json!(total_batches * 900));
    report.insert("totalBatches".to_owned(), json!(total_batches));
    report.insert(
        "vendorTotal".to_owned(),
        json!(
            products
                .iter()
                .filter_map(|product| {
                    Some(product["count"].as_i64()? * product["vendor"].as_i64()?)
                })
                .sum::<i64>()
        ),
    );
    report.insert("products".to_owned(), Value::Array(products));
    report.insert("exchangeRoutes".to_owned(), Value::Array(all_routes));
    report.insert(
        "missing".to_owned(),
        json!(missing.into_iter().collect::<Vec<_>>()),
    );
    report.insert(
        "cashTotal".to_owned(),
        if complete { json!(cash) } else { Value::Null },
    );
    report.insert("_cashKnownTotal".to_owned(), json!(cash));
    report.insert("cashComplete".to_owned(), json!(complete));
    report.insert("curveVersion".to_owned(), assets::cp()["version"].clone());
    report.insert("utilization".to_owned(), json!(utilization));
    report.insert("ramp".to_owned(), json!(ramp));
    report.insert("setup".to_owned(), json!(setup));
    report.insert("reserve".to_owned(), json!(reserve));
    report.insert("grindRate".to_owned(), json!(grind_rate));
    report.insert("incomeMode".to_owned(), json!(income_mode));
    let report_value = Value::Object(report);
    let advanced = advance(cp, percent, total_batches as f64 * 900.0);
    let reference = advanced["gained"].as_i64().unwrap_or(0).min(deploy);
    let mut report = report_value.as_object().cloned().unwrap_or_default();
    report.insert("referenceDeployed".to_owned(), json!(reference));
    let mut routes = Vec::new();
    for (key, requested) in [
        ("cash", 0),
        ("cp", total_batches),
        ("target", target_batches.min(total_batches)),
        (
            "split",
            (total_batches as f64 * split / 100.0).floor() as i64,
        ),
    ] {
        routes.push(build_route(&Value::Object(report.clone()), key, requested));
    }
    report.insert("routes".to_owned(), Value::Array(routes));
    let winner = if complete {
        report["routes"]
            .as_array()
            .and_then(|routes| {
                first_max(routes.iter(), |route| {
                    route["future"].as_f64().unwrap_or(0.0)
                })
            })
            .and_then(|route| route["key"].as_str())
            .map(|key| json!(key))
    } else {
        None
    };
    report.insert("winner".to_owned(), winner.unwrap_or(Value::Null));
    Ok(Value::Object(report))
}

/// `cp_planner.build_route`.
pub fn build_route(report: &Value, key: &str, requested: i64) -> Value {
    let mut products = report["products"].as_array().cloned().unwrap_or_default();
    products.sort_by(|left, right| {
        left["best"]["perBatch"]
            .as_f64()
            .unwrap_or(0.0)
            .partial_cmp(&right["best"]["perBatch"].as_f64().unwrap_or(0.0))
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| {
                left["key"]
                    .as_str()
                    .unwrap_or("")
                    .cmp(right["key"].as_str().unwrap_or(""))
            })
    });
    let mut remaining = requested;
    let mut spent = 0.0;
    let mut allocation = Vec::new();
    for product in &products {
        let batches = remaining.min(product["batches"].as_i64().unwrap_or(0));
        remaining -= batches;
        let per_batch = product["best"]["perBatch"].as_f64().unwrap_or(0.0);
        spent += batches as f64 * per_batch;
        allocation.push(json!({
            "key": product["key"],
            "name": product["name"],
            "batches": batches,
            "items": batches * product["batch"].as_i64().unwrap_or(0),
            "remaining": product["count"].as_i64().unwrap_or(0) - batches * product["batch"].as_i64().unwrap_or(0),
            "cashRoute": product["best"]["item"],
        }));
    }
    let used = requested - remaining;
    let finish = advance(
        report["cp"].as_i64().unwrap_or(0),
        report["percent"].as_f64().unwrap_or(0.0),
        used as f64 * 900.0,
    );
    let gained = finish["gained"].as_i64().unwrap_or(0);
    let active = gained.min(report["deploy"].as_i64().unwrap_or(0));
    let income = report["income"].as_f64().unwrap_or(0.0);
    let full_daily = if report["incomeMode"].as_str() == Some("per_cp") {
        active as f64 * income
    } else if report["referenceDeployed"].as_i64().unwrap_or(0) != 0 {
        income * active as f64 / report["referenceDeployed"].as_f64().unwrap_or(1.0)
    } else {
        0.0
    };
    let utilization = report["utilization"].as_f64().unwrap_or(0.0);
    let daily = full_daily * utilization / 100.0;
    let setup = if gained != 0 {
        report["setup"].as_f64().unwrap_or(0.0)
    } else {
        0.0
    };
    let investment = spent + setup;
    let delay = report["delay"].as_f64().unwrap_or(0.0);
    let ramp = report["ramp"].as_f64().unwrap_or(0.0);
    let days = report["days"].as_f64().unwrap_or(0.0);
    let earned = daily * productive_days(days, delay, ramp);
    let effective = productive_days(days, delay, ramp);
    let initial = report["_cashKnownTotal"].as_f64().unwrap_or(0.0) - investment;
    let mut route = Map::new();
    route.insert("key".to_owned(), json!(key));
    if let Some(finish) = finish.as_object() {
        for (name, value) in finish {
            route.insert(name.clone(), value.clone());
        }
    }
    route.insert("batches".to_owned(), json!(used));
    route.insert("xp".to_owned(), json!(used * 900));
    route.insert("cash".to_owned(), json!(initial));
    route.insert("foregone".to_owned(), json!(spent));
    route.insert("setupCost".to_owned(), integral_json(setup));
    route.insert("investment".to_owned(), json!(investment));
    route.insert("allocation".to_owned(), Value::Array(allocation));
    route.insert("daily".to_owned(), json!(daily));
    route.insert("fullDaily".to_owned(), json!(full_daily));
    route.insert("deployed".to_owned(), json!(active));
    route.insert("future".to_owned(), json!(initial + earned));
    route.insert("earnings".to_owned(), json!(earned));
    route.insert("difference".to_owned(), json!(earned - investment));
    route.insert(
        "breakEvenDays".to_owned(),
        payback_days(investment, daily, delay, ramp)
            .map(integral_json)
            .unwrap_or(Value::Null),
    );
    route.insert(
        "requiredPerCpDay".to_owned(),
        if active != 0 && effective != 0.0 && utilization != 0.0 {
            json!(investment / (active as f64 * effective * utilization / 100.0))
        } else {
            Value::Null
        },
    );
    route.insert(
        "recoveryPercent".to_owned(),
        if investment != 0.0 {
            json!((earned / investment * 100.0).min(100.0))
        } else {
            json!(100)
        },
    );
    route.insert(
        "roiPercent".to_owned(),
        if investment != 0.0 {
            json!(100.0 * (earned - investment) / investment)
        } else {
            Value::Null
        },
    );
    route.insert(
        "costPerCp".to_owned(),
        if gained != 0 {
            json!(investment / gained as f64)
        } else {
            Value::Null
        },
    );
    route.insert(
        "costPerDeployedCp".to_owned(),
        if active != 0 {
            json!(investment / active as f64)
        } else {
            Value::Null
        },
    );
    if report["cashComplete"] != json!(true) {
        for field in [
            "cash",
            "foregone",
            "investment",
            "future",
            "difference",
            "breakEvenDays",
            "requiredPerCpDay",
            "recoveryPercent",
            "roiPercent",
            "costPerCp",
            "costPerDeployedCp",
        ] {
            route.insert(field.to_owned(), Value::Null);
        }
    }
    Value::Object(route)
}

/// `cp_planner.target_plan`. Every exchange line is a whole batch; no partial
/// CP and no partial item is credited.
pub fn target_plan(report: &Value) -> Result<Value> {
    let need = report["targetBatches"].as_i64().unwrap_or(0);
    let products = report["products"].as_array().cloned().unwrap_or_default();
    if products
        .iter()
        .any(|product| product["xp"].as_i64() != Some(900))
    {
        return Err(Error::invalid("Unsupported byproduct exchange EXP"));
    }
    let cp = report["cp"].as_i64().unwrap_or(0);
    let percent = report["percent"].as_f64().unwrap_or(0.0);
    let finish = advance(cp, percent, need as f64 * 900.0);
    let make = |key: &str, label: &str, counts: &std::collections::HashMap<String, i64>| -> Value {
        let mut rows = Vec::new();
        let mut cost = 0.0;
        let mut known = true;
        let mut owned_xp = 0i64;
        for product in &products {
            let key = product["key"].as_str().unwrap_or_default();
            let batches = counts.get(key).copied().unwrap_or(0);
            let batch = product["batch"].as_i64().unwrap_or(0);
            let items = batches * batch;
            let owned = product["count"].as_i64().unwrap_or(0);
            let used = product["batches"].as_i64().unwrap_or(0).min(batches);
            owned_xp += used * 900;
            let priced = product["best"]["known"] == json!(true);
            let value = product["best"]["perBatch"]
                .as_f64()
                .filter(|_| priced)
                .map(|per_batch| batches as f64 * per_batch);
            if batches != 0 && !priced {
                known = false;
            }
            if let Some(value) = value {
                cost += value;
            }
            rows.push(json!({
                "key": key,
                "name": product["name"],
                "batch": batch,
                "batches": batches,
                "items": items,
                "owned": owned,
                "usedOwned": owned.min(items),
                "shortage": (items - owned).max(0),
                "leftover": (owned - items).max(0),
                "xp": batches * 900,
                "ownedXp": used * 900,
                "opportunityCost": value,
                "cashRoute": product["best"]["item"],
            }));
        }
        let given: i64 = rows.iter().filter_map(|row| row["batches"].as_i64()).sum();
        let result = advance(cp, percent, given as f64 * 900.0);
        let shortage_items: i64 = rows.iter().filter_map(|row| row["shortage"].as_i64()).sum();
        json!({
            "key": key,
            "label": label,
            "allocation": rows,
            "batches": given,
            "xp": given * 900,
            "ownedXp": owned_xp,
            "missingXp": (need * 900 - owned_xp).max(0),
            "missingBatches": (need - given).max(0),
            "shortageItems": shortage_items,
            "ownedOnly": shortage_items == 0,
            "opportunityCost": if known { json!(cost) } else { Value::Null },
            "reachesTarget": given >= need,
            "result": result,
        })
    };
    let mut singles = Vec::new();
    for product in &products {
        let key = product["key"].as_str().unwrap_or_default();
        let mut counts = std::collections::HashMap::new();
        counts.insert(key.to_owned(), need);
        singles.push(make(
            key,
            &format!("{} only", product["name"].as_str().unwrap_or_default()),
            &counts,
        ));
    }
    let prices_known = products.iter().all(|product| {
        product["batches"].as_i64().unwrap_or(0) == 0 || product["best"]["known"] == json!(true)
    });
    let mut ordered = products.clone();
    if prices_known {
        ordered.sort_by(|left, right| {
            left["best"]["perBatch"]
                .as_f64()
                .unwrap_or(0.0)
                .partial_cmp(&right["best"]["perBatch"].as_f64().unwrap_or(0.0))
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| {
                    left["key"]
                        .as_str()
                        .unwrap_or("")
                        .cmp(right["key"].as_str().unwrap_or(""))
                })
        });
    }
    let mut remaining = need;
    let mut allocation = std::collections::HashMap::new();
    for product in &ordered {
        let batches = remaining.min(product["batches"].as_i64().unwrap_or(0));
        allocation.insert(product["key"].as_str().unwrap_or("").to_owned(), batches);
        remaining -= batches;
    }
    let owned = make(
        "owned",
        if prices_known {
            "Owned combination · lowest opportunity cost"
        } else {
            "Owned combination · unpriced economics"
        },
        &allocation,
    );
    let mut additions: Vec<Value> = products
        .iter()
        .filter(|product| product["best"]["known"] == json!(true))
        .cloned()
        .collect();
    additions.sort_by(|left, right| {
        left["best"]["perBatch"]
            .as_f64()
            .unwrap_or(0.0)
            .partial_cmp(&right["best"]["perBatch"].as_f64().unwrap_or(0.0))
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| {
                left["key"]
                    .as_str()
                    .unwrap_or("")
                    .cmp(right["key"].as_str().unwrap_or(""))
            })
    });
    let top = additions
        .first()
        .cloned()
        .or_else(|| products.first().cloned())
        .unwrap_or_else(|| json!({"key": "", "name": "No product"}));
    let mut completed = allocation.clone();
    *completed
        .entry(top["key"].as_str().unwrap_or("").to_owned())
        .or_insert(0) += remaining;
    let completion = make(
        "completion",
        &format!(
            "Owned mix + additional {}",
            top["name"].as_str().unwrap_or_default()
        ),
        &completed,
    );
    let mut balanced_counts = std::collections::HashMap::new();
    for (index, product) in products.iter().enumerate() {
        balanced_counts.insert(
            product["key"].as_str().unwrap_or("").to_owned(),
            need / products.len().max(1) as i64
                + if (index as i64) < need % products.len().max(1) as i64 {
                    1
                } else {
                    0
                },
        );
    }
    let balanced = make(
        "balanced",
        "Balanced combination · equal EXP shares",
        &balanced_counts,
    );
    let mut levels = std::collections::BTreeSet::new();
    let target = report["target"].as_i64().unwrap_or(0);
    levels.insert(cp);
    if target > cp {
        levels.insert(target);
        for index in 0..25 {
            levels.insert(
                (cp as f64 + (target - cp) as f64 * index as f64 / 24.0 + 0.5).floor() as i64,
            );
        }
    }
    let levels: Vec<i64> = levels.into_iter().collect();
    let mut lines = Vec::new();
    for product in &products {
        let points: Vec<Value> = levels
            .iter()
            .map(|level| {
                json!({
                    "cp": level,
                    "items": ((to_target(cp, percent, *level) - 1e-7).max(0.0) / 900.0).ceil() as i64 * product["batch"].as_i64().unwrap_or(0),
                })
            })
            .collect();
        lines.push(json!({"key": product["key"], "name": product["name"], "points": points}));
    }
    let economic_order_known = products.iter().all(|product| {
        product["batches"].as_i64().unwrap_or(0) == 0 || product["best"]["known"] == json!(true)
    });
    Ok(json!({
        "cp": cp,
        "percent": percent,
        "target": target,
        "requiredXp": report["targetXp"],
        "requiredBatches": need,
        "exchangeXp": need * 900,
        "overshootXp": (need as f64 * 900.0 - report["targetXp"].as_f64().unwrap_or(0.0)).max(0.0),
        "finish": finish,
        "singles": singles,
        "owned": owned,
        "completion": completion,
        "balanced": balanced,
        "lines": lines,
        "economicOrderKnown": economic_order_known,
        "alreadyReached": need == 0,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::loot::Quotes;

    #[test]
    fn explicit_null_modes_are_rejected_instead_of_defaulted() {
        assert!(
            calculate(
                &json!({"incomeMode": null, "counts": {}}),
                &Quotes::default()
            )
            .is_err()
        );
        assert!(
            calculate(
                &json!({"cashPolicy": null, "counts": {}}),
                &Quotes::default()
            )
            .is_err()
        );
        assert!(calculate(&json!({"counts": {}}), &Quotes::default()).is_ok());
    }
}
