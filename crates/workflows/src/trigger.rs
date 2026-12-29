//! What sets live workflows off. Every occurrence has a key, and a key starts at most one run.

use crate::compare;
use crate::def::{CatchUp, Definition, TriggerConfig, WhenBusy};
use crate::engine::jobs::{event_fields, event_value, private_event};
use crate::engine::store::{self, Cause, Mode, Options, Source};
use crate::engine::{data::iso, start};
use crate::graph::Plan;
use crate::hands::{self, Hands};
use crate::library::{self, Workflow};
use crate::machines::WorkflowState;
use chausar_kernel::event::{Event, NewEvent};
use chausar_kernel::job::{JobCtx, JobHandler, Outcome};
use chausar_kernel::rusqlite::{self, Connection, OptionalExtension, Row, params};
use chausar_kernel::{Actor, Code, DAY, Kernel, MINUTE, Ms, NewJob, Result, Setup, Tx, base, db, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub(crate) mod bot_mail;
mod slack;

/// A time this recent still counts as on time.
pub(crate) const ON_TIME: Ms = 5 * MINUTE;
/// With `each`, at most this many missed times are made up for.
const MAKE_UP: usize = 24;
/// Starts per minute from one trigger before it is taken for a loop.
const PER_MINUTE: u32 = 120;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "WorkflowTrigger")]
pub struct Trigger {
    pub id: String,
    pub workspace_id: String,
    pub workflow_id: String,
    pub node_id: String,
    pub config: TriggerConfig,
    pub enabled: bool,
    #[serde(skip)]
    pub anchor: Ms,
    pub next_at: Option<Ms>,
    pub last_at: Option<Ms>,
}
fn load(r: &Row) -> rusqlite::Result<Trigger> {
    Ok(Trigger {
        id: r.get("id")?,
        workspace_id: r.get("workspace_id")?,
        workflow_id: r.get("workflow_id")?,
        node_id: r.get("node_id")?,
        config: db::json_col(r, "config")?,
        enabled: r.get("enabled")?,
        anchor: r.get("anchor")?,
        next_at: r.get("next_at")?,
        last_at: r.get("last_at")?,
    })
}
pub fn get(c: &Connection, id: &str) -> Result<Option<Trigger>> {
    Ok(c.query_row("SELECT * FROM workflow_triggers WHERE id=?", [id], load).optional()?)
}
pub fn of_workflow(c: &Connection, workflow_id: &str) -> Result<Vec<Trigger>> {
    let mut q =
        c.prepare_cached("SELECT * FROM workflow_triggers WHERE workflow_id=? ORDER BY created_at, rowid")?;
    Ok(q.query_map([workflow_id], load)?.collect::<rusqlite::Result<_>>()?)
}

