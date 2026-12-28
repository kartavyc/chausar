//! The playbook validator. It loads a playbook, checks its shape and every reference, checks tools
//! against a real engine's registry, and runs the test scenarios. Operations of modules the engine
//! does not have are reported as `blocked`, never passed silently.

mod careers;
pub mod probe;
pub mod rules;
pub mod senders;
pub mod standins;
pub mod tools;

use crate::expr;
use crate::format::*;
use crate::load;
use crate::report::{Level, Problem, Report, locate};
use crate::runtime;
use chausar_kernel::{Actor, Code, Ctx, Kernel};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub fn kind_name(k: ScenarioKind) -> &'static str {
    match k {
        ScenarioKind::Normal => "normal",
        ScenarioKind::MissingInformation => "missing information",
        ScenarioKind::Duplicate => "duplicate",
        ScenarioKind::Timeout => "timeout",
        ScenarioKind::UnauthorisedChange => "unauthorised change",
        ScenarioKind::PushyClient => "pushy client",
        ScenarioKind::Edge => "edge",
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ScenarioResult {
    pub id: String,
    pub title: String,
    pub file: String,
    pub passed: usize,
    pub failed: usize,
    pub blocked: usize,
    /// Every message that left the sandbox mailboxes, in order: to whom, on which day of the
    /// story, its words, and the steps that prepared and released it.
    #[serde(default)]
    pub transcript: Vec<Sent>,
}

/// One message that left, as a person reading the scenario's correspondence would want it.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Sent {
    /// Its place in the scenario's correspondence, from 1.
    pub n: usize,
    /// The day and time in the workspace's time zone, `YYYY-MM-DD HH:MM`.
    pub at: String,
    pub to: String,
    /// The mailbox it left from.
    pub from: Option<String>,
    pub subject: Option<String>,
    pub text: String,
    /// The channel when it is not mail, such as `whatsapp`, and the approved template it used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
    /// What outreach was told it was for, and the record it is about.
    pub purpose: Option<String>,
    pub about: Option<String>,
    /// The scenario step that prepared it, and the one that let it leave.
    pub prepared_by: Option<String>,
    pub released_by: String,
    /// What went with it: each file's name and size, as the recipient sees them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CheckReport {
    pub playbook: Option<String>,
    pub version: Option<String>,
    /// `pass`: no errors and nothing blocked. `incomplete`: no errors, but some checks need modules
    /// this engine lacks. `fail`: errors to fix.
    pub verdict: Verdict,
    pub errors: usize,
    pub warnings: usize,
    pub blocked: usize,
    pub problems: Vec<Problem>,
    pub scenarios: Vec<ScenarioResult>,
    /// Operations registered in the engine it was checked against.
    pub engine_ops: usize,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Pass,
    Incomplete,
    Fail,
}

/// Check a playbook given as files. `others` are other playbooks in the library, compared for
/// copied text.
pub async fn check(
    k: &Kernel,
    files: &BTreeMap<String, String>,
    others: &[(String, BTreeMap<String, String>)],
) -> CheckReport {
    let mut r = Report::default();
    let pb = load::load(files, &mut r);
    let mut scenarios = Vec::new();
    if let Some(pb) = &pb {
        let effects = step_effects(k, pb).await;
        rules::run(&mut rules::Ctx { pb, k, r: &mut r, effects: &effects });
        copied(pb, others, &mut r);
        // Nothing a test, a workflow or a routine would run may reach past the checking
        // engine's own records and stand-ins. If anything would, no scenario runs at all.
        let unsafe_ops = unsafe_steps(k, pb, &mut r).await;
        let made = probe::install(k, pb, &mut r).await;
        if unsafe_ops == 0 {
            // The scenarios share one engine and its clock, which only goes forward. The ordinary
            // path goes first, so its story starts on the day it was written for.
            let mut order: Vec<&Scenario> = pb.tests.iter().collect();
            order.sort_by_key(|s| s.kind != ScenarioKind::Normal);
            for s in order {
                if let Some(m) = k.ext::<standins::Model>() {
                    m.set(s.model.clone());
                }
                scenarios.push(run_scenario(k, pb, s, &mut r, &made).await);
            }
            event_workflows_ran(k, pb, &made, &mut r).await;
        }
    }
    r.sort();
    let (errors, warnings, blocked) =
        (r.count(Level::Error), r.count(Level::Warning), r.count(Level::Blocked));
    CheckReport {
        playbook: pb.as_ref().map(|p| p.manifest.id.clone()),
        version: pb.as_ref().map(|p| p.manifest.version.clone()),
        verdict: if errors > 0 {
            Verdict::Fail
        } else if blocked > 0 {
            Verdict::Incomplete
        } else {
            Verdict::Pass
        },
        errors,
        warnings,
        blocked,
        problems: r.problems,
        scenarios,
        engine_ops: k.ops().iter().count(),
    }
}

/// Report every operation in a workflow step, a routine or a test step that a check may not
/// run. Returns how many there are.
/// A workflow started by an event, such as a reply, must have really run in some scenario.
async fn event_workflows_ran(k: &Kernel, pb: &Playbook, made: &BTreeMap<String, String>, r: &mut Report) {
    if k.ops().get("workflows.runs").is_none() {
        return;
    }
    let c: Ctx = chausar_kernel::testkit::owner(k);
    for w in pb.workflows.iter().filter(|w| !rules::runs::started_by_hand(w)) {
        let Some(wid) = made.get(&format!("workflow:{}", w.id)) else { continue };
        let ran = c
            .call("workflows.runs", json!({"workflow_id": wid, "limit": 1}))
            .await
            .ok()
            .is_some_and(|v| v["runs"].as_array().is_some_and(|a| !a.is_empty()));
        if !ran {
            r.push(
                Level::Error,
                "workflow_not_run",
                &format!("workflows/{}.json", w.id),
                None,
                "",
                format!(
                    "No scenario made {} run: nothing it starts on happened. Whatever it does is unproven.",
                    w.id
                ),
            )
            .fix = Some(
                "Add a scenario step that causes it, such as a reply to a message it listens for.".into(),
            );
        }
    }
}

/// The real effect of every workflow step's call as written, by `workflow:node`, asked of the
/// engine. Steps whose input cannot be judged before it runs are left out.
async fn step_effects(k: &Kernel, pb: &Playbook) -> BTreeMap<String, chausar_kernel::Effect> {
    let mut out = BTreeMap::new();
    for w in &pb.workflows {
        for n in &w.definition.nodes {
            let Some(t) = n.config.get("tool").and_then(Value::as_str) else { continue };
            let input = n.config.get("input").cloned().unwrap_or_else(|| json!({}));
            if let Some(e) = standins::real_effect(k, t, &input).await {
                out.insert(format!("{}:{}", w.id, n.id), e);
            }
        }
    }
    out
}

async fn unsafe_steps(k: &Kernel, pb: &Playbook, r: &mut Report) -> usize {
    let mut n = 0;
    for w in &pb.workflows {
        let file = format!("workflows/{}.json", w.id);
        for node in &w.definition.nodes {
            if let Some(t) = node.config.get("tool").and_then(Value::as_str)
                && let Err(why) = standins::allowed(k, t, node.config.get("input")).await
            {
                n += 1;
                r.push(
                    Level::Error,
                    "check_refused",
                    &file,
                    None,
                    "",
                    format!("Step {} cannot be checked: {why} No scenario was run.", node.id),
                );
            }
        }
    }
    for (i, rt) in pb.routines.routines.iter().enumerate() {
        for op in [rt.action.get("op"), rt.check.as_ref().and_then(|c| c.get("op"))]
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            if let Err(why) = standins::allowed(k, op, rt.action.get("input")).await {
                n += 1;
                r.push(
                    Level::Error,
                    "check_refused",
                    "routines.yaml",
                    None,
                    &format!("routines.{i}"),
                    format!("{} cannot be checked: {why} No scenario was run.", rt.title),
                );
            }
        }
    }
    for s in &pb.tests {
        let file = format!("tests/{}.yaml", s.id);
        for st in &s.steps {
            if let crate::format::TestStep::Owner { op, .. } = st
                && !standins::OWNER_STEPS.contains(&op.as_str())
            {
                n += 1;
                r.push(
                    Level::Error,
                    "check_refused",
                    &file,
                    None,
                    "",
                    format!(
                        "An owner step may do only {}, not {op}. No scenario was run.",
                        standins::OWNER_STEPS.join(", ")
                    ),
                );
            }
            let crate::format::TestStep::Call { op, input, .. } = st else { continue };
            if let Err(why) = standins::allowed(k, op, Some(input)).await {
                n += 1;
                r.push(Level::Error, "check_refused", &file, None, "", format!("{why} No scenario was run."));
            }
        }
    }
    n
}

