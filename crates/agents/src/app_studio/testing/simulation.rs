//! Match the fixed controls in the local preview. Inputs passed here have already been
//! validated by blueprint::parse or blueprint::check. Nothing writes back to the project.
use serde_json::{Value, json};
use std::time::{Duration, Instant};

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}

fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

fn initial(bp: &Value) -> Value {
    let mut state = bp["initialState"].as_object().cloned().unwrap_or_default();
    for field in state.values_mut() {
        if let Some(rows) = field.as_array_mut() {
            for (i, row) in rows.iter_mut().enumerate() {
                let id = text(row, "id").trim();
                let label = String::from_utf16_lossy(
                    &text(row, "label").encode_utf16().take(200).collect::<Vec<_>>(),
                );
                *row = json!({"id": if id.is_empty() { format!("item_{}", i+1) } else { id.to_owned() },
                    "label": label, "done": truthy(&row["done"])});
            }
        }
    }
    Value::Object(state)
}

fn number(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() <= 9_007_199_254_740_991.0 { json!(n as i64) } else { json!(n) }
}

fn increment(state: &mut Value, key: &str, delta: f64, control: &Value, counter: &Value) {
    let limit = |k: &str| control[k].as_f64().or_else(|| counter[k].as_f64());
    let next = state[key].as_f64().unwrap_or_default() + delta;
    state[key] = number(next.max(limit("min").unwrap_or(f64::MIN)).min(limit("max").unwrap_or(f64::MAX)));
}

fn submit(state: &mut Value, b: &Value, key: &str) -> Result<(), &'static str> {
    let field = text(b, "addToListKey");
    if field.is_empty() || field == key {
        return Err("control");
    }
    let rows = list(&state[field]);
    if rows.len() >= 100 {
        return Err("full");
    }
    let draft = text(state, key);
    if draft.contains(['\r', '\n']) || draft.encode_utf16().count() > 200 {
        return Err("text");
    }
    let label = draft.trim();
    if label.is_empty() {
        return Err("empty");
    }
    let mut n = rows.len() + 1;
    while rows.iter().any(|r| r["id"] == format!("item_{n}")) {
        n += 1;
    }
    let mut updated = rows.to_vec();
    updated.push(json!({"id":format!("item_{n}"), "label":label, "done":false}));
    state[field] = Value::Array(updated);
    state[key] = json!("");
    Ok(())
}

fn step(blocks: &[Value], start: &Value, state: &mut Value, s: &Value) -> Result<(), &'static str> {
    let b = blocks.iter().find(|b| b["id"] == s["blockId"]).ok_or("missing")?;
    let key = text(b, "stateKey");
    let kind = text(s, "kind");
    let counter = || {
        blocks
            .iter()
            .find(|other| other["type"] == "counter" && other["stateKey"] == key)
            .unwrap_or(&Value::Null)
    };
    match (text(b, "type"), kind) {
        ("counter", "increment" | "decrement" | "press_key")
            if kind != "press_key" || s["key"] != "Enter" =>
        {
            let up = kind == "increment" || (kind == "press_key" && s["key"] == "ArrowUp");
            let delta = b["step"].as_f64().unwrap_or(1.0) * if up { 1.0 } else { -1.0 };
            let times = if kind == "press_key" { 1 } else { s["times"].as_u64().unwrap_or(1) };
            for _ in 0..times {
                let current = state[key].as_f64().unwrap_or_default();
                if (up && current >= b["max"].as_f64().unwrap_or(f64::MAX))
                    || (!up && current <= b["min"].as_f64().unwrap_or(f64::MIN))
                {
                    return Err("limit");
                }
                increment(state, key, delta, b, counter());
            }
        }
        ("toggle", "toggle") => state[key] = json!(!truthy(&state[key])),
        ("choice", "choose") => {
            let options = list(&b["options"]);
            if !options.iter().any(|o| o["value"] == s["value"]) {
                return Err("option");
            }
            if state[key].as_str().unwrap_or_else(|| text(&options[0], "value")) != text(s, "value") {
                state[key] = s["value"].clone();
            }
        }
        ("text_input", "press_key") if s["key"] == "Enter" => submit(state, b, key)?,
        ("text_input", "type" | "add_item") => {
            let to_list = b["addToListKey"].is_string();
            if !to_list && kind == "add_item" {
                return Err("control");
            }
            let input = text(s, if kind == "type" { "text" } else { "label" });
            if input.contains(['\r', '\n']) || input.encode_utf16().count() > if to_list { 200 } else { 2048 }
            {
                return Err("text");
            }
            state[key] = json!(input);
            if kind == "add_item" {
                submit(state, b, key)?;
            }
        }
        ("checklist", "toggle_item") => {
            let filter = text(state, text(b, "filterKey"));
            let visible = |item: &Value| match filter {
                "open" => item["done"] != true,
                "done" => item["done"] == true,
                _ => true,
            };
            let rows = list(&state[key]);
            let index = usize::try_from(s["index"].as_u64().ok_or("row")?).map_err(|_| "row")?;
            let (i, item) =
                rows.iter().enumerate().filter(|(_, row)| visible(row)).nth(index).ok_or("row")?;
            state[key][i]["done"] = json!(item["done"] != true);
        }
        ("action_button", "press_action") => match text(b, "action") {
            "reset_state" => *state = start.clone(),
            "clear_done" => {
                state[key] = Value::Array(
                    list(&state[key]).iter().filter(|row| row["done"] != true).cloned().collect(),
                )
            }
            "set_state" => state[key] = b["value"].clone(),
            "increment" => increment(state, key, b["delta"].as_f64().unwrap_or(1.0), &Value::Null, counter()),
            _ => return Err("control"),
        },
        _ => return Err("control"),
    }
    Ok(())
}