/// Switch on the starts of a version that has just gone live. A start that did not change keeps its
/// address and its rhythm.
pub fn install(tx: &Tx, w: &Workflow, plan: &Plan) -> Result<()> {
    let tz = base::workspace(tx, &w.workspace_id)?.timezone;
    let old = of_workflow(tx, &w.id)?;
    let mut kept = vec![];
    for i in plan.triggers() {
        let node = plan.node(i);
        let Ok(mut config) = node.config::<TriggerConfig>() else { continue };
        if let TriggerConfig::Message { mailbox: Some(mailbox), .. } = &mut config {
            crate::portable::bind_mailbox(mailbox, &plan.def.settings.values)?;
        }
        if matches!(config, TriggerConfig::Manual {}) {
            continue;
        }
        let id = put(tx, w, &node.id, &config)?;
        // Changing what to do when busy or late must not restart an interval.
        let same = old.iter().find(|t| {
            t.id == id
                && t.enabled
                && match (&t.config, &config) {
                    (
                        TriggerConfig::Schedule { schedule: a, .. },
                        TriggerConfig::Schedule { schedule: b, .. },
                    ) => a == b,
                    _ => t.config == config,
                }
        });
        let anchor = same.map_or(tx.now, |t| t.anchor);
        // The pending tick owns catch-up. Publishing an unrelated edit must
        // neither discard a late slot nor reopen a past one after a rewind.
        let next = match (same, &config) {
            (Some(t), _) => t.next_at,
            (_, TriggerConfig::Schedule { schedule, .. }) => {
                // The review may have sat open past a one-off start. Check while
                // publishing, without disturbing an existing trigger's catch-up.
                let next = schedule.next(&tz, anchor, tx.now)?;
                if !node.paused && schedule.at.is_some() && next.is_none() {
                    return Err(chausar_kernel::Error::invalid("That moment has already passed.")
                        .recovery("Choose a later one."));
                }
                next
            }
            _ => None,
        };
        tx.execute("UPDATE workflow_triggers SET enabled=1, anchor=? WHERE id=?", params![anchor, id])?;
        line_up(tx, &w.workspace_id, &id, next)?;
        kept.push(id);
    }
    for t in old.into_iter().filter(|t| !kept.contains(&t.id)) {
        tx.execute("DELETE FROM workflow_triggers WHERE id=?", [&t.id])?;
    }
    Ok(())
}
/// The row of one start, made when it is first needed. New ones are off until the workflow is live.
pub fn put(tx: &Tx, w: &Workflow, node_id: &str, config: &TriggerConfig) -> Result<String> {
    let topic = match config {
        TriggerConfig::Object { .. } => Some("objects"),
        TriggerConfig::Message { .. } => Some("inbox"),
        TriggerConfig::Event { topic, .. } => Some(topic.as_str()),
        _ => None,
    };
    let body = serde_json::to_value(config)?;
    tx.execute(
        "INSERT INTO workflow_triggers(id,workspace_id,workflow_id,node_id,on_kind,topic,config,enabled,anchor,created_at,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?7,0,?8,?8,?8)
         ON CONFLICT(workflow_id,node_id) DO UPDATE SET on_kind=?5, topic=?6, config=?7, updated_at=?8,
         last_at=CASE WHEN workflow_triggers.on_kind=excluded.on_kind THEN workflow_triggers.last_at END",
        params![new_id("hook"), w.workspace_id, w.id, node_id, body["on"].as_str(), topic, body.to_string(), tx.now],
    )?;
    Ok(tx.query_row(
        "SELECT id FROM workflow_triggers WHERE workflow_id=? AND node_id=?",
        [&w.id, node_id],
        |r| r.get(0),
    )?)
}
pub fn switch_off(tx: &Tx, workflow_id: &str) -> Result<()> {
    tx.execute(
        "UPDATE workflow_triggers SET enabled=0, next_at=NULL, updated_at=? WHERE workflow_id=?",
        params![tx.now, workflow_id],
    )?;
    Ok(())
}
fn line_up(tx: &Tx, ws: &str, id: &str, next: Option<Ms>) -> Result<()> {
    tx.execute("UPDATE workflow_triggers SET next_at=?, updated_at=? WHERE id=?", params![next, tx.now, id])?;
    if let Some(t) = next {
        tx.enqueue(
            NewJob::new(ws, "workflows.tick", json!({"id": id, "at": t}))
                .at(t)
                .dedupe(format!("tick:{id}:{t}"))
                .attempts(10),
        )?;
    }
    Ok(())
}
/// Move just this live start. Old jobs check next_at before starting work.
pub(crate) fn move_clock(tx: &Tx, ws: &str, id: &str, zone: &str, next: Ms) -> Result<()> {
    tx.execute(
        "UPDATE workflow_triggers SET config=json_set(config,'$.schedule.timezone',?1)
         WHERE workspace_id=?2 AND id=?3",
        params![zone, ws, id],
    )?;
    line_up(tx, ws, id, Some(next))
}

/// Leave old tick jobs harmless. Each checks the saved next_at before firing.
pub(crate) fn skip_missed(tx: &Tx, ws: &str) -> Result<()> {
    let tz = base::workspace(tx, ws)?.timezone;
    let mut q = tx.prepare(
        "SELECT * FROM workflow_triggers WHERE workspace_id=? AND enabled=1 AND on_kind='schedule'
         AND next_at<=?",
    )?;
    let due = q.query_map(params![ws, tx.now], load)?.collect::<rusqlite::Result<Vec<_>>>()?;
    for t in due {
        if let TriggerConfig::Schedule { schedule, .. } = &t.config {
            line_up(tx, ws, &t.id, schedule.next(&tz, t.anchor, tx.now)?)?;
        }
    }
    Ok(())
}

/// The workspace moved to another time zone, so "9 in the morning" is another moment now.
pub fn retime(tx: &Tx, ws: &str) -> Result<()> {
    let tz = base::workspace(tx, ws)?.timezone;
    let all: Vec<Trigger> = {
        let mut q = tx.prepare(
            "SELECT * FROM workflow_triggers WHERE workspace_id=? AND enabled=1 AND on_kind='schedule'",
        )?;
        q.query_map([ws], load)?.collect::<rusqlite::Result<_>>()?
    };
    for t in all {
        let TriggerConfig::Schedule { schedule, .. } = &t.config else { continue };
        let next = schedule.next(&tz, t.anchor, tx.now)?;
        // A time already due is left for its tick.
        if next != t.next_at && t.next_at.is_none_or(|n| n > tx.now) {
            line_up(tx, ws, &t.id, next)?;
        }
    }
    Ok(())
}