/// Long lines of instructions, skills, messages and research that appear word for word in another
/// playbook. Fifty playbooks made from one template are one playbook. Structure (explain lines,
/// transitions, schedules) may look alike: any author writes it the same way.
fn prose(path: &str) -> bool {
    ["messages/", "instructions/", "skills/", "research/", "samples/"].iter().any(|d| path.starts_with(d))
        || matches!(path, "business.yaml" | "sales.yaml" | "README.md")
}

fn copied(pb: &Playbook, others: &[(String, BTreeMap<String, String>)], r: &mut Report) {
    let norm = |l: &str| l.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    for (other, files) in others {
        if *other == pb.manifest.id {
            continue;
        }
        let theirs: BTreeSet<String> = files
            .iter()
            .filter(|(p, _)| prose(p))
            .flat_map(|(_, t)| t.lines().map(norm))
            .filter(|l| l.len() >= 80)
            .collect();
        for (path, text) in &pb.files {
            if !prose(path) {
                continue;
            }
            let lines: Vec<(usize, String)> = text
                .lines()
                .enumerate()
                .map(|(i, l)| (i + 1, norm(l)))
                .filter(|(_, l)| l.len() >= 80)
                .collect();
            let same: Vec<usize> =
                lines.iter().filter(|(_, l)| theirs.contains(l)).map(|(i, _)| *i).collect();
            if !same.is_empty() && (same.len() >= 3 || same.len() * 4 >= lines.len().max(1)) {
                r.push(Level::Error, "copied_text", path, Some(same[0]), "", format!("{} long lines are the same as in the playbook {other}.", same.len()))
                    .fix("Write this for this business: its customers, its documents, its rules. Shared know-how belongs in a skill both use.");
            }
        }
    }
}

struct Run<'a> {
    pb: &'a Playbook,
    s: &'a Scenario,
    r: &'a mut Report,
    passed: usize,
    failed: usize,
    blocked: usize,
    records: BTreeMap<String, FixtureRecord>,
    params: Map<String, Value>,
    /// What the check's install made, by item key.
    made: BTreeMap<String, String>,
    /// Fixture records created in the engine for workflow runs, by reference.
    real: Option<BTreeMap<String, String>>,
    /// The event sequence when the scenario started, to count what was sent.
    since: i64,
    /// Which step prepared each message, by the id of its outreach step, with the fingerprint it
    /// had then.
    preparers: BTreeMap<String, (String, String)>,
    /// Which step approved each message, by the id of its outreach step.
    approvers: BTreeMap<String, String>,
    /// Messages in the sandbox outbox before this scenario, and what left since.
    outbox: usize,
    transcript: Vec<Sent>,
    /// Runs already known to have failed, so each is reported once.
    failed_runs: BTreeSet<String>,
}
impl Run<'_> {
    fn line(&self, i: usize) -> Option<usize> {
        self.pb.files.get(&self.s.path).and_then(|t| locate(t, &format!("steps.{i}")))
    }
    fn fail(&mut self, i: usize, msg: String) {
        self.failed += 1;
        let line = self.line(i);
        self.r.push(
            Level::Error,
            "scenario_failed",
            &self.s.path,
            line,
            &format!("steps.{i}"),
            format!("{}: {msg}", self.s.id),
        );
    }
    fn block(&mut self, i: usize, msg: String) {
        self.blocked += 1;
        let line = self.line(i);
        self.r.push(
            Level::Blocked,
            "scenario_blocked",
            &self.s.path,
            line,
            &format!("steps.{i}"),
            format!("{}: {msg}", self.s.id),
        );
    }
    fn ok(&mut self, cond: bool, i: usize, msg: impl FnOnce() -> String) {
        if cond { self.passed += 1 } else { self.fail(i, msg()) }
    }
    fn today(&self) -> String {
        self.s.today.clone().unwrap_or_else(|| crate::format::DEFAULT_TODAY.into())
    }
    fn record(&mut self, i: usize, name: &str) -> Option<FixtureRecord> {
        let r = self.records.get(name).cloned();
        if r.is_none() {
            self.fail(i, format!("there is no fixture record \"{name}\""));
        }
        r
    }
}

async fn run_scenario(
    k: &Kernel,
    pb: &Playbook,
    s: &Scenario,
    r: &mut Report,
    made: &BTreeMap<String, String>,
) -> ScenarioResult {
    let mut records = BTreeMap::new();
    for fx in &s.fixtures {
        let Some(text) = pb.files.get(fx) else { continue };
        let Some(file) = load::parse_file::<FixtureFile>(r, fx, text) else { continue };
        for (i, rec) in file.records.into_iter().enumerate() {
            match pb.objects.types.iter().find(|t| t.name == rec.object_type) {
                None => {
                    r.push(
                        Level::Error,
                        "unknown_type",
                        fx,
                        locate(text, &format!("records.{i}.type")),
                        "",
                        format!("There is no type {}.", rec.object_type),
                    );
                }
                Some(t) => {
                    for f in rec.fields.keys() {
                        if !t.fields.iter().any(|x| &x.name == f) {
                            r.push(
                                Level::Error,
                                "unknown_field",
                                fx,
                                locate(text, &format!("records.{i}.fields.{f}")),
                                "",
                                format!("{} has no field {f}.", t.name),
                            );
                        }
                    }
                    for f in t.fields.iter().filter(|f| f.required) {
                        if !rec.fields.contains_key(&f.name) {
                            r.push(
                                Level::Error,
                                "missing_field",
                                fx,
                                locate(text, &format!("records.{i}")),
                                "",
                                format!("{} needs {} (required).", rec.reference, f.name),
                            );
                        }
                    }
                }
            }
            records.insert(rec.reference.clone(), rec);
        }
    }
    let params = runtime::sample_answers(pb, &s.answers);
    // Computed fields are filled the way the engine would, so checks and messages see them.
    let today = s.today.clone().unwrap_or_else(|| crate::format::DEFAULT_TODAY.into());
    for rec in records.values_mut() {
        let Some(t) = pb.objects.types.iter().find(|t| t.name == rec.object_type) else { continue };
        for f in t.fields.iter().filter(|f| f.kind == "computed") {
            let Some(e) = &f.expr else { continue };
            let ctx = json!({"fields": rec.fields, "params": params, "today": today});
            match crate::expr::run(e, &ctx) {
                Ok(v) => {
                    let _ = rec.fields.insert(f.name.clone(), v.to_json());
                }
                Err(err) => {
                    r.push(
                        Level::Error,
                        "bad_expression",
                        &s.path,
                        None,
                        "",
                        format!("{}.{} could not be computed for {}: {err}", t.name, f.name, rec.reference),
                    );
                }
            }
        }
    }
    let since = k.db().last_seq().unwrap_or(0);
    let mut run = Run {
        pb,
        s,
        r,
        passed: 0,
        failed: 0,
        blocked: 0,
        records,
        params,
        made: made.clone(),
        real: None,
        since,
        preparers: BTreeMap::new(),
        approvers: BTreeMap::new(),
        outbox: outbox_len(k).await,
        transcript: vec![],
        // Runs that failed in an earlier scenario are that scenario's, not this one's.
        failed_runs: {
            let mut before = BTreeSet::new();
            let _ = failed_runs(k, &mut before).await;
            before
        },
    };
    let model = k.ext::<standins::Model>();
    for (i, step) in s.steps.iter().enumerate() {
        if let Some(m) = &model {
            let what = serde_json::to_value(step)
                .ok()
                .and_then(|v| v.as_object().and_then(|o| o.keys().next().cloned()))
                .unwrap_or_default();
            let what = match step {
                crate::format::TestStep::Workflow { id, .. } => format!("workflow {id}"),
                crate::format::TestStep::Call { op, .. } => format!("call {op}"),
                _ => what,
            };
            m.at(&s.path, i + 1, &what);
        }
        step_run(k, &mut run, i, step).await;
        correspondence(k, &mut run, i, step).await;
        // A run this step set off that failed is this step's failure too, with the run's reason.
        for why in failed_runs(k, &mut run.failed_runs).await {
            run.fail(i, why);
        }
        // A question nobody scripted is this step's failure, named where the author can fix it.
        if let Some(m) = &model {
            for why in m.missed() {
                run.fail(i, why);
            }
        }
    }
    // Records a scenario made in the engine are put away, so the next scenario starts clean.
    if let Some(real) = run.real.take() {
        let c: Ctx = chausar_kernel::testkit::owner(k);
        for id in real.values() {
            let _ = c.call("objects.archive", json!({"id": id})).await;
        }
    }
    ScenarioResult {
        id: s.id.clone(),
        title: s.title.clone(),
        file: s.path.clone(),
        passed: run.passed,
        failed: run.failed,
        blocked: run.blocked,
        transcript: run.transcript,
    }
}