fn metric(b: &Value, state: &Value) -> Option<String> {
    let v = state.get(text(b, "stateKey"))?;
    let agg = text(b, "aggregation");
    let value = match agg {
        "list_total" => v.as_array()?.len().to_string(),
        "list_done" | "list_open" => {
            v.as_array()?.iter().filter(|row| row["done"] == (agg == "list_done")).count().to_string()
        }
        "multiply" | "quote_total" => {
            let mut total = v.as_f64()?
                * if agg == "multiply" && b.get("factorKey").is_none() {
                    1.0
                } else {
                    state[text(b, "factorKey")].as_f64()?
                };
            if agg == "quote_total" {
                if let Some(key) = b["rushKey"].as_str()
                    && state[key].as_bool()?
                {
                    total += b["rushBonus"].as_f64().unwrap_or_default();
                }
                if let Some(key) = b["discountKey"].as_str() {
                    total *= match state[key].as_str()? {
                        "repeat" => 0.9,
                        "bulk" => 0.85,
                        _ => 1.0,
                    };
                }
                total = total.max(0.0);
            }
            if !total.is_finite() {
                return None;
            }
            // JavaScript Math.round breaks ties toward positive infinity.
            let floor = total.floor();
            (if total - floor >= 0.5 { floor + 1.0 } else { floor }).to_string()
        }
        _ if v.is_array() => list(v).len().to_string(),
        _ if v.is_number() => v.as_f64()?.to_string(),
        _ => v.as_str().map_or_else(|| v.to_string(), str::to_string),
    };
    Some(format!("{}{}{}", text(b, "prefix"), value, text(b, "suffix")))
}

fn assertion(state: &Value, metrics: &Value, a: &Value) -> Value {
    let value = &state[text(a, "stateKey")];
    let actual = match text(a, "kind") {
        "metric_equals" => metrics[text(a, "blockId")].clone(),
        "list_length" if value.is_array() => json!(list(value).len()),
        "list_done_count" if value.is_array() => {
            json!(list(value).iter().filter(|r| r["done"] == true).count())
        }
        "state_equals" if !value.is_array() => value.clone(),
        _ => Value::Null,
    };
    let passed = !actual.is_null()
        && (actual == a["expected"] || (actual.is_number() && actual.as_f64() == a["expected"].as_f64()));
    json!({"kind":a["kind"], "target":a.get("stateKey").unwrap_or(&a["blockId"]),
        "actual":actual, "expected":a["expected"], "passed":passed})
}

pub(super) fn run(bp: &Value, check: &Value, ms: u32) -> (&'static str, Value) {
    let clock = Instant::now();
    let expired = || clock.elapsed() >= Duration::from_millis(ms.into());
    let start = initial(bp);
    let mut state = start.clone();
    let blocks = list(&bp["blocks"]);
    let mut steps = vec![];
    let mut assertions = vec![];
    let mut metrics = json!({});
    let mut failed = false;
    for s in list(&check["steps"]) {
        if expired() {
            break;
        }
        let error = step(blocks, &start, &mut state, s).err();
        let observed = blocks
            .iter()
            .find(|b| b["id"] == s["blockId"])
            .map(|b| &state[text(b, "stateKey")])
            .filter(|v| v.is_boolean() || v.is_number());
        steps.push(json!({"kind":s["kind"], "blockId":s["blockId"], "ok":error.is_none(),
            "error":error, "value":observed}));
        if error.is_some() {
            failed = true;
            break;
        }
    }
    for b in blocks.iter().filter(|b| b["type"] == "metric") {
        if expired() {
            break;
        }
        metrics[text(b, "id")] = json!(metric(b, &state));
    }
    for a in list(&check["assertions"]) {
        if expired() {
            break;
        }
        let result = assertion(&state, &metrics, a);
        failed |= result["passed"] != true;
        assertions.push(result);
    }
    let status = if expired() {
        "time_limit"
    } else if failed {
        "failed"
    } else if !assertions.is_empty() {
        "passed"
    } else if !steps.is_empty() {
        "steps_completed"
    } else {
        "empty"
    };
    (
        status,
        json!({"check_id":check["id"], "steps":steps, "assertions":assertions,
        "metrics":metrics, "final_state":state, "duration_ms":clock.elapsed().as_millis() as u64}),
    )
}