/// Start a run for one occurrence, unless that was done before. `None` when nothing was started.
pub fn fire(
    tx: &Tx,
    t: &Trigger,
    source: Source,
    key: &str,
    input: Value,
    note: Option<String>,
    starters: Hands,
) -> Result<Option<String>> {
    fire_about(tx, t, source, key, input, note, starters, None)
}
/// `fire`, for an occurrence about one issue or pull request, which has its runs in order.
#[allow(clippy::too_many_arguments)]
pub(crate) fn fire_about(
    tx: &Tx,
    t: &Trigger,
    source: Source,
    key: &str,
    input: Value,
    note: Option<String>,
    starters: Hands,
    item: Option<String>,
) -> Result<Option<String>> {
    let w = library::get_row(tx, &t.workflow_id)?;
    let (true, WorkflowState::Live, Some(version)) = (t.enabled, w.state, w.live_version) else {
        return Ok(None);
    };
    let new = tx.execute(
        "INSERT OR IGNORE INTO workflow_fires(trigger_id,key,note,at) VALUES(?,?,?,?)",
        params![t.id, key, note, tx.now],
    )?;
    if new == 0 {
        return Ok(None);
    }
    tx.execute("UPDATE workflow_triggers SET last_at=? WHERE id=?", params![tx.now, t.id])?;
    let skip = |why: &str| -> Result<Option<String>> {
        tx.execute("UPDATE workflow_fires SET note=? WHERE trigger_id=? AND key=?", params![why, t.id, key])?;
        if source == Source::Schedule {
            skipped(tx, t)?;
        }
        Ok(None)
    };
    let lately: u32 = tx.query_row(
        "SELECT count(*) FROM workflow_fires WHERE trigger_id=? AND run_id IS NOT NULL AND at>?",
        params![t.id, tx.now - MINUTE],
        |r| r.get(0),
    )?;
    if lately >= PER_MINUTE {
        if lately == PER_MINUTE {
            tx.emit(NewEvent::new(
                &w.workspace_id,
                "workflows",
                "flooded",
                &w.id,
                json!({"title": w.title, "per_minute": PER_MINUTE}),
            ))?;
        }
        return skip("too many at once");
    }
    let hash = library::hash_of(tx, &w.id, version)?;
    let plan = store::plan(tx, &hash)?;
    let single = matches!(t.config, TriggerConfig::Schedule { skip_if_running: true, .. });
    if (single || plan.def.settings.when_busy == Some(WhenBusy::Skip))
        && start::busy(tx, &w.id, &plan, single)?
    {
        return skip("an earlier run was still going");
    }
    let mut hands = library::hands_of(tx, &w.id, version)?;
    hands::join(&mut hands, starters);
    let run = start::start(
        tx,
        start::NewRun {
            workspace_id: w.workspace_id.clone(),
            workflow_id: Some(w.id.clone()),
            routine_id: None,
            version: Some(version),
            hash,
            title: w.title,
            mode: Mode::Live,
            cause: Cause { source, by: "system:workflows".into(), key: Some(key.into()) },
            trigger_node: Some(t.node_id.clone()),
            input,
            options: Options { item, ..Options::default() },
            hands,
        },
    )?;
    tx.execute(
        "UPDATE workflow_fires SET run_id=? WHERE trigger_id=? AND key=?",
        params![run.id, t.id, key],
    )?;
    Ok(Some(run.id))
}

// ---- events -------------------------------------------------------------------------------------

/// Admit an event for trigger matching.
pub fn on_event(k: &Kernel, e: &Event) -> Result<()> {
    if private_event(k, e)? {
        return Ok(());
    }
    on_shared_event(k, k.shared_event(e)?.as_ref())
}

