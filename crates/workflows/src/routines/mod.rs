//! Things Chausar does for the owner again and again.
//!
//! A routine is a schedule, an optional check in plain code, and one thing to do. The doing is an
//! ordinary workflow run of a three step definition, so it resumes, waits for approvals and keeps
//! receipts like any other.

pub(crate) mod ai;
mod copy;
pub(crate) mod dates;
pub(crate) mod deadline;
mod file_watch;
mod handoffs;
mod history;
mod instance;
pub(crate) mod limits;
pub(crate) mod mcp_events;
pub(crate) mod page;
mod reply;
pub(crate) mod script;
mod script_access;
pub(crate) mod task_review;
mod tick;
pub(crate) mod timezone;
mod tracked;
mod watch;
pub mod week;

pub use history::{Log, LogOutcome, RoutineScriptStart, history};
pub(crate) use history::{Provenance, active, continuing, for_run};
pub use limits::RoutineLimitPolicy;
pub use tick::{definition, ended, run_now};
pub(crate) use tick::{for_source, request_run};

pub fn register(s: &mut chausar_kernel::Setup) {
    tick::register(s);
    s.provide(std::sync::Arc::new(instance::TRANSFER));
    s.provide(std::sync::Arc::new(chausar_server::script_access::RoutineBinding(script_access::queued)));
    reply::register(s);
    s.provide(std::sync::Arc::new(chausar_kernel::mcp_events::ResolveWatch(mcp_events::resolve)));
    s.job("routines.cutoff", deadline::CutoffJob);
    s.provide(std::sync::Arc::new(chausar_kernel::check_in::ResolveCheckIn(ai::resolve)));
    s.provide(std::sync::Arc::new(chausar_kernel::check_in::ResolveTaskReview(task_review::resolve)));
    s.provide(std::sync::Arc::new(chausar_kernel::check_in::SkipRoutineLimit(limits::skip_agent_wait)));
    s.provide(std::sync::Arc::new(ai::SCHEDULED));
    s.provide(std::sync::Arc::new(chausar_kernel::kernel::CopyCheckIns(copy::paused)));
    s.provide(std::sync::Arc::new(watch::WATCH));
}

