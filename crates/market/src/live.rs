//! `playbooks.qualify`, `playbooks.render`, `playbooks.run_check` and `playbooks.economics`: the
//! playbook's own rules, run against real records for agents and workflows.

use crate::format::Playbook;
use crate::{load, report::Report, runtime, store};
use chausar_kernel::{Ctx, Error, Op, Result, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct Which {
    /// An installed playbook.
    #[serde(default)]
    pub installation: Option<String>,
    /// Or a playbook's files, for authoring. Sample answers are used where `answers` has none.
    #[serde(default)]
    pub files: Option<BTreeMap<String, String>>,
    #[serde(default)]
    pub answers: Option<Map<String, Value>>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct QualifyInput {
    #[serde(flatten)]
    pub which: Which,
    /// A record id; its fields are read with objects.get.
    #[serde(default)]
    pub record: Option<String>,
    /// Or the fields themselves.
    #[serde(default)]
    pub fields: Option<Map<String, Value>>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct RenderInput {
    #[serde(flatten)]
    pub which: Which,
    /// The message id.
    #[serde(default)]
    pub message: Option<String>,
    /// Or a ladder of message ids and the step to render (0 is the first).
    #[serde(default)]
    pub sequence: Option<Vec<String>>,
    #[serde(default)]
    pub step: Option<Value>,
    #[serde(default)]
    pub record: Option<String>,
    /// Extra values the template names, such as `report`.
    #[serde(default)]
    pub with: Option<Map<String, Value>>,
    /// The period for `metrics.<id>` the template names, worked out for this record.
    #[serde(flatten)]
    pub scope: crate::metrics::Scope,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct CheckInput {
    #[serde(flatten)]
    pub which: Which,
    pub check: String,
    #[serde(default)]
    pub record: Option<String>,
    /// For checks on messages: the text to check.
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub with: Option<Map<String, Value>>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct MoveInput {
    #[serde(flatten)]
    pub which: Which,
    pub record: String,
    pub event: String,
    /// The version you saw. A different saved version is a conflict.
    #[serde(default)]
    pub version: Option<u32>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct MetricInput {
    #[serde(flatten)]
    pub which: Which,
    pub metric: String,
    #[serde(flatten)]
    pub scope: crate::metrics::Scope,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct EconomicsInput {
    #[serde(flatten)]
    pub which: Which,
}

/// The playbook and the answers to use.
pub(crate) async fn open(c: &Ctx, w: &Which) -> Result<(Playbook, Map<String, Value>)> {
    let (files, stored) = match (&w.installation, &w.files) {
        (Some(id), _) => {
            let ws = c.workspace()?.to_string();
            let inst = c.read(|db| store::get(db, &ws, id))?;
            if inst.kind != "playbook" {
                return Err(Error::invalid(format!("{} is a package, not a playbook.", inst.title)));
            }
            (inst.files, inst.answers)
        }
        (None, Some(f)) => (f.clone(), Map::new()),
        _ => return Err(Error::invalid("Name an installation, or give the playbook's files.")),
    };
    let mut r = Report::default();
    let pb = load::load(&files, &mut r)
        .ok_or_else(|| Error::invalid("The playbook's files do not load. Run playbooks.check to see why."))?;
    let mut answers: BTreeMap<String, Value> = stored.into_iter().collect();
    if let Some(a) = &w.answers {
        answers.extend(a.clone());
    }
    let params = if w.installation.is_some() {
        runtime::live_answers(&pb, &answers)
    } else {
        runtime::sample_answers(&pb, &answers)
    };
    Ok((pb, params))
}

/// Money kept as `{minor, currency}` becomes a decimal in major units, as playbooks write it.
pub fn plain(v: &Value) -> Value {
    match v {
        Value::Object(m) if m.len() == 2 && m.contains_key("minor") && m.contains_key("currency") => {
            let minor = m.get("minor").and_then(Value::as_i64).unwrap_or(0);
            let cur = m.get("currency").and_then(Value::as_str).unwrap_or("");
            let e = chausar_kernel::money::exponent(cur);
            let n = crate::expr::Num::int(minor).div_pow10(e);
            n.to_json()
        }
        Value::Object(m) => Value::Object(m.iter().map(|(k, v)| (k.clone(), plain(v))).collect()),
        Value::Array(a) => Value::Array(a.iter().map(plain).collect()),
        x => x.clone(),
    }
}

/// Values passed in `with`, as templates read them: money as amounts, and records (such as the
/// rows of a query) with their computed fields worked out, as a record's own fields are.
pub(crate) fn rows_of(
    pb: &Playbook,
    with: &Map<String, Value>,
    params: &Map<String, Value>,
    today: &str,
) -> Map<String, Value> {
    fn go(pb: &Playbook, v: &Value, params: &Map<String, Value>, today: &str) -> Value {
        match v {
            Value::Array(a) => Value::Array(a.iter().map(|x| go(pb, x, params, today)).collect()),
            Value::Object(o) => {
                let mut out: Map<String, Value> =
                    o.iter().map(|(k, x)| (k.clone(), go(pb, x, params, today))).collect();
                let ty = o
                    .get("type")
                    .and_then(Value::as_str)
                    .and_then(|t| pb.objects.types.iter().find(|x| x.name == t));
                if let (Some(t), Some(Value::Object(fields))) = (ty, out.get("fields").cloned()) {
                    let mut fields = plain(&Value::Object(fields)).as_object().cloned().unwrap_or_default();
                    for f in t.fields.iter().filter(|f| f.kind == "computed") {
                        let Some(e) = &f.expr else { continue };
                        if let Ok(x) =
                            crate::expr::run(e, &json!({"fields": fields, "params": params, "today": today}))
                        {
                            fields.insert(f.name.clone(), x.to_json());
                        }
                    }
                    out.insert("fields".into(), Value::Object(fields));
                }
                plain(&Value::Object(out))
            }
            x => x.clone(),
        }
    }
    with.iter().map(|(k, v)| (k.clone(), go(pb, v, params, today))).collect()
}

/// A record's context: its fields, state and params, with related records under their field
/// names (`client.business_name`) and computed fields filled.
pub(crate) async fn record(
    c: &Ctx,
    pb: &Playbook,
    id: &str,
    params: &Map<String, Value>,
    with: Option<&Map<String, Value>>,
) -> Result<Value> {
    let o = c.call("objects.get", json!({"id": id})).await?;
    record_context(c, pb, id, &o, params, with).await
}

async fn record_context(
    c: &Ctx,
    pb: &Playbook,
    id: &str,
    o: &Value,
    params: &Map<String, Value>,
    with: Option<&Map<String, Value>>,
) -> Result<Value> {
    let ty = o.get("type").and_then(Value::as_str).unwrap_or("").to_string();
    let state = o.get("state").and_then(Value::as_str).map(str::to_string);
    let mut fields = plain(o.get("fields").unwrap_or(&Value::Null)).as_object().cloned().unwrap_or_default();
    let mut extra = Map::new();
    if let Some(t) = pb.objects.types.iter().find(|t| t.name == ty) {
        for f in &t.fields {
            if f.kind == "computed"
                && fields.get(&f.name).is_none_or(Value::is_null)
                && let Some(e) = &f.expr
                && let Ok(v) =
                    crate::expr::run(e, &json!({"fields": fields, "params": params, "today": today(c)}))
            {
                fields.insert(f.name.clone(), v.to_json());
            }
            if f.kind == "relation"
                && let Some(rid) = fields.get(&f.name).and_then(Value::as_str)
                && let Ok(r) = c.call("objects.get", json!({"id": rid})).await
            {
                let mut rel = plain(r.get("fields").unwrap_or(&Value::Null));
                if let Value::Object(m) = &mut rel {
                    m.insert("state".into(), r.get("state").cloned().unwrap_or(Value::Null));
                }
                extra.insert(f.name.clone(), rel);
            }
        }
    }
    // What outreach has sent about this record. Without the outreach module it is left out, so
    // rules that read it fail closed instead of treating the record as never contacted.
    if c.k.ops().get("outreach.about").is_some() {
        let a = about(c, &ty, id).await?;
        extra.insert("outreach".into(), a);
    }
    // The accounts the owner marked as this record's own, such as a client's mailbox, so a rule
    // can see one is still connected after the work has ended.
    if c.k.ops().get("connections.list").is_some() {
        let all = c.call("connections.list", json!({})).await.unwrap_or_default();
        let mine: Vec<Value> = all
            .as_array()
            .into_iter()
            .flatten()
            .filter(|x| x["belongs_to"]["id"] == id && x["belongs_to"]["type"] == ty.as_str())
            .map(|x| json!({"id": x["id"], "label": x["label"]}))
            .collect();
        extra.insert("mailboxes".into(), Value::Array(mine));
    }
    // Related records see what outreach sent about them too, for rules such as "paid after the
    // first reminder".
    for (name, rel) in extra.iter_mut() {
        if name == "outreach" || !rel.is_object() {
            continue;
        }
        let (Some(rid), Some(rty)) = (fields.get(name).and_then(Value::as_str), rel_type(pb, &ty, name))
        else {
            continue;
        };
        if c.k.ops().get("outreach.about").is_some()
            && let Ok(a) = about(c, &rty, rid).await
        {
            rel["outreach"] = a;
        }
    }
    if let Some(w) = with {
        extra.extend(rows_of(pb, w, params, &today(c)));
    }
    let mut ctx = runtime::record_ctx(
        &ty,
        &Value::Object(fields),
        state.as_deref(),
        params,
        Some(&Value::Object(extra)),
    );
    runtime::decorate(pb, &ty, &mut ctx, Some(&today(c)));
    runtime::clock(&mut ctx, c.k.now(), crate::engine::time::zone(c).name());
    ctx["record"]["id"] = json!(id);
    Ok(ctx)
}

/// Work out every `metrics.<id>` a message names, for its record and period, in code.
pub(crate) async fn metrics_in(
    c: &Ctx,
    pb: &Playbook,
    message: &str,
    scope: &crate::metrics::Scope,
    ctx: &mut Value,
) -> Result<()> {
    let Some(m) = pb.messages.iter().find(|m| m.meta.id == message) else { return Ok(()) };
    let text = format!("{}\n{}", m.meta.subject.clone().unwrap_or_default(), m.body);
    let mut ids: Vec<String> = vec![];
    for (i, _) in text.match_indices("metrics.") {
        let id: String =
            text[i + 8..].chars().take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_').collect();
        if !id.is_empty() && !ids.contains(&id) {
            ids.push(id);
        }
    }
    let mut out = Map::new();
    // `listed.<id>`: the records a metric counts, each with its related records, for a message
    // that names what it counted, with dates.
    let mut listed_ids: Vec<String> = vec![];
    for (i, _) in text.match_indices("listed.") {
        let id: String =
            text[i + 7..].chars().take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_').collect();
        if !id.is_empty() && !listed_ids.contains(&id) {
            listed_ids.push(id);
        }
    }
    let mut listed = Map::new();
    let params = ctx.get("params").and_then(Value::as_object).cloned().unwrap_or_default();
    for id in listed_ids {
        let Some(def) = pb.measure.metrics.iter().find(|x| x.id == id) else { continue };
        let mut sc = scope.clone();
        if def.per.is_none() {
            sc.record = None;
        }
        let rows = crate::metrics::records(c, pb, &id, &today(c), &sc).await?;
        let mut items = vec![];
        for r in rows {
            let ty = r.get("type").and_then(Value::as_str).unwrap_or_default().to_string();
            let mut item = rows_of(pb, &Map::from_iter([("x".to_string(), r.clone())]), &params, &today(c))
                .remove("x")
                .unwrap_or(Value::Null);
            if let Some(t) = pb.objects.types.iter().find(|t| t.name == ty) {
                for f in t.fields.iter().filter(|f| f.kind == "relation") {
                    let Some(rid) = r.pointer(&format!("/fields/{}", f.name)).and_then(Value::as_str) else {
                        continue;
                    };
                    if let Ok(o) = c.call("objects.get", json!({"id": rid})).await {
                        item[f.name.as_str()] = plain(o.get("fields").unwrap_or(&Value::Null));
                    }
                }
            }
            items.push(item);
        }
        listed.insert(id, Value::Array(items));
    }
    if let Value::Object(o) = ctx {
        o.insert("listed".into(), Value::Object(listed));
    }
    for id in ids {
        let Some(def) = pb.measure.metrics.iter().find(|x| x.id == id) else { continue };
        let mut sc = scope.clone();
        if def.per.is_none() {
            sc.record = None;
        }
        if def.period.is_none() {
            (sc.from, sc.to, sc.period, sc.last_days) = (None, None, None, None);
            (sc.recorded_after, sc.recorded_until) = (None, None);
        }
        let v = crate::metrics::scoped(c, pb, &id, &today(c), &sc, 0).await?;
        // A message reads the figure itself, money as an amount, as it reads a record's fields.
        out.insert(id, plain(v.get("value").unwrap_or(&Value::Null)));
    }
    if let Value::Object(o) = ctx {
        o.insert("metrics".into(), Value::Object(out));
    }
    Ok(())
}

/// The related type of a relation field.
fn rel_type(pb: &Playbook, ty: &str, field: &str) -> Option<String> {
    pb.objects.types.iter().find(|t| t.name == ty)?.fields.iter().find(|f| f.name == field)?.to.clone()
}

/// What outreach sent about a record, with `first_sent_on`: the day the first message to anyone
/// about it really left.
pub(crate) async fn about(c: &Ctx, ty: &str, id: &str) -> Result<Value> {
    let mut a = c.call("outreach.about", json!({"type": ty, "id": id})).await?;
    let mut first: Option<i64> = None;
    for s in a["sequences"].as_array().cloned().unwrap_or_default() {
        if s["sent"].as_u64().unwrap_or(0) == 0 {
            continue;
        }
        let Some(sid) = s["id"].as_str() else { continue };
        if let Ok(v) = c.call("outreach.get", json!({"id": sid})).await {
            for st in v["steps"].as_array().into_iter().flatten() {
                if let Some(t) = st["sent_at"].as_i64() {
                    first = Some(first.map_or(t, |f| f.min(t)));
                }
            }
        }
    }
    a["first_sent_on"] =
        first.map(|t| json!(crate::show::iso(t.div_euclid(86_400_000)))).unwrap_or(Value::Null);
    Ok(a)
}

/// The workspace's day. Days are counted in UTC for now.
/// Today in the workspace's own time zone, as `YYYY-MM-DD`.
pub(crate) fn today(c: &Ctx) -> String {
    crate::engine::time::local_day(c, c.k.now())
}

fn loose(c: &Ctx, pb: &Playbook, params: &Map<String, Value>, with: Option<&Map<String, Value>>) -> Value {
    let mut m = with.map(|w| rows_of(pb, w, params, &today(c))).unwrap_or_default();
    m.insert("params".into(), Value::Object(params.clone()));
    let mut v = Value::Object(m);
    runtime::decorate(pb, "", &mut v, Some(&today(c)));
    runtime::clock(&mut v, c.k.now(), crate::engine::time::zone(c).name());
    v
}

/// A metric as `playbooks.metric` gives it.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MetricOutput {
    /// One figure, or nothing when there are not enough records yet to say.
    #[serde(default)]
    pub value: Option<Value>,
    /// For a metric put into bands or groups: one row each.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<Value>,
    #[serde(default)]
    pub unit: Option<String>,
    /// For a metric with a filter: the records it counted, so a bill or a message can list them.
    #[serde(default)]
    pub counted: Vec<Value>,
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("playbooks.qualify", "Score a prospect")
            .describe("Score a record against the playbook's qualification rules. Returns the points, the reasons, the tier and its action, or why it is disqualified."),
        |c: Ctx, i: QualifyInput| async move {
            let (pb, params) = open(&c, &i.which).await?;
            let fields = match (&i.record, &i.fields) {
                (Some(id), _) => record(&c, &pb, id, &params, None).await?.get("fields").cloned().unwrap_or_default(),
                (None, Some(f)) => plain(&Value::Object(f.clone())),
                _ => return Err(Error::invalid("Give a record or its fields.")),
            };
            let q = runtime::qualify(&pb, &fields, &params);
            if !q.problems.is_empty() {
                return Err(Error::invalid(format!("The rules could not be evaluated: {}", q.problems.join("; "))));
            }
            Ok(q)
        },
    );
    s.ops.add(
        Op::read("playbooks.render", "Write a message from its template")
            .describe("Fill one of the playbook's message templates from a record. Refuses when a value the message needs is missing, and lists wording problems in the result. Nothing is sent."),
        |c: Ctx, i: RenderInput| async move {
            let (pb, params) = open(&c, &i.which).await?;
            let mut ctx = match &i.record {
                Some(r) => record(&c, &pb, r, &params, i.with.as_ref()).await?,
                None => loose(&c, &pb, &params, i.with.as_ref()),
            };
            let id = match (&i.message, &i.sequence) {
                (Some(m), _) => m.clone(),
                (None, Some(seq)) => {
                    // The next step of the ladder is how many outreach has already sent.
                    let step = i.step.clone().or_else(|| ctx.pointer("/outreach/sent").cloned());
                    let Some(n) = step.as_ref().and_then(runtime::number) else {
                        return Err(Error::missing("outreach", "How many reminders were sent is not known, so the next one cannot be chosen."));
                    };
                    let n = n.to_i64().max(0) as usize;
                    seq.get(n).cloned().ok_or_else(|| {
                        Error::invalid(format!("All {} steps of the sequence have been used.", seq.len()))
                    })?
                }
                _ => return Err(Error::invalid("Name a message, or a sequence.")),
            };
            let mut scope = i.scope.clone();
            scope.record = i.record.clone();
            // A report since the last one: the window comes from the mark kept for this
            // installation, record and message.
            let window = match (scope.since_last_report, &i.which.installation, &i.record) {
                (false, _, _) => None,
                (true, Some(inst), Some(r)) => {
                    let ty = ctx.pointer("/record/type").and_then(Value::as_str).unwrap_or_default().to_string();
                    let w = crate::since::window(&c, inst, r, &ty, &id).await?;
                    scope.recorded_after = w.after;
                    scope.recorded_until = Some(w.until);
                    let o = c.call("objects.get", json!({"id": r})).await?;
                    let first = o["created_at"].as_i64().map(|t| crate::engine::time::local_day(&c, t)).unwrap_or_else(|| today(&c));
                    ctx["report"] = w.as_value(&first, &today(&c));
                    Some(w)
                }
                (true, None, Some(_)) => {
                    // Authoring, with no installation to keep a mark for: everything so far.
                    scope.recorded_until = Some(c.k.now());
                    ctx["report"] = json!({"first": true, "last_on": null, "from": today(&c), "to": today(&c)});
                    None
                }
                (true, _, None) => {
                    return Err(Error::invalid("A report since the last one is about a record: give record."));
                }
            };
            metrics_in(&c, &pb, &id, &scope, &mut ctx).await?;
            let out = runtime::render(&pb, &id, &ctx)
                .map_err(|e| Error::missing("value", format!("{id} cannot be written yet: {e}")))?;
            if let Some(w) = &window {
                crate::since::drafted(&c, w, &today(&c), &out.body)?;
            }
            Ok(out)
        },
    );
    s.ops.add(
        Op::read("playbooks.run_check", "Run a quality check")
            .describe("Run one of the playbook's rule checks on a record or a text. Judge checks return needs_judge with their rubric."),
        |c: Ctx, i: CheckInput| async move {
            let (pb, params) = open(&c, &i.which).await?;
            let final_notice = crate::final_notice::required(&pb, &i.check);
            // Erasure depends on the saved record and Outreach, never on caller-supplied context.
            let with = if final_notice { None } else { i.with.as_ref() };
            let mut ctx = match &i.record {
                Some(r) => record(&c, &pb, r, &params, with).await?,
                None => loose(&c, &pb, &params, with),
            };
            if final_notice {
                let confirmed = crate::final_notice::confirmed(&c, &pb, &ctx)?;
                ctx["outreach"]["final_notice_confirmed"] = json!(confirmed);
            }
            if let (Some(t), Value::Object(m)) = (&i.text, &mut ctx) {
                m.insert("text".into(), Value::String(t.clone()));
            }
            runtime::run_check(&pb, &i.check, &ctx).map_err(Error::invalid)
        },
    );
    s.ops.add(
        Op::write("playbooks.move", "Move a record after checking the playbook's rules")
            .describe("Check the playbook's guard for this stage change on the record, then make it with objects.move. Pass the reviewed version to require that it still matches when the move is saved."),
        |c: Ctx, i: MoveInput| async move {
            let (pb, params) = open(&c, &i.which).await?;
            let record = c.call("objects.get", json!({"id": i.record})).await?;
            if let Some(version) = i.version {
                let current = u32::deserialize(&record["version"])?;
                chausar_business::objects::check_version(current, version)?;
            }
            let ctx = record_context(&c, &pb, &i.record, &record, &params, None).await?;
            let ty = ctx.pointer("/record/type").and_then(Value::as_str).unwrap_or("").to_string();
            let from = ctx.get("state").and_then(Value::as_str).unwrap_or("").to_string();
            runtime::transition(&pb, &ty, &from, &i.event, &ctx)
                .map_err(|why| Error::invalid(format!("Cannot {} from {from}: {why}.", i.event)))?;
            let mut input = json!({"id": i.record, "event": i.event});
            if let Some(version) = i.version {
                input["version"] = json!(version);
            }
            c.call("objects.move", input).await
        },
    );
    s.ops.add(
        Op::read("playbooks.metric", "Work out a playbook metric")
            .describe("A metric from the playbook's measures, worked out in code: a query, a formula over other metrics, groups put into bands, or rows that meet a rule. Give `record` for a metric counted per record, and `period` (2026-12) or `from` and `to` for one counted per period. Returns {value} or {rows}."),
        |c: Ctx, i: MetricInput| async move {
            let (pb, _) = open(&c, &i.which).await?;
            let v = crate::metrics::scoped(&c, &pb, &i.metric, &today(&c), &i.scope, 0).await?;
            Ok(serde_json::from_value::<MetricOutput>(v)?)
        },
    );
    s.ops.add(
        Op::read("playbooks.economics", "Work out the unit economics").describe(
            "Evaluate the playbook's economics formulas with the owner's answers and the stated assumptions.",
        ),
        |c: Ctx, i: EconomicsInput| async move {
            let (pb, params) = open(&c, &i.which).await?;
            Ok(json!({"lines": runtime::economics(&pb, &params)}))
        },
    );
}