/// Match shareable events. Loading records and starting runs happens in a job.
pub(crate) fn on_shared_event(k: &Kernel, e: &Event) -> Result<()> {
    let Some(ws) = &e.workspace_id else { return Ok(()) };
    // Imported rows have a single batch trigger. Don't query or decode the same list of
    // triggers for each individual row of a large import.
    // Slack is queued in the filing transaction. Replaying the log cannot open a second route.
    if slack::received(e) || skip_automatic_work(e) {
        return Ok(());
    }
    if e.topic == "workspaces" && e.kind == "updated" {
        k.db().write(|tx| {
            retime(tx, &e.entity_id)?;
            crate::routines::retime(tx, &e.entity_id)
        })?;
    }
    let all: Vec<Trigger> = k.db().read(|c| {
        let mut q = c.prepare_cached(
            "SELECT * FROM workflow_triggers WHERE topic=? AND enabled=1 AND workspace_id=?",
        )?;
        Ok(q.query_map([&e.topic, ws], load)?.collect::<rusqlite::Result<_>>()?)
    })?;
    for t in all {
        // What a workflow does must not set the same workflow off again.
        if e.actor == format!("workflow:{}", t.workflow_id) || !fits(&t.config, e, k.now()) {
            continue;
        }
        k.db().write(|tx| {
            tx.enqueue(
                NewJob::new(
                    ws,
                    "workflows.fire",
                    json!({"id": t.id, "event": e, "bot_mail":bot_mail::configured(&t)}),
                )
                .dedupe(format!("fire:{}:{}", t.id, e.seq))
                .attempts(10),
            )
        })?;
    }
    Ok(())
}
// Domain checks use the whole right-hand side. “@shop.test” must never match “@shop.test.invalid”.
fn exact_sender(filter: &str, address: &str, email: bool) -> bool {
    let wanted = filter.trim();
    if wanted.is_empty() {
        return false;
    }
    if !email {
        return wanted == address;
    }
    let Some((name, domain)) = address.rsplit_once('@') else { return false };
    if domain.is_empty() || name.is_empty() || name.contains('@') {
        return false;
    }
    if let Some(host) = wanted.strip_prefix('@') {
        host.eq_ignore_ascii_case(domain)
    } else {
        wanted.eq_ignore_ascii_case(address)
    }
}

fn skip_automatic_work(e: &Event) -> bool {
    // A settled notification only refreshes history. It must not turn a
    // stopped or failed routine into another request for automatic work.
    (e.topic == "routines" && e.kind == "settled")
        || (e.topic == "inbox"
            && e.kind == "received"
            && matches!(e.data["channel"].as_str(), Some("gmail" | "mail" | "outlook"))
            && automatic_mail(&e.data))
        || imported_row(e)
}

fn automatic_mail(data: &Value) -> bool {
    let header = |k: &str| data[k].as_str().unwrap_or_default().trim().to_ascii_lowercase();
    data["automatic"] == true
        || !matches!(header("auto_submitted").as_str(), "" | "no")
        || matches!(
            header("precedence").as_str(),
            "bulk" | "junk" | "auto_reply" | "auto-reply" | "autoreply" | "list"
        )
        || !header("x_autoreply").is_empty()
        || data["delivery_failure"] == true
}

fn imported_row(e: &Event) -> bool {
    e.topic == "objects" && e.data.get("batch").is_some_and(|b| !b.is_null())
}