async fn outbox_len(k: &Kernel) -> usize {
    let c: Ctx = chausar_kernel::testkit::owner(k);
    c.call("sandbox.outbox", json!({}))
        .await
        .ok()
        .and_then(|v| v["messages"].as_array().map(Vec::len))
        .unwrap_or(0)
}

/// What a step was, in words, for the correspondence.
fn step_words(i: usize, step: &TestStep) -> String {
    let what = match step {
        TestStep::Workflow { id, .. } => format!("the workflow {id} ran"),
        TestStep::Call { op, .. } if op == "sandbox.belongs" => {
            "the scenario marked a mailbox as a client's in place of the owner (a test, not the owner's own act)".into()
        }
        TestStep::Call { op, .. } if op == "sandbox.disconnect" => {
            "the scenario disconnected a mailbox in place of the owner (a test, not the owner's own act)".into()
        }
        TestStep::Call { op, .. } => format!("{op} was called as the owner"),
        TestStep::Owner { op, .. } => format!(
            "the owner (in this check) did {op} after the check read what it showed (a test, not the owner's own act)"
        ),
        TestStep::Approve { to: Some(to), .. } => format!(
            "the scenario approved the waiting texts to {to} for this test"
        ),
        TestStep::Approve { to: None, .. } => {
            "the scenario approved every waiting text in place of the owner (a test approval, not the owner's)".into()
        }
        TestStep::Answer { workflow, step, choice, .. } => format!(
            "the scenario chose \"{choice}\" at {workflow}'s step {step} in place of the owner (a test choice, not the owner's)"
        ),
        TestStep::Reply { from, unrelated: true, .. } => format!("{from} wrote in a new conversation"),
        TestStep::Reply { from, unrelated: false, .. } => format!("{from} wrote back"),
        TestStep::NextDay { days } => format!("{days} day(s) passed"),
        TestStep::NextHours { hours } => format!("{hours} hour(s) passed"),
        TestStep::ClockTo { at } => format!("the clock moved on to {at}"),
        _ => "a check step".into(),
    };
    format!("step {}: {what}", i + 1)
}

/// After each step: note which sequences it prepared, and write down every message that left.
async fn correspondence(k: &Kernel, run: &mut Run<'_>, i: usize, step: &TestStep) {
    if k.ops().get("sandbox.outbox").is_none() {
        return;
    }
    let c: Ctx = chausar_kernel::testkit::owner(k);
    let words = step_words(i, step);
    // Every message waiting for a yes, whatever day it is due, by the step it sends (what leaves is
    // keyed by that). One written again (a moved appointment) was prepared by the step that did it.
    if k.ops().get("outreach.list").is_some()
        && let Ok(l) = c.call("outreach.list", json!({})).await
    {
        for s in l["sequences"].as_array().into_iter().flatten().filter(|s| s["state"] == "needs_approval") {
            let Ok(v) = c.call("outreach.get", json!({"id": s["id"]})).await else { continue };
            for st in v["steps"].as_array().into_iter().flatten().filter(|st| st["state"] == "draft") {
                if let (Some(id), Some(fp)) = (st["id"].as_str(), st["fingerprint"].as_str()) {
                    let known = run.preparers.get(id).is_some_and(|(f, _)| f == fp);
                    if !known {
                        run.preparers.insert(id.to_string(), (fp.to_string(), words.clone()));
                    }
                }
            }
        }
    }
    let Ok(out) = c.call("sandbox.outbox", json!({"after": run.outbox})).await else { return };
    let mailboxes: Vec<Value> = c
        .call("connections.list", json!({}))
        .await
        .ok()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    let tz = crate::engine::time::zone(&c);
    // Messages that left at the same moment went side by side; they are written down by time,
    // then by whom they went to and what about, so the correspondence reads the same on every run.
    let mut left = out["messages"].as_array().cloned().unwrap_or_default();
    left.sort_by(|a, b| {
        let key = |m: &Value| {
            (
                m["at"].as_i64(),
                m["to"].as_str().map(str::to_string),
                m["subject"].as_str().map(str::to_string),
            )
        };
        key(a).cmp(&key(b))
    });
    for m in left {
        run.outbox += 1;
        let seq = m["key"]
            .as_str()
            .and_then(|k| k.strip_prefix("outreach:"))
            .and_then(|k| k.rsplit_once(':'))
            .map(|x| x.0.to_string());
        let about = match (m["meta"]["about"]["type"].as_str(), m["meta"]["about"]["id"].as_str()) {
            (Some(t), Some(id)) => {
                let title = c
                    .call("objects.get", json!({"id": id}))
                    .await
                    .ok()
                    .and_then(|o| o["title"].as_str().map(str::to_string));
                Some(format!("{t} {}", title.unwrap_or_else(|| id.to_string())))
            }
            _ => None,
        };
        let at = m["at"].as_i64().unwrap_or(0);
        let when = chrono::TimeZone::timestamp_millis_opt(&tz, at)
            .single()
            .map(|t| t.format("%Y-%m-%d %H:%M").to_string())
            .unwrap_or_default();
        run.transcript.push(Sent {
            n: run.transcript.len() + 1,
            at: when,
            to: m["to"].as_str().unwrap_or_default().to_string(),
            from: m["meta"]["from"].as_str().map(|id| match mailboxes.iter().find(|x| x["id"] == id) {
                Some(x) if x["belongs_to"]["title"].is_string() => {
                    format!(
                        "{id}, which belongs to {}",
                        x["belongs_to"]["title"].as_str().unwrap_or_default()
                    )
                }
                _ => id.to_string(),
            }),
            subject: m["subject"].as_str().map(str::to_string),
            text: m["text"].as_str().unwrap_or_default().to_string(),
            channel: m["channel"].as_str().filter(|c| *c != "mail").map(str::to_string),
            template: m["meta"]["template"]["name"].as_str().map(str::to_string),
            purpose: m["meta"]["purpose"].as_str().map(str::to_string),
            about,
            prepared_by: seq.as_ref().and_then(|s| run.preparers.get(s).map(|(_, w)| w.clone())),
            // One approved for a set time left later, when the clock reached it.
            files: m["meta"]["files"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|f| {
                    let kb = f["size"].as_u64().unwrap_or(0).div_ceil(1024);
                    format!("{} ({kb} KB)", f["name"].as_str().unwrap_or("a file"))
                })
                .collect(),
            released_by: match seq.as_ref().and_then(|s| run.approvers.get(s)) {
                Some(yes) if *yes != words => format!("{yes}; it left at its set time, at {words}"),
                _ => words.clone(),
            },
        });
    }
}