use crate::def::{CatchUp, Match};
use crate::engine::data::iso;
use crate::hands::{self, Hand, Hands, Part};
use crate::machines::{RoutineEvent, RoutineMachine, RoutineState};
use crate::schedule::Schedule;
use chausar_kernel::check_in::CheckInChoice;
use chausar_kernel::event::NewEvent;
use chausar_kernel::rusqlite::{self, Connection, OptionalExtension, Row, params};
use chausar_kernel::{Ctx, Effect, Error, HOUR, Kernel, MINUTE, Ms, NewJob, Result, Tx, base, db, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RoutineBody {
    pub schedule: Schedule,
    /// Exclusive deadline in Unix milliseconds. Only for repeating schedules.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ends_at: Option<Ms>,
    /// Tell the owner only when there is something to say.
    #[serde(default)]
    pub quiet: bool,
    /// Offer the local owner a separate review for each final reply. Never sends on its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub telegram_reply: Option<reply::RoutineTelegram>,
    /// Look first, in code. Nothing else runs, and no model is used, unless this finds something.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<RoutineCheck>,
    #[serde(rename = "do")]
    pub action: RoutineAction,
    /// What to do about times that passed while Chausar was not running.
    #[serde(default)]
    pub catch_up: CatchUp,
    /// On a repeating schedule, wait for an account limit to reset (default) or skip this occurrence.
    #[serde(default, skip_serializing_if = "RoutineLimitPolicy::is_wait")]
    pub limit_policy: RoutineLimitPolicy,
}
/// Exactly one of these three.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged, deny_unknown_fields)]
pub enum RoutineAction {
    Agent {
        prompt: String,
        /// The workspace's lead agent unless set.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent_id: Option<String>,
        /// Report in this conversation.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        conversation_id: Option<String>,
        /// Only for a recurring check-in in its own work conversation. Otherwise follow the agent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        choice: Option<CheckInChoice>,
    },
    Workflow {
        workflow_id: String,
        #[serde(default)]
        input: Map<String, Value>,
    },
    Operation {
        op: String,
        #[serde(default)]
        input: Map<String, Value>,
    },
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct RoutineCheck {
    /// Poll the chosen event on a configured MCP connection.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mcp_event: Option<chausar_kernel::mcp_events::McpEventWatch>,
    /// Let a reviewed script from the workspace decide. `query` or `op` then say what it is given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub script: Option<script::Script>,
    /// What to ask `objects.query`. Or use `op`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub query: Option<Value>,
    /// Any operation that only reads.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub op: Option<String>,
    #[serde(skip_serializing_if = "Map::is_empty")]
    pub input: Map<String, Value>,
    /// JSON pointers into input or query, up to eight levels deep. Only these whole values
    /// resolve {{today}}, {{today+2d}} or {{today-7d}} in the schedule's time zone.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub relative_dates: Vec<String>,
    /// The part of the result to look at, such as `rows`. All of it unless set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub look_at: Option<String>,
    pub only_if: OnlyIf,
    /// For recurring reads, the item ID path followed by up to four fields to compare.
    /// Dotted paths are relative to each object. The first check and removals stay quiet.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub track: Vec<String>,
    /// All must hold on a new or updated tracked item, or on the whole result for untracked `matches`.
    #[serde(rename = "where", skip_serializing_if = "Vec::is_empty")]
    pub filter: Vec<Match>,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OnlyIf {
    /// The result is not the same as the last time something was done about it.
    #[default]
    Changed,
    /// There is at least one thing in it.
    NotEmpty,
    Matches,
}
impl RoutineBody {
    /// A fingerprint of everything the routine does and when, so that a yes is for exactly this.
    pub fn hash(&self) -> Result<String> {
        Ok(hex::encode(Sha256::digest(serde_json::to_string(self)?.as_bytes())))
    }
}
impl RoutineBody {
    /// Everything it does, for someone who is asked to agree to it.
    pub fn words(&self) -> String {
        self.lines().join(" ")
    }
    /// The same, a line each: when, what it looks at first, what it does.
    pub fn lines(&self) -> Vec<String> {
        self.lines_for(None)
    }
    pub(super) fn lines_for(&self, destination: Option<&str>) -> Vec<String> {
        let with = |input: &Map<String, Value>| {
            if input.is_empty() { String::new() } else { format!(" with {}", crate::expr::listed(input)) }
        };
        let look = match &self.check {
            None => None,
            Some(RoutineCheck { mcp_event: Some(watch), .. }) => {
                let connection = destination.unwrap_or(&watch.server_id);
                let event = &watch.name;
                let text = if watch.arguments.is_empty() {
                    chausar_kernel::shown::Shown::new(
                        "It first looks",
                        format!("It checks MCP connection {connection} for the event {event}."),
                    )
                } else {
                    let arguments = Value::Object(watch.arguments.clone()).to_string();
                    chausar_kernel::shown::Shown::new(
                        "It first looks",
                        format!(
                            "It checks MCP connection {connection} for the event {event} with {arguments}."
                        ),
                    )
                };
                Some(text.text)
            }
            Some(c) => c.read_line(),
        };
        let does = match &self.action {
            RoutineAction::Agent { prompt, agent_id, .. } => {
                let who = agent_id.as_ref().map_or("Chausar".into(), |a| format!("the agent {a}"));
                format!("It asks {who}: \"{}\"", prompt.trim())
            }
            RoutineAction::Workflow { workflow_id, input } => {
                format!("It runs the workflow {workflow_id}{}.", with(input))
            }
            RoutineAction::Operation { op, input } => format!("It runs {op}{}.", with(input)),
        };
        [
            Some(format!("{}.", self.schedule.review())),
            self.deadline_line().map(|line| line.text),
            self.limit_line().map(|line| line.text),
            look,
            self.check.as_ref().and_then(RoutineCheck::script_line).map(|line| line.text),
            self.date_review().map(|line| line.text),
            Some(does),
            self.choice().map(|p| ai::shown(p).text),
        ]
        .into_iter()
        .flatten()
        .collect()
    }
}
/// Operations that run another one, named in their input. A check could reach anything through them.
const DOORS: [&str; 3] = ["tools.", "objects.act", "insights.act"];

impl RoutineCheck {
    /// What is read first, in words. Nothing when a script is given only the time.
    fn read_line(&self) -> Option<String> {
        if task_review::is_check(Some(self)) {
            return Some(chausar_kernel::shown::Shown::new(
                "It first looks",
                "It looks for stale open tasks only when the agent is free to give a reply without tools.",
            ).text);
        }
        if self.script.is_some() && !self.reads() {
            return None;
        }
        Some(match &self.query {
            Some(q) => format!("It first looks at your records: {q}."),
            None => {
                let op = self.op.as_deref().unwrap_or_default();
                let with = match self.input.is_empty() {
                    true => String::new(),
                    false => format!(" with {}", crate::expr::listed(&self.input)),
                };
                format!("It first looks: {op}{with}.")
            }
        })
    }
    /// Look, as the routine and never as Chausar, and only when this very call does nothing but
    /// read. Worked out every time, because what an operation does can depend on its input and on
    /// things that changed since the routine was saved.
    async fn look(&self, k: &Kernel, r: &Routine, at: Ms, zone: chrono_tz::Tz) -> Result<Value> {
        let (op, input) = self.resolved(at, zone)?;
        let ctx = checker(k, &r.workspace_id, &r.id, &r.hands);
        self.only_reads(&ctx, &op, &input).await?;
        ctx.call(&op, input).await
    }
    /// What the call does, refused when that is more than reading.
    async fn only_reads(&self, ctx: &Ctx, op: &str, input: &Value) -> Result<Effect> {
        let refuse = |title: &str, why: &str| {
            Error::invalid(format!("\"{title}\" {why}, so it cannot be used as a check."))
                .recovery("Choose an operation that only reads.")
        };
        if DOORS.iter().any(|d| op.starts_with(d)) {
            return Err(refuse(op, "runs other operations"));
        }
        let (spec, facts) = ctx.facts(op, input).await?;
        if !spec.agent {
            return Err(refuse(&spec.title, "is only for the owner's own screens"));
        }
        let effect = facts.effect.unwrap_or(spec.effect).max(spec.effect);
        if effect > Effect::Fetch {
            return Err(refuse(&spec.title, "changes or sends something"));
        }
        if !self.relative_dates.is_empty() {
            self.date_fields(&spec.input_schema)?;
            // A date can narrow the read, never redirect it to another account or person.
            let (_, saved) = self.call()?;
            let (_, scope) = ctx.facts(op, &saved).await?;
            if !dates::same_scope(&scope, &facts) {
                return Err(Error::invalid("A date cannot change who or what the check can access."));
            }
        }
        Ok(effect)
    }
    pub fn call(&self) -> Result<(String, Value)> {
        match (&self.query, &self.op) {
            (Some(q), None) if q.is_object() && self.input.is_empty() => {
                Ok(("objects.query".into(), q.clone()))
            }
            (None, Some(op)) => Ok((op.trim().into(), Value::Object(self.input.clone()))),
            _ => Err(Error::invalid(
                "Say what to look at first: either a question about your records, or an operation.",
            )),
        }
    }
}

/// Who a check is made as: the routine itself, so that every rule about workflows holds.
fn checker(k: &Kernel, ws: &str, routine: &str, hands: &[Hand]) -> Ctx {
    let reach = hands::reach(k, ws, hands);
    let actor = crate::engine::store::actor(routine, &format!("check:{routine}"), "check", reach);
    k.ctx(actor, Some(ws))
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Routine {
    pub id: String,
    pub workspace_id: String,
    pub title: String,
    pub state: RoutineState,
    #[serde(flatten)]
    pub body: RoutineBody,
    /// When it runs, in words.
    pub when: String,
    /// What it does and when, as a fingerprint. Send it back when switching it on.
    pub hash: String,
    /// When `every` started counting.
    #[serde(skip)]
    pub anchor: Ms,
    pub next_at: Option<Ms>,
    /// Failures in a row.
    pub failures: u32,
    #[serde(skip)]
    pub seen: Option<String>,
    pub origin: Option<String>,
    /// Who else had a hand in it. Empty when all of it is the owner's.
    #[serde(default = "crate::hands::unknown")]
    pub hands: Hands,
    pub created_at: Ms,
    pub updated_at: Ms,
}

pub(crate) fn changed() -> Error {
    Error::conflict("It was changed since you looked at it.").recovery("Open it again and check the changes.")
}

impl Routine {
    // Separate from the approval hash. A second editor can rename or pause it even in
    // the same millisecond. Advancing the schedule alone need not spoil an edit.
    pub fn revision(&self) -> Result<String> {
        let fields =
            (&self.workspace_id, &self.id, &self.title, &self.hash, &self.hands, self.state, self.updated_at);
        Ok(hex::encode(Sha256::digest(serde_json::to_vec(&fields)?)))
    }

    pub fn check_revision(&self, seen: Option<&str>) -> Result<()> {
        if let Some(seen) = seen
            && seen != self.revision()?
        {
            return Err(changed());
        }
        Ok(())
    }
}

fn load(r: &Row) -> rusqlite::Result<Routine> {
    let body: RoutineBody = db::json_col(r, "body")?;
    Ok(Routine {
        id: r.get("id")?,
        workspace_id: r.get("workspace_id")?,
        title: r.get("title")?,
        state: db::enum_col(r, "state")?,
        when: body.schedule.words(),
        hash: body.hash().unwrap_or_default(),
        body,
        anchor: r.get("anchor")?,
        next_at: r.get("next_at")?,
        failures: r.get("failures")?,
        seen: r.get("seen")?,
        origin: r.get("origin")?,
        hands: hands::read(r.get("hands")?),
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
    })
}
pub fn get_row(c: &Connection, id: &str) -> Result<Routine> {
    c.query_row("SELECT * FROM routines WHERE id=?", [id], load)
        .optional()?
        .ok_or_else(|| Error::not_found("routine", id))
}
pub fn get(c: &Connection, ws: &str, id: &str) -> Result<Routine> {
    let r = get_row(c, id)?;
    if r.workspace_id == ws { Ok(r) } else { Err(Error::not_found("routine", id)) }
}
pub fn list(c: &Connection, ws: &str, removed: bool) -> Result<Vec<Routine>> {
    let mut q = c.prepare_cached("SELECT * FROM routines WHERE workspace_id=? AND (?2 OR state<>'removed') ORDER BY title COLLATE NOCASE")?;
    Ok(q.query_map(params![ws, removed], load)?.collect::<rusqlite::Result<_>>()?)
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RoutineSave {
    /// For an edit, the revision seen when opening it. Omit when creating.
    #[serde(default)]
    pub expected: Option<String>,
    /// Leave out to create one.
    #[serde(default)]
    pub id: Option<String>,
    /// When creating, reject an identical schedule and action already present here, even if paused.
    #[serde(default)]
    pub only_if_new: bool,
    pub title: String,
    #[serde(flatten)]
    pub body: RoutineBody,
    /// Save it switched off. One that is on is switched off with the change.
    #[serde(default)]
    pub paused: bool,
    /// Where it came from, such as `playbook:...`. Only the owner and Chausar itself can say so.
    #[serde(default)]
    pub origin: Option<String>,
}

/// Who has a hand in it once this is saved. The owner's own save makes all of it theirs, and so does
/// their yes to switching it on; a yes to keeping a draft does not.
pub async fn hands_after(ctx: &Ctx, i: &RoutineSave) -> Result<Hands> {
    let ws = ctx.workspace()?.to_string();
    let mut all = match &i.id {
        Some(id) => ctx.read(|c| get(c, &ws, id))?.hands,
        None => vec![],
    };
    // What a package wrote stays its words through any save (safety finding 69).
    hands::join(&mut all, hands::package(i.origin.as_deref()));
    if hands::is_owner(&ctx.actor) || hands::agreed(ctx) && !i.paused {
        return Ok(hands::packages(&all));
    }
    hands::join(&mut all, hands::caller(ctx, Part::Wrote).await);
    Ok(all)
}
/// Everything that can be wrong with a routine, found before it is saved.
pub async fn check(ctx: &Ctx, i: &RoutineSave, hands: &[Hand]) -> Result<()> {
    i.body.validate_tracking()?;
    i.body.validate_file_watch()?;
    task_review::validate(&i.body)?;
    reply::validate(ctx, i, hands).await?;
    if i.title.trim().is_empty() {
        return Err(Error::invalid("Give the routine a name."));
    }
    let ws = ctx.workspace()?.to_string();
    let now = ctx.k.now();
    let tz = ctx.read(|c| Ok(base::workspace(c, &ws)?.timezone))?;
    i.body.schedule.check(&tz, now)?;
    let (_, Some(next)) = dates::upcoming(ctx, i.id.as_deref(), &i.body.schedule, &tz, now)? else {
        return Err(Error::invalid("That moment has already passed.").recovery("Choose a later one."));
    };
    if let Some(c) = &i.body.check
        && let Some(watch) = &c.mcp_event
    {
        if c.script.is_some() {
            return Err(Error::invalid("Choose an MCP event or a check script, not both."));
        }
        mcp_events::validate(&i.body, c, watch)?;
    } else if let Some(c) = &i.body.check {
        if c.only_if == OnlyIf::Matches && c.filter.is_empty() {
            return Err(Error::invalid("The check has nothing to compare.")
                .recovery("Add a comparison, or use \"changed\" or \"not empty\"."));
        }
        let house = checker(&ctx.k, &ws, i.id.as_deref().unwrap_or("new"), hands);
        if let Some(script) = &c.script {
            script::validate(c, script)?;
            // The file has to be there and be text. It is not run before the owner approved it.
            script::load(&house, script).await?;
            if c.reads() {
                let (op, input) = c.resolved(next, i.body.schedule.zone(&tz)?)?;
                script::read(&house, c, &op, input).await?;
            }
        } else {
            let (op, input) = c.resolved(next, i.body.schedule.zone(&tz)?)?;
            if op == "workflows.http" && c.relative_dates.is_empty() && hands::owners(hands) {
                crate::address::agreed(ctx, &input);
            }
            // Reading here costs nothing, and a look that cannot work is better found now than at 3 at night.
            if c.only_reads(&house, &op, &input).await? == Effect::Read {
                house.call(&op, input).await?;
            }
        }
    }
    match &i.body.action {
        RoutineAction::Agent { prompt, .. } if prompt.trim().is_empty() => {
            return Err(Error::invalid("Say what the agent should do."));
        }
        RoutineAction::Workflow { workflow_id, .. } => {
            let w = ctx.read(|c| crate::library::get(c, &ws, workflow_id))?;
            // Switched off it may wait for its workflow; switching it on asks again.
            if w.live_version.is_none() && !i.paused {
                return Err(not_live(&w.title));
            }
        }
        _ => {}
    }
    let cat = crate::validate::Catalog::load(ctx).await?;
    let wrong = crate::validate::validate(&tick::definition(&i.body), &cat)
        .into_iter()
        .find(|p| p.severity == crate::validate::Severity::Error);
    if let Some(p) = wrong {
        return Err(Error::invalid(p.message).recovery(p.fix));
    }
    Ok(())
}
fn not_live(title: &str) -> Error {
    Error::conflict(format!("\"{title}\" is not live yet.")).recovery("Publish the workflow first.")
}
pub fn save(tx: &Tx, ws: &str, i: RoutineSave, hands: &Hands) -> Result<Routine> {
    i.body.validate_end(tx.now)?;
    i.body.validate_tracking()?;
    i.body.validate_file_watch()?;
    let hands = serde_json::to_string(hands)?;
    let tz = base::workspace(tx, ws)?.timezone;
    let body = serde_json::to_string(&i.body)?;
    let review = || Error::invalid("Save this MCP event routine paused, then review and switch it on.");
    let unread =
        || Error::invalid("Save this routine paused, then approve its check script and switch it on.");
    let Some(id) = i.id else {
        if i.body.event_watch().is_some() && !i.paused {
            return Err(review());
        }
        if i.body.script().is_some() && !i.paused {
            return Err(unread());
        }
        if i.expected.is_some() {
            return Err(changed());
        }
        // Under the writer lock, so two windows that saw the same empty list cannot both schedule work.
        // Compare the parsed body, not the localized title or the JSON shape from an older version.
        if i.only_if_new
            && list(tx, ws, false)?.iter().any(|r| r.state != RoutineState::Finished && r.body == i.body)
        {
            return Err(Error::conflict("This routine is already on the list.")
                .recovery("Open the existing routine to check its schedule or resume it."));
        }
        let id = new_id("rtn");
        tx.execute(
            "INSERT INTO routines(id,workspace_id,title,state,body,anchor,failures,origin,created_at,updated_at,hands) VALUES(?1,?2,?3,'active',?4,?5,0,?6,?5,?5,?7)",
            params![id, ws, i.title.trim(), body, tx.now, crate::hands::origin(tx, i.origin), hands],
        )?;
        deadline::arm(tx, ws, &id, i.body.ends_at)?;
        if i.paused {
            tx.advance::<RoutineMachine>(&id, RoutineEvent::Pause, Some("saved switched off"))?;
        } else {
            line_up(tx, &id, i.body.schedule.next(&tz, tx.now, tx.now)?)?;
        }
        tx.emit(NewEvent::new(ws, "routines", "created", &id, json!({"title": i.title.trim()})))?;
        return get_row(tx, &id);
    };
    let old = get(tx, ws, &id)?;
    old.check_revision(i.expected.as_deref())?;
    if old.state == RoutineState::Removed {
        return Err(Error::not_found("routine", &id));
    }
    let old = if deadline::expire(tx, &old)? { get_row(tx, &id)? } else { old };
    if i.body.event_watch().is_some()
        && !i.paused
        && old.state != RoutineState::Paused
        && (old.body != i.body || old.state == RoutineState::Finished)
    {
        return Err(review());
    }
    let other_check = old.body.check != i.body.check;
    if i.body.script().is_some()
        && !i.paused
        && old.state != RoutineState::Paused
        && (other_check || old.state == RoutineState::Finished)
    {
        return Err(unread());
    }
    if other_check && old.body.script().is_some() {
        script::forget(tx, &id)?;
    }
    // A new review of the same selector may keep handled IDs. Activation
    // verifies the underlying account before carrying anything forward.
    if let Some(old_watch) = old.body.event_watch()
        && i.body.event_watch().is_none_or(|new| {
            old_watch.server_id != new.server_id
                || old_watch.name != new.name
                || old_watch.arguments != new.arguments
        })
    {
        chausar_kernel::vault::Vault::remove_named(tx, &chausar_kernel::mcp_events::progress_key(&id))?;
    }
    let changed_end = old.body.ends_at != i.body.ends_at;
    let moved = old.body.schedule != i.body.schedule || old.state == RoutineState::Finished;
    if changed_end {
        deadline::disarm(tx, &old)?;
        deadline::arm(tx, ws, &id, i.body.ends_at)?;
        tx.emit(NewEvent::new(
            ws,
            "routines",
            "deadline_changed",
            &id,
            json!({"previous":old.body.ends_at,"ends_at":i.body.ends_at}),
        ))?;
    }
    if moved || i.paused || changed_end {
        deadline::cancel_tick(tx, &old)?;
    }
    let anchor = if moved { tx.now } else { old.anchor };
    // A different question starts with a clean memory.
    let seen = old.seen.filter(|_| !other_check);
    tx.execute(
        "UPDATE routines SET title=?, body=?, anchor=?, seen=?, hands=?, updated_at=? WHERE id=?",
        params![i.title.trim(), body, anchor, seen, hands, tx.now, id],
    )?;
    if old.state == RoutineState::Finished {
        tx.advance::<RoutineMachine>(&id, RoutineEvent::Resume, Some("new time"))?;
    }
    if old.state == RoutineState::Paused {
        // It stays off until someone switches it on.
    } else if i.paused {
        tx.advance::<RoutineMachine>(&id, RoutineEvent::Pause, Some("saved switched off"))?;
        line_up(tx, &id, None)?;
    } else if moved || changed_end {
        let next = if !moved && old.next_at.is_some() {
            old.next_at
        } else {
            i.body.schedule.next(&tz, anchor, tx.now)?
        };
        line_up(tx, &id, next)?;
    }
    tx.emit(NewEvent::new(ws, "routines", "updated", &id, json!({})))?;
    get_row(tx, &id)
}
pub fn switch(tx: &Tx, r: &Routine, e: RoutineEvent) -> Result<Routine> {
    let to = tx.advance::<RoutineMachine>(&r.id, e, None)?;
    if to == RoutineState::Active {
        if let RoutineAction::Workflow { workflow_id, .. } = &r.body.action {
            let w = crate::library::get(tx, &r.workspace_id, workflow_id)?;
            if w.live_version.is_none() {
                return Err(not_live(&w.title));
            }
        }
        let tz = base::workspace(tx, &r.workspace_id)?.timezone;
        let next = r.body.schedule.next(&tz, tx.now, tx.now)?;
        if next.is_none() {
            return Err(Error::conflict("Its time has passed.").recovery("Give it a new time first."));
        }
        tx.execute("UPDATE routines SET anchor=?, failures=0 WHERE id=?", params![tx.now, r.id])?;
        line_up(tx, &r.id, next)?;
    } else {
        deadline::cancel_tick(tx, r)?;
        if e == RoutineEvent::Remove {
            deadline::disarm(tx, r)?;
            chausar_kernel::vault::Vault::remove_named(tx, &chausar_kernel::mcp_events::progress_key(&r.id))?;
            script::forget(tx, &r.id)?;
        }
        tx.execute("UPDATE routines SET next_at=NULL WHERE id=?", [&r.id])?;
    }
    get_row(tx, &r.id)
}
fn line_up(tx: &Tx, id: &str, mut next: Option<Ms>) -> Result<()> {
    // Re-enabling, retiming or recovering after a clock correction must
    // never reopen a slot we already handled. Manual requests do not count.
    if let Some(at) = next
        && let Some(last) = last_scheduled(tx, id)?
        && at <= last
    {
        let r = get_row(tx, id)?;
        let tz = base::workspace(tx, &r.workspace_id)?.timezone;
        next = r.body.schedule.next(&tz, r.anchor, last)?;
        if next.is_none() {
            return Err(Error::conflict("Its time has passed.").recovery("Give it a new time first."));
        }
    }
    let r = get_row(tx, id)?;
    next = next.filter(|t| r.body.ends_at.is_none_or(|end| *t < end));
    if r.next_at != next {
        deadline::cancel_tick(tx, &r)?;
    }
    tx.execute("UPDATE routines SET next_at=? WHERE id=?", params![next, id])?;
    if let Some(t) = next {
        let ws = r.workspace_id;
        tx.enqueue(
            NewJob::new(&ws, "routines.tick", json!({"id": id, "at": t}))
                .at(t)
                .dedupe(format!("routine:{id}:{t}"))
                .attempts(10),
        )?;
    }
    Ok(())
}
fn last_scheduled(c: &Connection, id: &str) -> Result<Option<Ms>> {
    Ok(c.query_row(
        "SELECT max(due_at) FROM routine_log WHERE routine_id=? AND source='schedule' AND outcome<>'cutoff'",
        [id],
        |row| row.get(0),
    )?)
}
/// Keep the owner's cadence. A slot exactly at the reset is usable.
fn after_hold(r: &Routine, tz: &str, now: Ms, until: Ms) -> Result<Option<Ms>> {
    let until = until.min(now.saturating_add(24 * HOUR));
    r.body.schedule.next(tz, r.anchor, now.max(until.saturating_sub(1)))
}

/// The next time, further away while it keeps failing.
fn next_time(r: &Routine, tz: &str, failures: u32, now: Ms) -> Result<Option<Ms>> {
    let next = r.body.schedule.next(tz, r.anchor, now)?;
    if failures < 2 {
        return Ok(next);
    }
    let rest = (15 * MINUTE * (1 << (failures - 2).min(10))).min(24 * HOUR);
    match next {
        Some(n) if n < now + rest => r.body.schedule.next(tz, r.anchor, now + rest),
        other => Ok(other),
    }
}
/// The owner's pause overrides catch-up even for a single overdue occurrence.
pub(crate) fn skip_missed(tx: &Tx, ws: &str) -> Result<()> {
    let tz = base::workspace(tx, ws)?.timezone;
    for r in list(tx, ws, false)? {
        let Some(at) = r.next_at.filter(|at| *at <= tx.now) else { continue };
        if !matches!(r.state, RoutineState::Active | RoutineState::Failing) || deadline::expire(tx, &r)? {
            continue;
        }
        let (times, n) = r.body.schedule.between(&tz, r.anchor, at - 1, tx.now, 1)?;
        Provenance::scheduled(&r, &tz, CatchUp::Skip, n)?.log(
            tx,
            &r,
            times.last().copied().unwrap_or(at),
            LogOutcome::Missed,
            None,
            None,
        )?;
        let next = next_time(&r, &tz, r.failures, tx.now)?;
        line_up(tx, &r.id, next)?;
        if next.is_none() {
            tx.advance::<RoutineMachine>(&r.id, RoutineEvent::Finish, None)?;
        }
    }
    Ok(())
}

/// The workspace's clock changed.
pub fn retime(tx: &Tx, ws: &str) -> Result<()> {
    let tz = base::workspace(tx, ws)?.timezone;
    for r in list(tx, ws, false)? {
        if !matches!(r.state, RoutineState::Active | RoutineState::Failing)
            || r.next_at.is_some_and(|t| t <= tx.now)
        {
            continue;
        }
        // A workspace edit must not shorten a provider hold or start its clock over.
        let next = if r.state == RoutineState::Failing {
            let Some(at) = r.next_at else { continue };
            r.body.schedule.next(&tz, r.anchor, at - 1)?
        } else {
            next_time(&r, &tz, r.failures, tx.now)?
        };
        if next != r.next_at {
            line_up(tx, &r.id, next)?;
        }
    }
    Ok(())
}
fn local(tx: &Connection, r: &Routine, t: Ms) -> Result<String> {
    Ok(iso(t, r.body.schedule.zone(&base::workspace(tx, &r.workspace_id)?.timezone)?))
}