fn fits(t: &TriggerConfig, e: &Event, now: Ms) -> bool {
    let text = |k: &str| e.data.get(k).and_then(Value::as_str).unwrap_or_default().to_lowercase();
    let has = |k: &str, part: &Option<String>| {
        part.as_ref().is_none_or(|p| text(k).contains(p.trim().to_lowercase().as_str()))
    };
    // A record that came in with a file starts nothing by itself: the file's one `imported`
    // event does, once for all of them.
    if skip_automatic_work(e) {
        return false;
    }
    match t {
        TriggerConfig::Object { object_type, change, .. } => {
            let kinds: &[String] = if change.is_empty() { &["created".to_string()] } else { change };
            let mine = e.data.get("type").and_then(Value::as_str) == Some(object_type);
            if e.kind == "imported" {
                let some = |k: &str| e.data.get(k).and_then(Value::as_u64).unwrap_or(0) > 0;
                return mine
                    && ((kinds.iter().any(|k| k == "created") && some("created"))
                        || (kinds.iter().any(|k| k == "updated") && some("updated")));
            }
            kinds.contains(&e.kind) && mine
        }
        TriggerConfig::Message { channel, from, sender, mailbox, folder_id, subject, has_files, .. } => {
            let via = text("channel");
            let email = matches!(via.as_str(), "gmail" | "mail" | "outlook");
            e.topic == "inbox"
                && e.kind == "received"
                && !automatic_mail(&e.data)
                && e.data["opted_out"] != true
                && channel
                    .as_ref()
                    .is_none_or(|c| if c == "any_email" { email } else { via == c.to_lowercase() })
                && mailbox.as_ref().is_none_or(|a| {
                    !a.connection_id.is_empty()
                        && !a.account_id.is_empty()
                        && e.data["connection_id"] == a.connection_id
                })
                && folder_id.as_deref().is_none_or(|id| {
                    email
                        && mailbox.is_some()
                        && !id.trim().is_empty()
                        && e.data["folder_ids"].as_array().is_some_and(|ids| ids.iter().any(|v| v == id))
                })
                && has("from", from)
                && sender
                    .as_deref()
                    .is_none_or(|s| exact_sender(s, e.data["from"].as_str().unwrap_or_default(), email))
                && has("subject", subject)
                && has_files.is_none_or(|v| e.data["has_files"] == v)
        }
        TriggerConfig::Event { event_kind, filter, .. } => {
            event_kind.as_ref().is_none_or(|x| *x == e.kind)
                && compare::matches(filter, &event_fields(e), now)
        }
        _ => false,
    }
}
#[derive(Deserialize)]
struct Fire {
    #[serde(default)]
    bot_mail: bool,
    id: String,
    event: Event,
}
/// What a workflow or routine did was done for everyone who had a hand in the runs it had then.
fn runs_behind(c: &Connection, e: &Event) -> Result<Hands> {
    let Some(("workflow", id)) = e.actor.split_once(':') else { return Ok(vec![]) };
    let mut q = c.prepare_cached(
        "SELECT hands FROM workflow_runs WHERE (workflow_id=?1 OR routine_id=?1) AND created_at<=?2 AND (finished_at IS NULL OR finished_at>=?2)",
    )?;
    let mut out = vec![];
    for h in q.query_map(params![id, e.at], |r| r.get(0))? {
        hands::join(&mut out, hands::onward(&hands::read(h?)));
    }
    Ok(out)
}
struct FireJob;
#[async_trait::async_trait]
impl JobHandler for FireJob {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let f: Fire = job.payload()?;
        let e = &f.event;
        // A stored job can outlive the records or privacy checks from when it was queued.
        if slack::received(e) || private_event(&job.k, e)? || skip_automatic_work(e) {
            return Outcome::done();
        }
        let Some(t) = job.read(|c| get(c, &f.id))? else { return Outcome::done() };
        if f.bot_mail != bot_mail::configured(&t) {
            return Outcome::done();
        }
        let house = job.k.ctx(Actor::system("workflows"), Some(&t.workspace_id));
        let (source, input) = match &t.config {
            TriggerConfig::Object { filter, change, .. } if e.kind == "imported" => {
                match batch(&house, e, change, filter, job.k.now()).await? {
                    Some(b) => (
                        Source::Object,
                        json!({"event": "imported", "object": null, "changed": [], "batch": b}),
                    ),
                    None => return Outcome::done(),
                }
            }
            TriggerConfig::Object { filter, .. } => {
                let o = match house.call("objects.get", json!({"id": e.entity_id})).await {
                    Ok(o) => o,
                    Err(e) if e.code == Code::NotFound => return Outcome::done(),
                    Err(e) => return Err(e),
                };
                if !compare::matches(filter, &o, job.k.now()) {
                    return Outcome::done();
                }
                let changed =
                    e.data.get("changed").or_else(|| e.data.get("fields")).cloned().unwrap_or(json!([]));
                (Source::Object, json!({"event": e.kind, "object": o, "changed": changed}))
            }
            TriggerConfig::Message { contains, mailbox, folder_id, has_files, .. } => {
                // A queued start may outlive an edit, an erased message, or a change of account.
                if !t.enabled
                    || e.workspace_id.as_deref() != Some(&t.workspace_id)
                    || !fits(&t.config, e, job.k.now())
                {
                    return Outcome::done();
                }
                let Some(m) = message(&house, e, mailbox.as_ref(), folder_id.is_some()).await? else {
                    return Outcome::done();
                };
                if !content_matches(&m, contains, *has_files) {
                    return Outcome::done();
                }
                (Source::Message, m)
            }
            TriggerConfig::Event { .. } => (Source::Event, event_value(e)),
            _ => return Outcome::done(),
        };
        let mut starters = hands::behind(&job.k, &t.workspace_id, &e.actor);
        hands::join(&mut starters, job.read(|c| runs_behind(c, e))?);
        let run = job.k.db().write_as("system:workflows", |tx| {
            if matches!(t.config, TriggerConfig::Message { .. })
                && !get(tx, &t.id)?.is_some_and(|now| now.enabled && now.config == t.config)
            {
                return Ok(None);
            }
            let key = if f.bot_mail {
                if !bot_mail::accepts(&job.k, tx, &t, e)? {
                    return Ok(None);
                }
                format!("mail:{}", e.data["message_id"].as_str().unwrap_or_default())
            } else {
                format!("event:{}", e.seq)
            };
            fire(tx, &t, source, &key, input, None, starters)
        })?;
        Ok(Outcome::Done(json!({"run_id": run})))
    }
}
/// A live workflow that a file's records would start, once for the file.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct StartedByFile {
    pub workflow_id: String,
    pub title: String,
    /// Who made it: `owner`, `agent:...` or `playbook:...`. It runs with what it may do now,
    /// never more because a person accepted the file.
    pub origin: Option<String>,
    /// It starts only if some of the records match its conditions.
    pub conditional: bool,
}