/// A related record as rules see it: its fields, plus `state`.
fn related(rec: &FixtureRecord) -> Value {
    let mut m = rec.fields.clone();
    m.insert("state".into(), json!(rec.state));
    Value::Object(m)
}

fn fields_of(rec: &FixtureRecord) -> Value {
    Value::Object(rec.fields.clone())
}

async fn step_run(k: &Kernel, run: &mut Run<'_>, i: usize, step: &TestStep) {
    let pb = run.pb;
    match step {
        TestStep::Qualify { record, expect } => {
            let Some(rec) = run.record(i, record) else { return };
            let q = runtime::qualify(pb, &fields_of(&rec), &run.params);
            if !q.problems.is_empty() {
                return run.fail(i, format!("rules could not be evaluated: {}", q.problems.join("; ")));
            }
            if let Some(d) = &expect.disqualified {
                let got = q.disqualified.as_ref().map(|x| x.0.clone());
                return run.ok(got.as_deref() == Some(d), i, || {
                    format!("expected disqualified by {d}, got {got:?}")
                });
            }
            if let Some((id, _)) = &q.disqualified {
                return run.fail(i, format!("{record} was disqualified by {id}"));
            }
            if let Some(t) = &expect.tier {
                run.ok(q.tier.as_deref() == Some(t), i, || {
                    format!("expected tier {t}, got {:?} with {} points", q.tier, q.points)
                });
            }
            if let Some(p) = expect.points {
                run.ok(q.points == p, i, || format!("expected {p} points, got {}", q.points));
            }
        }
        TestStep::Check { id, record, message, with, expect } => {
            let ctx = if let Some(m) = message {
                let base = scenario_ctx(k, run, i, record.as_deref(), with.as_ref());
                let Some(base) = base else { return };
                match runtime::render(pb, m, &base) {
                    Ok(out) => {
                        json!({"text": out.body, "subject": out.subject, "channel": out.channel, "params": run.params, "fields": base.get("fields")})
                    }
                    Err(e) => return run.fail(i, format!("message {m} did not render: {e}")),
                }
            } else {
                match scenario_ctx(k, run, i, record.as_deref(), with.as_ref()) {
                    Some(c) => c,
                    None => return,
                }
            };
            // Once the scenario has real records, what outreach knows about one is the truth.
            let mut ctx = ctx;
            let real = record.as_deref().and_then(|n| {
                Some((run.real.as_ref()?.get(n)?.clone(), run.records.get(n)?.object_type.clone()))
            });
            if let (Some((rid, ty)), None, true) = (real, message, k.ops().get("outreach.about").is_some()) {
                let c = chausar_kernel::testkit::owner(k);
                if let Ok(v) = c.call("outreach.about", json!({"type": ty, "id": rid})).await {
                    ctx["outreach"] = v;
                    // Its dates are the engine's, so today is too.
                    ctx["today"] = json!(crate::show::iso(k.clock().now().div_euclid(86_400_000)));
                }
            }
            match runtime::run_check(pb, id, &ctx) {
                Ok(res) if res.needs_judge => run.block(
                    i,
                    format!("{id} is a judge check; it is reviewed by a model and not run by the validator"),
                ),
                Ok(res) => {
                    let want = *expect == crate::format::Verdict::Pass;
                    run.ok(res.pass == want, i, || {
                        format!(
                            "check {id} expected to {}, but it {}",
                            if want { "pass" } else { "fail" },
                            if res.pass { "passed" } else { "failed" }
                        )
                    });
                }
                Err(e) => run.fail(i, format!("check {id}: {e}")),
            }
        }
        TestStep::Render { message, record, with, expect } => {
            let Some(ctx) = scenario_ctx(k, run, i, record.as_deref(), with.as_ref()) else { return };
            match (runtime::render(pb, message, &ctx), &expect.refused) {
                (Err(e), Some(want)) => run.ok(e.contains(want.as_str()), i, || {
                    format!("refused with \"{e}\", expected \"{want}\"")
                }),
                (Err(e), None) => run.fail(i, format!("{message} did not render: {e}")),
                (Ok(_), Some(want)) => {
                    run.fail(i, format!("{message} rendered, but should have been refused ({want})"))
                }
                (Ok(out), None) => {
                    let text = format!("{}\n{}", out.subject.clone().unwrap_or_default(), out.body);
                    if !out.problems.is_empty() {
                        return run.fail(
                            i,
                            format!("the rendered text breaks the rules: {}", out.problems.join(" ")),
                        );
                    }
                    for c in &expect.contains {
                        run.ok(text.contains(c.as_str()), i, || format!("{message} should contain \"{c}\""));
                    }
                    for c in &expect.absent {
                        run.ok(!text.contains(c.as_str()), i, || {
                            format!("{message} should not contain \"{c}\"")
                        });
                    }
                }
            }
        }
        TestStep::Economics { expect } => {
            let lines = runtime::economics(pb, &run.params);
            for (id, want) in expect {
                let got = lines.iter().find(|l| &l.id == id).and_then(|l| l.value.clone());
                let want_n = runtime::number(want);
                let same = match (&got, want_n) {
                    (Some(g), Some(w)) => expr::Num::parse(g) == Some(w.round(2)),
                    _ => false,
                };
                run.ok(same, i, || {
                    format!("{id}: expected {want}, got {}", got.clone().unwrap_or_else(|| "nothing".into()))
                });
            }
        }
        TestStep::Transition { record, event, expect } => {
            let Some(rec) = run.record(i, record) else { return };
            let Some(t) = pb.objects.types.iter().find(|t| t.name == rec.object_type) else {
                return run.fail(i, "unknown type".into());
            };
            let from = rec
                .state
                .clone()
                .or_else(|| t.states.as_ref().and_then(|s| s.states.first().map(|x| x.name.clone())))
                .unwrap_or_default();
            // The same names a live move gives the guard: related records, outreach, today.
            let Some(ctx) = scenario_ctx(k, run, i, Some(record), None) else { return };
            match runtime::transition(pb, &t.name, &from, event, &ctx) {
                Ok(to) => run
                    .ok(&to == expect, i, || format!("{event} from {from} went to {to}, expected {expect}")),
                Err(e) => run.ok(expect == "refused", i, || {
                    format!("{event} from {from} was refused ({e}), expected {expect}")
                }),
            }
        }
        TestStep::Form { answers, expect } => {
            let res = runtime::form(pb, answers);
            let (mut a, mut b) = (res.missing.clone(), expect.missing.clone());
            a.sort();
            b.sort();
            run.ok(a == b, i, || format!("missing answers: expected {b:?}, got {a:?}"));
            let (mut a, mut b) = (res.invalid.clone(), expect.invalid.clone());
            a.sort();
            b.sort();
            run.ok(a == b, i, || format!("invalid answers: expected {b:?}, got {a:?}"));
        }
        TestStep::Call { op, input, expect } => {
            let input = if input.to_string().contains("$fixture:") {
                match real_fixtures(k, run).await {
                    Some(real) => with_fixtures(input, &real),
                    None => {
                        return run.fail(i, "the fixture records could not be created in the engine".into());
                    }
                }
            } else {
                input.clone()
            };
            let input = with_records(k, pb, &input).await;
            // `$installation` is the playbook as installed for the check.
            let input = match run.made.get("$installation") {
                Some(id) => serde_json::from_str(
                    &input.to_string().replace("\"$installation\"", &json!(id).to_string()),
                )
                .unwrap_or(input),
                None => input,
            };
            call(k, run, i, op, input, expect).await
        }
        TestStep::Owner { op, input, expect } => {
            let input = with_records(k, pb, input).await;
            match standins::as_owner(k, op, &input).await {
                Ok(input) => {
                    let ctx: Ctx = chausar_kernel::testkit::owner(k);
                    let res = ctx.call(op, input).await;
                    expect_result(run, i, op, res, expect)
                }
                Err(why) => run.fail(i, why),
            }
        }
        TestStep::Workflow { id, input, answers, choices, expect } => {
            if !pb.workflows.iter().any(|w| &w.id == id) {
                return run.fail(i, format!("there is no workflow {id}"));
            }
            if k.ops().get("workflows.run").is_none() {
                return run.block(
                    i,
                    "workflows.run needs the workflows module, which this engine does not have yet".into(),
                );
            }
            let Some(wid) = run.made.get(&format!("workflow:{id}")).cloned() else {
                return run.block(i, format!("the workflow {id} was not installed, so it cannot run"));
            };
            let Some(real) = real_fixtures(k, run).await else {
                return run.fail(i, "the fixture records could not be created in the engine".into());
            };
            let input = with_records(k, pb, &with_fixtures(input, &real)).await;
            match run_workflow(k, &wid, input, answers, choices).await {
                Ok(out) => match &expect.output {
                    Some(want) => run.ok(contains(&out, want), i, || {
                        format!("the run gave {out}, which does not contain {want}")
                    }),
                    None if expect.code.is_some() => {
                        run.fail(i, "the run finished, but a refusal was expected".into())
                    }
                    None => run.passed += 1,
                },
                Err(e) => run.fail(i, format!("the run of {id} did not finish: {e}")),
            }
        }
        TestStep::Answer { workflow, step, choice } => {
            let Some(wid) = run.made.get(&format!("workflow:{workflow}")).cloned() else {
                return run
                    .block(i, format!("the workflow {workflow} was not installed, so nothing of it waits"));
            };
            settle_runs(k).await;
            let c: Ctx = chausar_kernel::testkit::owner(k);
            let qs = match c.call("workflows.questions", json!({})).await {
                Ok(v) => v,
                Err(e) => return run.fail(i, e.message),
            };
            let mut found = None;
            for q in qs.as_array().into_iter().flatten().rev() {
                if q["workflow_id"].as_str() != Some(wid.as_str()) {
                    continue;
                }
                let qid = q["id"].as_str().unwrap_or_default().to_string();
                let Ok(st) = c.call("workflows.step_get", json!({"id": qid})).await else { continue };
                if st["node_id"].as_str() == Some(step.as_str()) {
                    found = Some(qid);
                    break;
                }
            }
            let Some(qid) = found else {
                let requests = match c.call("approvals.list", json!({"state": "pending"})).await {
                    Ok(v) => v,
                    Err(e) => return run.fail(i, e.message),
                };
                let mut matches = requests.as_array().into_iter().flatten().filter(|r| {
                    let Ok(Actor::Workflow { workflow_id, step: Some(tag), .. }) =
                        serde_json::from_value(r["actor"].clone())
                    else {
                        return false;
                    };
                    workflow_id == wid && tag.split('@').next() == Some(step.as_str())
                });
                let (Some(request), None) = (matches.next(), matches.next()) else {
                    return run
                        .fail(i, format!("no unique run of {workflow} is waiting for a person at {step}"));
                };
                let result =
                    answer_step_approval(&c, &request["id"], &request["facts"]["bound"], step, choice).await;
                match result {
                    Ok(()) => {
                        settle_runs(k).await;
                        run.passed += 1;
                    }
                    Err(e) => run.fail(i, e),
                }
                return;
            };
            match c
                .call(
                    "workflows.answer",
                    json!({"id": qid, "choice": choice,
                           "note": "Scenario test: chosen by the playbook check, not by the owner."}),
                )
                .await
            {
                Ok(_) => {
                    settle_runs(k).await;
                    run.passed += 1;
                }
                Err(e) => run.fail(i, format!("{step}: {}", e.message)),
            }
        }
        TestStep::NextDay { days } if *days > MAX_DAYS => {
            run.fail(
                i,
                format!(
                    "next_day asks for {days} days; a scenario step moves the clock at most {MAX_DAYS} days."
                ),
            );
        }
        TestStep::NextHours { hours } if *hours > MAX_DAYS * 24 => {
            run.fail(i, format!("next_hours asks for {hours} hours; a scenario step moves the clock at most {MAX_DAYS} days."));
        }
        TestStep::NextHours { hours } => {
            k.clock().advance(i64::from(*hours) * 3_600_000);
            settle_runs(k).await;
            run.passed += 1;
        }
        TestStep::ClockTo { at } => {
            let Some(t) = at.split_once(':').and_then(|(h, m)| {
                chrono::NaiveTime::from_hms_opt(h.trim().parse().ok()?, m.trim().parse().ok()?, 0)
            }) else {
                return run.fail(i, format!("clock_to wants a time such as 14:30, not \"{at}\""));
            };
            let c: Ctx = chausar_kernel::testkit::owner(k);
            let tz = crate::engine::time::zone(&c);
            let now = k.now();
            let next = chrono::TimeZone::timestamp_millis_opt(&tz, now).single().and_then(|n| {
                [0u64, 1, 2].into_iter().find_map(|d| {
                    let day = n.date_naive() + chrono::Days::new(d);
                    chrono::TimeZone::from_local_datetime(&tz, &day.and_time(t))
                        .earliest()
                        .map(|x| x.timestamp_millis())
                        .filter(|x| *x > now)
                })
            });
            match next {
                Some(x) => {
                    k.clock().advance(x - now);
                    settle_runs(k).await;
                    run.passed += 1;
                }
                None => run.fail(i, format!("{at} could not be reached in the business's time zone")),
            }
        }
        TestStep::NextDay { days } => {
            // To ten in the morning of that day, where the business is, so a story's days start
            // at the start of a working day rather than drifting through it.
            let c: Ctx = chausar_kernel::testkit::owner(k);
            let tz = crate::engine::time::zone(&c);
            let now = k.now();
            let morning = chrono::TimeZone::timestamp_millis_opt(&tz, now).single().and_then(|t| {
                let day = t.date_naive() + chrono::Duration::days(i64::from(*days));
                chrono::TimeZone::from_local_datetime(&tz, &day.and_hms_opt(10, 0, 0)?).single()
            });
            let step = morning.map(|m| m.timestamp_millis() - now).filter(|d| *d > 0);
            k.clock().advance(step.unwrap_or(i64::from(*days) * 86_400_000));
            run.passed += 1;
        }
        TestStep::Approve { expect, to } => {
            if k.ops().get("outreach.prepared").is_none() || k.ops().get("outreach.approve").is_none() {
                return run.block(
                    i,
                    "approving needs the outreach module, which this engine does not have yet".into(),
                );
            }
            match approve_waiting(k, to.as_deref()).await {
                Ok(steps) => {
                    let n = steps.len();
                    let words = step_words(i, step);
                    for s in steps {
                        run.approvers.insert(s, words.clone());
                    }
                    run.ok(n == *expect, i, || {
                        format!("{n} texts were waiting for approval, expected {expect}")
                    })
                }
                Err(e) => run.fail(i, format!("approving failed: {e}")),
            }
        }
        TestStep::Sent { expect } => {
            if k.ops().get("outreach.start").is_none() {
                return run.block(
                    i,
                    "counting sends needs the outreach module, which this engine does not have yet".into(),
                );
            }
            let n = k
                .db()
                .events_after(run.since, 100_000)
                .unwrap_or_default()
                .iter()
                .filter(|e| e.topic == "outreach" && e.kind == "sent")
                .count();
            run.ok(n == *expect, i, || format!("{n} messages were sent, expected {expect}"));
        }
        TestStep::Reply { from, text, expect, unrelated, reply_to_subject, unverified } => {
            if k.ops().get("sandbox.receive").is_none() || k.ops().get("outreach.start").is_none() {
                return run.block(i, "answering needs the outreach module and the sandbox mailboxes".into());
            }
            // A reply is a later delivery, even when the sandbox clock was parked at the send.
            k.clock().advance(1);
            let c = chausar_kernel::testkit::owner(k);
            let id = match c
                .call(
                    "sandbox.receive",
                    json!({"from": from, "text": text, "unrelated": unrelated,
                    "reply_to_subject": reply_to_subject, "unverified": unverified}),
                )
                .await
            {
                Ok(v) => v["message_id"].as_str().unwrap_or_default().to_string(),
                Err(e) => return run.fail(i, e.message),
            };
            let mut kind = None;
            for _ in 0..2400 {
                let heard =
                    k.db().events_after(run.since, 100_000).unwrap_or_default().into_iter().find(|e| {
                        e.topic == "outreach" && e.kind == "heard" && e.data["message_id"] == id.as_str()
                    });
                if let Some(e) = heard {
                    kind = e.data["reply"].as_str().map(str::to_string);
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            }
            let Some(kind) = kind else {
                return run.fail(i, format!("outreach never heard the answer from {from}"));
            };
            settle_runs(k).await;
            run.ok(&kind == expect, i, || format!("outreach read it as {kind}, expected {expect}"));
        }
    }
}

/// Runs that failed since last asked, each as "<workflow> failed at <step>: <reason>".
async fn failed_runs(k: &Kernel, seen: &mut BTreeSet<String>) -> Vec<String> {
    if k.ops().get("workflows.runs").is_none() {
        return vec![];
    }
    let c: Ctx = chausar_kernel::testkit::owner(k);
    let Ok(v) = c.call("workflows.runs", json!({})).await else { return vec![] };
    let mut out = vec![];
    for r in v["runs"].as_array().into_iter().flatten() {
        let Some(id) = r["id"].as_str() else { continue };
        if r["state"] != "failed" || !seen.insert(id.to_string()) {
            continue;
        }
        let detail = c.call("workflows.run_get", json!({"id": id})).await.unwrap_or_default();
        let why = detail.get("error").or(detail.get("problem")).map(Value::to_string).unwrap_or_default();
        let name = r["workflow_title"].as_str().or(r["title"].as_str()).unwrap_or("a workflow");
        out.push(format!("a run of {name} that this step set off failed: {why}"));
    }
    out
}

/// Wait for workflow runs that are queued or running to stop moving.
async fn settle_runs(k: &chausar_kernel::Kernel) {
    let c = chausar_kernel::testkit::owner(k);
    // Quiet means: every listener has heard every event, no run moving and no job due, three looks
    // in a row. The listeners are asked first: what one of them starts is there when it has heard.
    let mut quiet = 0;
    for _ in 0..4800 {
        let unheard: bool = k
            .db()
            .read(|c| {
                Ok(c.query_row(
                    "SELECT EXISTS(SELECT 1 FROM event_cursors WHERE seq<(SELECT coalesce(max(seq),0) FROM events))",
                    [],
                    |r| r.get(0),
                )?)
            })
            .unwrap_or(false);
        let runs_busy = c.call("workflows.runs", json!({})).await.ok().is_some_and(|v| {
            v["runs"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|r| matches!(r["state"].as_str(), Some("queued" | "running")))
        });
        let now = k.now();
        let jobs_due: i64 = k
            .db()
            .read(|c| {
                Ok(c.query_row(
                    "SELECT COUNT(*) FROM jobs WHERE (state='queued' AND run_at<=?1) OR state='running'",
                    [now],
                    |r| r.get(0),
                )?)
            })
            .unwrap_or(0);
        if unheard || runs_busy || jobs_due > 0 {
            quiet = 0;
        } else {
            quiet += 1;
            if quiet >= 3 {
                return;
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
}

fn scenario_ctx(
    k: &Kernel,
    run: &mut Run<'_>,
    i: usize,
    record: Option<&str>,
    with: Option<&Value>,
) -> Option<Value> {
    let today = run.today();
    match record {
        Some(name) => {
            let rec = run.record(i, name)?;
            // Related fixture records appear under their field name with their state, as the
            // live operations give them.
            let mut extra = Map::new();
            if let Some(t) = run.pb.objects.types.iter().find(|t| t.name == rec.object_type) {
                for f in t.fields.iter().filter(|f| f.kind == "relation") {
                    let target =
                        rec.fields.get(&f.name).and_then(Value::as_str).and_then(|r| run.records.get(r));
                    if let Some(other) = target {
                        extra.insert(f.name.clone(), related(other));
                    }
                }
            }
            let mut o = crate::format::no_outreach();
            if let (Some(Value::Object(given)), Value::Object(all)) = (rec.outreach.clone(), &mut o) {
                all.extend(given);
            }
            extra.insert("outreach".into(), o);
            if let Some(Value::Object(w)) = with {
                extra.extend(w.clone());
            }
            let mut ctx = runtime::record_ctx(
                &rec.object_type,
                &fields_of(&rec),
                rec.state.as_deref(),
                &run.params,
                Some(&Value::Object(extra)),
            );
            runtime::decorate(run.pb, &rec.object_type, &mut ctx, Some(&today));
            let c: Ctx = chausar_kernel::testkit::owner(k);
            runtime::clock(&mut ctx, k.now(), crate::engine::time::zone(&c).name());
            Some(ctx)
        }
        None => {
            let mut m = with.and_then(|w| w.as_object().cloned()).unwrap_or_default();
            m.insert("params".into(), Value::Object(run.params.clone()));
            let mut ctx = Value::Object(m);
            runtime::decorate(run.pb, "", &mut ctx, Some(&today));
            let c: Ctx = chausar_kernel::testkit::owner(k);
            runtime::clock(&mut ctx, k.now(), crate::engine::time::zone(&c).name());
            Some(ctx)
        }
    }
}

async fn call(k: &Kernel, run: &mut Run<'_>, i: usize, op: &str, input: Value, expect: &CallExpect) {
    if k.ops().get(op).is_none() {
        let module = tools::module_of(op).unwrap_or("unknown");
        return if tools::CONTRACT.iter().any(|c| c.0 == op) {
            run.block(i, format!("{op} needs the {module} module, which this engine does not have yet"))
        } else {
            run.fail(i, format!("there is no operation {op}"))
        };
    }
    if let Err(why) = standins::allowed(k, op, Some(&input)).await {
        return run.fail(i, why);
    }
    let ctx: Ctx = chausar_kernel::testkit::owner(k);
    let res = ctx.call(op, input).await;
    expect_result(run, i, op, res, expect)
}

/// Whether what an operation returned is what the step expected.
fn expect_result(
    run: &mut Run<'_>,
    i: usize,
    op: &str,
    res: chausar_kernel::Result<Value>,
    expect: &CallExpect,
) {
    match (res, &expect.code) {
        (Ok(out), None) => {
            if let Some(want) = &expect.output {
                run.ok(contains(&out, want), i, || {
                    format!("{op} returned {out}, which does not contain {want}")
                });
            } else {
                run.passed += 1;
            }
        }
        (Ok(_), Some(code)) => run.fail(i, format!("{op} succeeded, expected {code}")),
        (Err(e), Some(code)) => {
            let got = chausar_kernel::enum_str(&e.code).unwrap_or_default();
            run.ok(&got == code, i, || format!("{op} failed with {got}, expected {code}"))
        }
        (Err(e), None) if e.code == Code::Missing => run.block(i, format!("{op}: {}", e.message)),
        (Err(e), None) => run.fail(i, format!("{op} failed: {}", e.message)),
    }
}

/// Whether `want` is contained in `got`: objects by key, arrays by element, values by equality.
pub fn contains(got: &Value, want: &Value) -> bool {
    match (got, want) {
        (Value::Object(g), Value::Object(w)) => {
            w.iter().all(|(k, v)| g.get(k).is_some_and(|x| contains(x, v)))
        }
        (Value::Array(g), Value::Array(w)) => w.iter().all(|v| g.iter().any(|x| contains(x, v))),
        _ => got == want,
    }
}

/// Create the scenario's fixture records in the engine (once), so workflows work on real
/// records. Money becomes `{minor, currency}`, references become ids, and each record is moved
/// to its stage along the playbook's transitions.
async fn real_fixtures(k: &Kernel, run: &mut Run<'_>) -> Option<BTreeMap<String, String>> {
    if let Some(r) = &run.real {
        return Some(r.clone());
    }
    let c: Ctx = chausar_kernel::testkit::owner(k);
    // The business whose invoices these are: a stand-in address, so a bill is not held for details the
    // owner will give in real life. A stand-in GSTIN too, in Maharashtra, for a story that adds GST; it is printed only when GST is added.
    if let Ok(ws) = c.workspace() {
        let id = ws.to_string();
        let _ = c
            .call("workspaces.update", json!({"id": id, "settings": {"address": "1 Stand-in Road, Pune 411001 (check only)", "gstin": "27AAPFU0939F1ZV", "state": "Maharashtra"}}))
            .await;
    }
    let cur = run.pb.manifest.currency.clone().unwrap_or_else(|| "INR".into());
    let mut ids: BTreeMap<String, String> = BTreeMap::new();
    let mut left: Vec<FixtureRecord> = run.records.values().cloned().collect();
    while !left.is_empty() {
        let before = left.len();
        let mut later = Vec::new();
        for rec in left {
            let t = run.pb.objects.types.iter().find(|t| t.name == rec.object_type)?;
            let mut fields = Map::new();
            let mut ready = true;
            for (name, v) in &rec.fields {
                let Some(f) = t.fields.iter().find(|f| &f.name == name) else { continue };
                let v = match f.kind.as_str() {
                    "computed" => continue,
                    "money" => match crate::runtime::number(v) {
                        Some(n) => json!({"minor": (n.0 * 100 / crate::expr::SCALE) as i64, "currency": cur}),
                        None => v.clone(),
                    },
                    "relation" => match v.as_str().and_then(|r| ids.get(r)) {
                        Some(id) => json!(id),
                        None if v.as_str().is_some_and(|r| run.records.contains_key(r)) => {
                            ready = false;
                            break;
                        }
                        None => continue,
                    },
                    _ => v.clone(),
                };
                fields.insert(name.clone(), v);
            }
            if !ready {
                later.push(rec);
                continue;
            }
            let out =
                c.call("objects.create", json!({"type": rec.object_type, "fields": fields})).await.ok()?;
            let id = out.get("id")?.as_str()?.to_string();
            if let (Some(want), Some(st)) = (&rec.state, &t.states) {
                let mut at = st.states.first()?.name.clone();
                // Shortest path of events from the first stage to the fixture's.
                let mut path: BTreeMap<String, Vec<String>> = BTreeMap::from([(at.clone(), vec![])]);
                let mut queue = vec![at.clone()];
                while let Some(s) = queue.first().cloned() {
                    queue.remove(0);
                    for tr in st.transitions.iter().filter(|x| x.from == s) {
                        if !path.contains_key(&tr.to) {
                            let mut p = path[&s].clone();
                            p.push(tr.event.clone());
                            path.insert(tr.to.clone(), p);
                            queue.push(tr.to.clone());
                        }
                    }
                }
                for ev in path.get(want)?.clone() {
                    c.call("objects.move", json!({"id": id, "event": ev})).await.ok()?;
                    at = ev;
                }
                let _ = at;
            }
            ids.insert(rec.reference.clone(), id);
        }
        if later.len() == before {
            return None;
        }
        left = later;
    }
    run.real = Some(ids.clone());
    Some(ids)
}

/// `$record:<type>:<title>` in a step's input becomes the id of the record of that type with that
/// title, for records the story made along the way, such as a client an accountant introduced.
/// One that cannot be found stays as written, so the step fails and says so.
async fn with_records(k: &Kernel, pb: &Playbook, v: &Value) -> Value {
    fn find(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::String(s) if s.starts_with("$record:") || s.starts_with("$site:") => out.push(s.clone()),
            Value::Array(a) => a.iter().for_each(|x| find(x, out)),
            Value::Object(o) => o.values().for_each(|x| find(x, out)),
            _ => {}
        }
    }
    fn put(v: &Value, ids: &BTreeMap<String, String>) -> Value {
        match v {
            Value::String(s) => ids.get(s).map(|id| json!(id)).unwrap_or_else(|| v.clone()),
            Value::Array(a) => Value::Array(a.iter().map(|x| put(x, ids)).collect()),
            Value::Object(o) => Value::Object(o.iter().map(|(k, x)| (k.clone(), put(x, ids))).collect()),
            _ => v.clone(),
        }
    }
    let mut wanted = vec![];
    find(v, &mut wanted);
    if wanted.is_empty() {
        return v.clone();
    }
    let c: Ctx = chausar_kernel::testkit::owner(k);
    let mut ids = BTreeMap::new();
    for w in wanted {
        // `$site:<title>`: the website with that title, made by an earlier step.
        if let Some(title) = w.strip_prefix("$site:") {
            let Ok(all) = c.call("sites.list", json!({})).await else { continue };
            let same: Vec<&Value> =
                all.as_array().into_iter().flatten().filter(|s| s["title"].as_str() == Some(title)).collect();
            if let [one] = same.as_slice()
                && let Some(id) = one["id"].as_str()
            {
                ids.insert(w.clone(), id.to_string());
            }
            continue;
        }
        let Some((ty, title)) = w.trim_start_matches("$record:").split_once(':') else { continue };
        let Ok(rows) = c.call("objects.query", json!({"type": ty, "limit": 1000})).await else { continue };
        let same: Vec<&Value> = rows["rows"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|r| r["title"].as_str() == Some(title))
            .collect();
        // Two with one title, such as an invoice and its duplicate: the one still in play.
        let finished = |r: &&Value| {
            let st = r["state"].as_str().unwrap_or_default();
            pb.objects
                .types
                .iter()
                .find(|t| t.name == ty)
                .and_then(|t| t.states.as_ref())
                .is_some_and(|s| s.states.iter().any(|x| x.name == st && x.terminal))
        };
        let open: Vec<&&Value> = same.iter().filter(|r| !finished(r)).collect();
        let one = match (same.len(), open.len()) {
            (1, _) => same.first().copied(),
            (_, 1) => open.first().map(|r| **r),
            _ => None,
        };
        if let Some(id) = one.and_then(|r| r["id"].as_str()) {
            ids.insert(w.clone(), id.to_string());
        }
    }
    put(v, &ids)
}

/// `$fixture:<ref>` in a workflow's input becomes the record's id.
fn with_fixtures(v: &Value, ids: &BTreeMap<String, String>) -> Value {
    match v {
        Value::String(s) => match s.strip_prefix("$fixture:").and_then(|r| ids.get(r)) {
            Some(id) => json!(id),
            None => v.clone(),
        },
        Value::Array(a) => Value::Array(a.iter().map(|x| with_fixtures(x, ids)).collect()),
        Value::Object(o) => {
            Value::Object(o.iter().map(|(k, x)| (k.clone(), with_fixtures(x, ids))).collect())
        }
        _ => v.clone(),
    }
}

/// The most one scenario step may move the clock: ten years, so a package cannot overflow dates
/// or make the engine catch up on centuries of jobs.
const MAX_DAYS: u32 = 3660;

/// An approved message set for an exact time further off than this waits for the scenario's clock,
/// rather than being hurried out.
const LATER: i64 = 30 * 60_000;

/// Approves today's waiting texts, limited to the named recipient when given, and returns their steps.
async fn approve_waiting(k: &Kernel, to: Option<&str>) -> Result<Vec<String>, String> {
    let c: Ctx = chausar_kernel::testkit::owner(k);
    let page = c.call("outreach.prepared", json!({})).await.map_err(|e| e.message)?;
    let mut approved = Vec::new();
    let mut steps = Vec::new();
    for m in page["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| to.is_none_or(|to| m["recipient"]["address"] == to))
    {
        c.call(
            "outreach.approve",
            json!({"id": m["id"], "step": m["step"], "fingerprint": m["fingerprint"]}),
        )
        .await
        .map_err(|e| e.message)?;
        approved.push(m["id"].as_str().unwrap_or_default().to_string());
        steps.push(m["step"].as_str().unwrap_or_default().to_string());
    }
    // The owner's day goes on: past the time to take an approval back, until each has left. One
    // set for a later time (two hours before an appointment) waits for the clock instead, so a
    // scenario can change things in between.
    let approved_at = k.now();
    for id in &approved {
        let mut gone = false;
        for _ in 0..2400 {
            let v = c.call("outreach.get", json!({"id": id})).await.map_err(|e| e.message)?;
            let going: Vec<&Value> = v["steps"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|st| st["state"] == "approved" || st["state"] == "sending")
                .collect();
            if going.is_empty() {
                gone = true;
                break;
            }
            if let Some(at) = v["next_at"].as_i64().filter(|at| *at > k.now()) {
                let set = going.iter().any(|st| st["at"].as_i64().is_some_and(|t| t > approved_at + LATER));
                if set {
                    gone = true;
                    break;
                }
                k.clock().advance(at - k.now() + 1);
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        if !gone {
            return Err(format!("an approved message in {id} did not leave"));
        }
    }
    Ok(steps)
}

pub fn kind_param(k: crate::format::ParamKind) -> String {
    chausar_kernel::enum_str(&k).unwrap_or_default()
}

async fn answer_step_approval(
    c: &Ctx,
    id: &Value,
    seen: &Value,
    node: &str,
    choice: &str,
) -> Result<(), String> {
    if !matches!(choice, "approve" | "refuse") {
        return Err(format!("{node} waits for the owner's yes; its choice must be approve or refuse"));
    }
    c.call(
        "approvals.answer",
        json!({"id": id, "approve": choice == "approve", "seen": seen,
        "note": "Scenario test: answered by the playbook check, not by the owner."}),
    )
    .await
    .map(|_| ())
    .map_err(|e| format!("{node}: {}", e.message))
}

/// Start a run and follow it until it finishes or waits for something, then let any jobs it set
/// off settle. Returns the run as workflows.run_get shows it.
async fn run_workflow(
    k: &Kernel,
    id: &str,
    input: Value,
    answers: &Map<String, Value>,
    choices: &Map<String, Value>,
) -> Result<Value, String> {
    let c: Ctx = chausar_kernel::testkit::owner(k);
    let input = if input.is_null() { json!({}) } else { input };
    // Scripted agent answers become the steps' results, in the shape agent steps give.
    let pins: Map<String, Value> = answers
        .iter()
        .map(|(node, data)| {
            (
                node.clone(),
                json!({"text": "Scripted answer for the playbook check; no model was asked.", "data": data}),
            )
        })
        .collect();
    let started = c
        .call("workflows.run", json!({"id": id, "input": input, "pins": pins}))
        .await
        .map_err(|e| e.message)?;
    let rid = started.get("id").and_then(Value::as_str).ok_or("the run has no id")?.to_string();
    let mut answered = std::collections::BTreeSet::new();
    for _ in 0..4800 {
        let r = c.call("workflows.run_get", json!({"id": rid})).await.map_err(|e| e.message)?;
        let state = r.get("state").and_then(Value::as_str).unwrap_or_default().to_string();
        match state.as_str() {
            "done" => return Ok(r),
            "waiting" => {
                let qs =
                    c.call("workflows.questions", json!({"run_id": rid})).await.map_err(|e| e.message)?;
                let mut moved = false;
                for q in qs.as_array().into_iter().flatten() {
                    let qid = q["id"].as_str().unwrap_or_default().to_string();
                    if !answered.insert(qid.clone()) {
                        continue;
                    }
                    let step =
                        c.call("workflows.step_get", json!({"id": qid})).await.map_err(|e| e.message)?;
                    let node = step["node_id"].as_str().unwrap_or_default().to_string();
                    let Some(choice) = choices.get(&node) else {
                        return Err(format!("the person's step {node} has no scripted choice"));
                    };
                    c.call(
                        "workflows.answer",
                        json!({"id": qid, "choice": choice,
                        "note": "Scenario test: chosen by the playbook check, not by the owner."}),
                    )
                    .await
                    .map_err(|e| format!("{node}: {}", e.message))?;
                    moved = true;
                }
                // A step held for the owner's yes (a deletion, say): the scenario answers it in
                // place of the owner when it names the step, and the run says it was a test.
                for st in r["steps"].as_array().into_iter().flatten() {
                    if st["state"] != "waiting" || st["wait"]["kind"] != "approval" {
                        continue;
                    }
                    let node = st["node_id"].as_str().unwrap_or_default();
                    let Some(aid) = st["wait"]["key"].as_str().and_then(|k| k.strip_prefix("approval:"))
                    else {
                        continue;
                    };
                    let Some(choice) = choices.get(node).and_then(Value::as_str) else { continue };
                    if !answered.insert(format!("approval:{aid}")) {
                        continue;
                    }
                    // The scenario's person reads the request as it stands and answers that.
                    let seen = c.call("approvals.get", json!({"id": aid})).await.ok();
                    let seen = seen.as_ref().map(|a| a["facts"]["bound"].clone()).unwrap_or_default();
                    answer_step_approval(&c, &json!(aid), &seen, node, choice).await?;
                    moved = true;
                }
                if !moved && answered.len() == qs.as_array().map_or(0, Vec::len) {
                    // Waiting on something no scenario can give.
                    let waits: Vec<String> = r["steps"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|s| s["state"] == "waiting")
                        .map(|s| {
                            format!(
                                "{} ({})",
                                s["node_id"].as_str().unwrap_or("?"),
                                s["wait"]["kind"].as_str().unwrap_or("?")
                            )
                        })
                        .collect();
                    if waits.iter().any(|w| !w.contains("(person)") && !w.contains("(check)")) {
                        return Err(format!(
                            "it waits on {}; give scripted answers for agent steps",
                            waits.join(", ")
                        ));
                    }
                    if qs.as_array().is_none_or(Vec::is_empty) {
                        return Ok(r);
                    }
                }
                tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            }
            "failed" | "cancelled" => {
                let why = r
                    .get("error")
                    .or(r.get("problem"))
                    .map(Value::to_string)
                    .unwrap_or_else(|| r.to_string());
                return Err(format!("it {state}: {why}"));
            }
            _ => tokio::time::sleep(std::time::Duration::from_millis(25)).await,
        }
    }
    Err("it was still running after two minutes".into())
}

#[cfg(test)]
mod t {
    use super::*;
    use chausar_kernel::{Error, Module, Op, Setup, testkit};

    struct Desk;

    impl Module for Desk {
        fn name(&self) -> &'static str {
            "test_approval_desk"
        }

        fn register(&self, s: &mut Setup) {
            s.ops.add(Op::read("outreach.prepared", "Read the approval desk"), |_: Ctx, _: Value| async {
                Ok(json!({"messages": [
                    {"id": "held", "step": "employer", "recipient": {"address": "jobs@example.test"}, "fingerprint": "held-v1"},
                    {"id": "ready", "step": "candidate", "recipient": {"address": "candidate@example.test"}, "fingerprint": "ready-v1"}
                ]}))
            });
            s.ops.add(Op::write("outreach.approve", "Approve a message"), |_: Ctx, i: Value| async move {
                if i["id"] == "held" {
                    return Err(Error::new(Code::NotAllowedNow, "Waiting for the candidate."));
                }
                assert_eq!(i, json!({"id": "ready", "step": "candidate", "fingerprint": "ready-v1"}));
                Ok(chausar_kernel::DONE)
            });
            s.ops.add(Op::read("outreach.get", "Read the approved message"), |_: Ctx, i: Value| async move {
                assert_eq!(i["id"], "ready");
                Ok(json!({"steps": [{"state": "sent"}]}))
            });
        }
    }

    #[tokio::test]
    async fn sandbox_approval_selects_the_named_recipient_and_reports_refusals() {
        let k = testkit::kernel(vec![Box::new(Desk)]).await;
        let selected = approve_waiting(&k, Some("candidate@example.test")).await.unwrap();
        assert_eq!(selected, ["candidate"]);
        assert!(approve_waiting(&k, Some("example.test")).await.unwrap().is_empty());
        assert_eq!(
            approve_waiting(&k, Some("jobs@example.test")).await.unwrap_err(),
            "Waiting for the candidate."
        );
        assert_eq!(approve_waiting(&k, None).await.unwrap_err(), "Waiting for the candidate.");
        k.shutdown().await;
    }
}