/// The live workflows that a file bringing records of `object_type` in would start.
pub fn started_by_file(
    c: &Connection,
    ws: &str,
    object_type: &str,
    created: bool,
    updated: bool,
) -> Result<Vec<StartedByFile>> {
    let mut q = c.prepare_cached(
        "SELECT * FROM workflow_triggers WHERE topic='objects' AND enabled=1 AND workspace_id=?",
    )?;
    let all: Vec<Trigger> = q.query_map([ws], load)?.collect::<rusqlite::Result<_>>()?;
    let mut out: Vec<StartedByFile> = Vec::new();
    for t in all {
        let conditional = match &t.config {
            TriggerConfig::Object { object_type: ty, change, filter } => {
                let wants =
                    |k: &str| if change.is_empty() { k == "created" } else { change.iter().any(|c| c == k) };
                if ty != object_type || !((created && wants("created")) || (updated && wants("updated"))) {
                    continue;
                }
                !filter.is_empty()
            }
            TriggerConfig::Event { event_kind, filter, .. } => {
                if event_kind.as_deref().is_some_and(|k| k != "imported") {
                    continue;
                }
                !filter.is_empty()
            }
            _ => continue,
        };
        let w = library::get_row(c, &t.workflow_id)?;
        if w.state != WorkflowState::Live
            || w.live_version.is_none()
            || out.iter().any(|o| o.workflow_id == w.id)
        {
            continue;
        }
        out.push(StartedByFile { workflow_id: w.id, title: w.title, origin: w.origin, conditional });
    }
    Ok(out)
}

/// Ids a batch names in a run's input; `count` says how many there are in all.
const BATCH_IDS: usize = 1000;

/// The records of a file read in that this trigger is about, from every line of the file: created
/// or changed as its `change` says, and matching its `where`. `None` when none is.
async fn batch(
    house: &chausar_kernel::Ctx,
    e: &Event,
    change: &[String],
    filter: &[crate::def::Match],
    now: Ms,
) -> Result<Option<Value>> {
    let want = |k: &str| if change.is_empty() { k == "created" } else { change.iter().any(|c| c == k) };
    let import = e.data.get("import").and_then(Value::as_str).unwrap_or(&e.entity_id);
    let mut ids = Vec::new();
    let mut offset = 0u64;
    loop {
        let page =
            house.call("objects.import_lines", json!({"id": import, "offset": offset, "limit": 500})).await?;
        let lines = page.get("lines").and_then(Value::as_array).cloned().unwrap_or_default();
        for l in &lines {
            let kind = if l.get("existing").is_some_and(|x| !x.is_null()) { "updated" } else { "created" };
            let Some(id) = l.get("record_id").and_then(Value::as_str) else { continue };
            if !want(kind) {
                continue;
            }
            if !filter.is_empty() {
                let o = match house.call("objects.get", json!({"id": id})).await {
                    Ok(o) => o,
                    Err(e) if e.code == Code::NotFound => continue,
                    Err(e) => return Err(e),
                };
                if !compare::matches(filter, &o, now) {
                    continue;
                }
            }
            ids.push(id.to_string());
        }
        offset += lines.len() as u64;
        let total = page.get("total").and_then(Value::as_u64).unwrap_or(0);
        if lines.is_empty() || offset >= total {
            break;
        }
    }
    if ids.is_empty() {
        return Ok(None);
    }
    let count = ids.len();
    ids.truncate(BATCH_IDS);
    Ok(Some(json!({
        "import": import,
        "file": e.data.get("file"),
        "type": e.data.get("type"),
        "count": count,
        "ids": ids,
    })))
}

/// The event carries only the beginning of a message; fetch all of it.
async fn message(
    house: &chausar_kernel::Ctx,
    e: &Event,
    mailbox: Option<&crate::def::InboxAccountFilter>,
    check_folder: bool,
) -> Result<Option<Value>> {
    let thread = match house.call("inbox.thread", json!({"id": e.entity_id})).await {
        Ok(t) => t,
        Err(e) if e.code == Code::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    if thread["person"]["asked_forgotten"] == true || thread["person"]["opted_out_at"].is_number() {
        return Ok(None);
    }
    let id = &e.data["message_id"];
    let Some(full) = thread["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|m| &m["id"] == id && m["direction"] == "in")
    else {
        return Ok(None);
    };
    // Check the same filed message, never the latest message or a thread-wide label.
    if full["meta"]["automatic"] == true
        || (check_folder && full["meta"]["folder_ids"] != e.data["folder_ids"])
    {
        return Ok(None);
    }
    if let Some(expected) = mailbox {
        if thread["thread"]["connection_id"] != expected.connection_id
            || !thread["route"].is_string()
            || thread["route"] != e.data["reply_route"]
        {
            return Ok(None);
        }
        let c = match house.call("connections.get", json!({"id":expected.connection_id})).await {
            Ok(v) => v,
            Err(e) if e.code == Code::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        if c["state"] != "ready"
            || c["orphaned"] == true
            || c["account"]["id"] != expected.account_id
            || c["connector"] != e.data["channel"]
        {
            return Ok(None);
        }
    }
    Ok(Some(message_input(e, full)))
}

fn content_matches(m: &Value, contains: &Option<String>, has_files: Option<bool>) -> bool {
    if has_files.is_some_and(|want| m["attachments"].as_array().is_some_and(|a| !a.is_empty()) != want) {
        return false;
    }
    contains.as_ref().is_none_or(|c| {
        let text = format!(
            "{} {}",
            m["subject"].as_str().unwrap_or_default(),
            m["text"].as_str().unwrap_or_default()
        );
        text.to_lowercase().contains(c.trim().to_lowercase().as_str())
    })
}

fn message_input(e: &Event, full: &Value) -> Value {
    let id = &e.data["message_id"];
    let mut attachments = full.get("attachments").cloned().unwrap_or(json!([]));
    if matches!(e.data["channel"].as_str(), Some("telegram" | "slack" | "discord"))
        && let Some(files) = attachments.as_array_mut().filter(|a| !a.is_empty())
    {
        // A provider handle is neither a workspace file ID nor permission to fetch one.
        let revision = chausar_kernel::inbox_files::revision(e, full);
        for file in files {
            *file = json!({"name":file["name"],"mime":file["mime"],"size":file["size"],
                "inbox_revision":revision});
        }
    }
    json!({
        "thread_id": e.entity_id, "message_id": id, "channel": e.data["channel"], "from": e.data["from"],
        "connection_id":e.data["connection_id"],"subject": e.data["subject"], "text":full["text"], "person_id": e.data["person_id"],
        "folder_ids": e.data["folder_ids"].as_array().cloned().unwrap_or_default(),
        "attachments": attachments, "event": e.data,
    })
}

// ---- schedules ----------------------------------------------------------------------------------

#[derive(Deserialize)]
struct Tick {
    id: String,
    at: Ms,
}
fn skipped(tx: &Tx, t: &Trigger) -> Result<()> {
    tx.emit(NewEvent::new(
        &t.workspace_id,
        "workflows",
        "schedule_skipped",
        &t.workflow_id,
        json!({"node_id": t.node_id}),
    ))?;
    Ok(())
}

pub(crate) fn schedule_input(at: Ms, now: Ms, zone: chrono_tz::Tz, missed: usize) -> Value {
    json!({"scheduled_for": iso(at, zone), "started_at": iso(now, zone),
           "scheduled_for_utc": iso(at, chrono_tz::UTC), "started_at_utc": iso(now, chrono_tz::UTC),
           "timezone": zone.name(), "missed": missed})
}

struct TickJob;
#[async_trait::async_trait]
impl JobHandler for TickJob {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let p: Tick = job.payload()?;
        job.k.db().write_as("system:workflows", |tx| {
            let Some(t) = get(tx, &p.id)?.filter(|t| t.enabled && t.next_at == Some(p.at)) else {
                return Outcome::done();
            };
            let TriggerConfig::Schedule { schedule, catch_up, .. } = &t.config else {
                return Outcome::done();
            };
            // A correction after claim must keep this job alive. A new job
            // for the same instant would deduplicate against the running one.
            if tx.now < p.at {
                return Ok(Outcome::Again { at: p.at });
            }
            let tz = base::workspace(tx, &t.workspace_id)?.timezone;
            let (times, n) = schedule.between(&tz, t.anchor, p.at - 1, tx.now, MAKE_UP)?;
            let zone = schedule.zone(&tz)?;
            let due = due(&times, n, *catch_up, tx.now);
            if *catch_up == CatchUp::Skip {
                // Preserve the bounded set of late occurrences for Calendar and Runs.
                let mut changed = false;
                for &at in times.iter().filter(|&&at| tx.now - at > ON_TIME) {
                    changed |= tx.execute(
                        "INSERT OR IGNORE INTO workflow_fires(trigger_id,key,note,at) VALUES(?,?,'late',?)",
                        params![t.id, format!("at:{at}"), tx.now],
                    )? > 0;
                }
                if changed {
                    skipped(tx, &t)?;
                }
            }
            for d in due {
                let input = schedule_input(d.at, tx.now, zone, d.missed);
                let note = (d.missed > 0).then(|| format!("made up for {} missed", d.missed));
                fire(tx, &t, Source::Schedule, &format!("at:{}", d.at), input, note, vec![])?;
            }
            line_up(tx, &t.workspace_id, &t.id, schedule.next(&tz, t.anchor, tx.now)?)?;
            Outcome::done()
        })
    }
}
#[derive(Debug, PartialEq)]
pub struct Due {
    pub at: Ms,
    /// Earlier times this one stands for.
    pub missed: usize,
}
/// Which of the times that have come round to act on now. `times` are the latest of `n`.
pub fn due(times: &[Ms], n: usize, policy: CatchUp, now: Ms) -> Vec<Due> {
    let Some(&last) = times.last() else { return vec![] };
    let on_time = now - last <= ON_TIME;
    match policy {
        CatchUp::Once => vec![Due { at: last, missed: if on_time { n - 1 } else { n } }],
        CatchUp::Skip if on_time => vec![Due { at: last, missed: 0 }],
        CatchUp::Skip => vec![],
        CatchUp::Each => {
            times.iter().map(|t| Due { at: *t, missed: usize::from(now - t > ON_TIME) }).collect()
        }
    }
}

/// Keys older than any sender would repeat are dropped once a day.
struct TidyJob;
#[async_trait::async_trait]
impl JobHandler for TidyJob {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        job.k
            .db()
            .write(|tx| Ok(tx.execute("DELETE FROM workflow_fires WHERE at<?", [tx.now - 90 * DAY])?))?;
        Ok(Outcome::Again { at: job.k.now() + DAY })
    }
}

pub fn register(s: &mut Setup) {
    s.provide(std::sync::Arc::new(chausar_kernel::kernel::SlackWorkflow(slack::start)));
    s.job("workflows.fire", FireJob);
    s.job("workflows.tick", TickJob);
    s.job("workflows.tidy", TidyJob);
}
pub fn start_tidying(k: &Kernel) -> Result<()> {
    k.db().write(|tx| {
        let j = NewJob { workspace_id: None, ..NewJob::new("", "workflows.tidy", json!({})) };
        tx.enqueue(j.dedupe("workflows.tidy").at(tx.now + DAY)).map(|_| ())
    })
}
/// Names of the kinds of start a definition has, for lists: `schedule`, `webhook`.
pub fn kinds(def: &Definition) -> Vec<String> {
    def.nodes
        .iter()
        .filter(|n| n.kind == crate::def::Kind::Trigger)
        .filter_map(|n| n.config.get("on").and_then(Value::as_str).map(String::from))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chausar_kernel::HOUR;
    #[test]
    fn missed_times_follow_the_policy() {
        let t = [HOUR, 2 * HOUR, 3 * HOUR];
        let now = 3 * HOUR + 1000;
        assert_eq!(due(&t, 3, CatchUp::Once, now), [Due { at: 3 * HOUR, missed: 2 }]);
        assert_eq!(due(&t, 3, CatchUp::Once, now + HOUR / 2), [Due { at: 3 * HOUR, missed: 3 }]);
        assert_eq!(due(&t, 3, CatchUp::Skip, now), [Due { at: 3 * HOUR, missed: 0 }]);
        assert_eq!(due(&t, 3, CatchUp::Skip, now + HOUR / 2), []);
        assert_eq!(due(&t, 3, CatchUp::Each, now).iter().map(|d| d.missed).collect::<Vec<_>>(), [1, 1, 0]);
        assert_eq!(due(&[], 0, CatchUp::Once, now), []);
    }
}
