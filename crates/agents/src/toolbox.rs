//! The tools one turn can use. Every call is written down before it runs, so a restart knows what
//! already happened, and every call goes through `Ctx::call` as the agent, so policy decides.

use crate::agent::Agent;
use crate::context::documents::{self, Documents};
use crate::conversation::folder_access;
use crate::mark::untrusted;
use crate::redact;
use crate::run::outside::{self, Ending};
use crate::run::waits;
use crate::run::write::Writer;
use crate::run::{self, Run, RunState};
use crate::types::*;
use chausar_kernel::approval;
use chausar_kernel::base::rank_tools;
use chausar_kernel::{Code, Ctx, Effect, Error, Result, ToolSpec, enum_str, new_id};
use chausar_providers::runtime::{OwnAct, Permit, ToolHost};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::Arc;

mod browser_input;
mod calls;
mod continuation;
mod reconnect;
mod reply;
pub(crate) mod reply_read;
mod research;
mod review;
mod scope;
pub use calls::{call_key, calls, cut_off, lose_open, lose_turn};
use calls::{in_words, load_call};
pub(crate) use calls::{object_input, project_called, project_name};
pub use continuation::output;
pub use reconnect::settle_asked;
use scope::Scope;
pub(crate) use scope::{REVOKED, native_tools, profile_allows, unrestricted};

chausar_kernel::machine! {
    /// One tool call by an agent.
    CallMachine: "tool call" on "run_calls";
    states CallState {
        Started = "started" ("Running."),
        Asked = "asked" ("Waiting for the owner's answer."),
        Done = "done" final ("Finished."),
        Failed = "failed" final ("It did not work, or was refused."),
        Lost = "lost" final ("Chausar stopped while it ran, so nobody saw how it ended."),
    }
    events CallEvent { Finish = "finish", Fail = "fail", Ask = "ask", Lose = "lose" }
    Started: Finish => Done, Fail => Failed, Ask => Asked, Lose => Lost;
    Asked: Finish => Done, Fail => Failed;
}

/// Longest result given to a model in one piece, in characters.
const SHOWN: usize = 16_000;
/// Most tools listed up front.
const LISTED: usize = 48;
/// Longest result kept, in bytes.
const KEPT: usize = 2_000_000;
const COMPUTER_STATUS: &str = "computer.status";

/// Always offered, whatever an agent's own list says: how it plans, reports, asks and remembers.
const CORE: &[&str] = &[
    "runs.plan",
    "runs.goal",
    "runs.report",
    run::routine_report::TOOL,
    "runs.wait",
    "runs.output",
    "view.show",
    "messages.ask",
    "messages.search",
    "agents.list",
    "agents.message",
    "tasks.delegate",
    "tasks.list",
    "tasks.update",
    "memory.save",
    "memory.search",
    "skills.read",
    "skills.save",
    "view.check",
    "runs.get",
    "tasks.get",
    "tasks.create",
    "workspaces.get",
    "approvals.list",
];
/// These touch nothing but the agent's own run: its plan, its questions, what it shows. Like its
/// answer, they need no permission at any level, so they are declared as reads. They still happen
/// once, so a restart treats them as changes, and a reviewer may not use them.
const OWN: &[&str] =
    &["runs.plan", "runs.report", "runs.wait", "view.show", "messages.ask", "market.suggest"];
pub(crate) const FOLLOW_UPS: &str = "briefings.private_follow_ups";
pub(crate) const CHANGE_FOLLOW_UP: &str = "briefings.change_follow_up";
/// A goal can check the same read twice. Exclude dispatchers and operations
/// that act on the run itself even though their declared effect is Read.
pub(crate) fn reviewable(t: &ToolSpec) -> bool {
    t.agent
        && t.effect == Effect::Read
        && !OWN.contains(&t.name.as_str())
        && !matches!(t.name.as_str(), "tools.call" | crate::permit::OP)
}

pub(crate) fn check_review(ctx: &Ctx, run_id: &str, worker_turn: u32) -> Result<()> {
    if ctx.cancel.is_cancelled() || !ctx.read(|db| review_holds(db, run_id, worker_turn))? {
        return Err(Error::new(Code::Cancelled, "This work was stopped."));
    }
    Ok(())
}

fn review_holds(db: &Connection, run_id: &str, worker_turn: u32) -> Result<bool> {
    Ok(db
        .prepare_cached("SELECT 1 FROM runs WHERE id=? AND turn=? AND state='checking'")?
        .exists(params![run_id, worker_turn])?)
}

/// Listed up front when the agent may use them; everything else is found with tools.search.
const HANDY: &[&str] = &[
    "app_studio.test",
    crate::conversation::folder_access::DISCOVER,
    crate::conversation::folder_access::LIST,
    crate::conversation::folder_access::READ,
    crate::incoming_call::REQUEST,
    crate::side_work::OP,
    crate::agent::profile_proposal::OP,
    crate::own::question::ANSWER,
    FOLLOW_UPS,
    CHANGE_FOLLOW_UP,
    COMPUTER_STATUS,
    "files.list",
    "files.read",
    "files.write",
    "files.search",
    "objects.query",
    "objects.get",
    "objects.create",
    "objects.update",
];
/// Of the core tools, those found by search instead of listed, to keep the list short.
const QUIET: &[&str] =
    &["view.check", "runs.get", "tasks.get", "tasks.create", "workspaces.get", "approvals.list"];

/// Everything a tool gives back is marked as coming from outside, whatever it is called and whoever
/// added it, because most records hold words from mails, pages, files and other people. Only these are
/// not: their answers are fixed sentences in our own code, the owner agreed to every word, or the
/// text inside is marked already. Add one only if nobody else's words can ever be in what it returns.
const OURS: &[&str] = &[
    "runs.plan",
    "runs.report",
    "runs.wait",
    "view.show",
    "messages.ask",
    "agents.message",
    // Marks the piece it returns itself.
    "runs.output",
    // The owner accepted this version word for word. Steps in a mark would not be followed.
    "skills.read",
];
fn from_outside(tool: &str) -> bool {
    !OURS.contains(&tool)
}
fn as_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        v => serde_json::to_string_pretty(v).unwrap_or_default(),
    }
}
fn cut(text: &str, from: usize, max: usize) -> (String, usize) {
    let total = text.chars().count();
    (text.chars().skip(from).take(max).collect(), total)
}
/// A result of an approved call, as the agent may read it.
pub fn shown(tool: &str, v: &Value) -> String {
    let (text, total) = cut(&as_text(v), 0, SHOWN);
    let more = if total > SHOWN {
        format!("\n[{} more characters not shown]", total - SHOWN)
    } else {
        String::new()
    };
    untrusted(tool, &(text + &more))
}

pub struct Toolbox {
    documents: Documents,
    ctx: Ctx,
    scope: Arc<Scope>,
    run_id: String,
    turn: u32,
    /// A user-selected MCP tool narrows discovery, including static MCP catalog operations.
    requested: Option<String>,
    mcp_blocked: bool,
    private_chat: bool,
    side_work: bool,
    /// Only looks. Used by the reviewer, who must not change what it judges.
    read_only: bool,
    review_reads: review::Reads,
    started: std::time::Instant,
    pub(crate) budget_stop: tokio_util::sync::CancellationToken,
    research: Option<research::Research>,
    writer: Option<Arc<Writer>>,
}
enum Ready {
    Go(String),
    /// Finished before a restart; its saved result.
    Known(String, Value),
    Refused(Error),
}

fn call_digest(name: &str, input: &Value) -> String {
    hex::encode(Sha256::digest(format!("{name}\n{input}")))
}

impl Toolbox {
    pub fn new(ctx: Ctx, agent: Agent, run: &Run, writer: Option<Arc<Writer>>) -> Result<Toolbox> {
        let (run_id, only) = (run.id.clone(), run.tools.clone());
        let mcp_blocked = ctx.read(|db| crate::queue::request::blocked(db, &run_id))?;
        let requested = ctx.read(|db| crate::queue::request::saved(db, &run_id))?.map(|pin| pin.tool);
        let side_work = crate::side_work::source_kind(run) && requested.is_none() && !mcp_blocked;
        // Discovery only. The operations recheck the live request and its
        // permissions before revealing an item and again on approval.
        let private_chat = writer.is_some()
            && run.kind == run::RunKind::Chat
            && run.actor == chausar_kernel::Actor::Owner
            && !run.computer_blocked
            && run.parent_run_id.is_none()
            && only.is_none()
            && requested.is_none()
            && !mcp_blocked
            && ctx.read(|db| {
                Ok(db
                    .prepare_cached(
                        "SELECT 1 FROM conversations WHERE id=? AND workspace_id=? AND kind='direct'
                 AND parent_id IS NULL AND about IS NULL AND origin='owner' AND state='open'",
                    )?
                    .exists([&run.conversation_id, &run.workspace_id])?)
            })?;
        Ok(Toolbox {
            documents: Documents::new(),
            ctx,
            scope: Arc::new(Scope::new(run, agent.profile.tools, writer.is_none())),
            run_id,
            turn: run.turn,
            requested,
            mcp_blocked,
            private_chat,
            side_work,
            read_only: writer.is_none(),
            review_reads: review::Reads::default(),
            started: std::time::Instant::now(),
            budget_stop: Default::default(),
            research: (writer.is_some()
                && run.kind == run::RunKind::Chat
                && run.parent_run_id.is_none()
                && run.task_id.is_none()
                && matches!(run.actor, chausar_kernel::Actor::Owner | chausar_kernel::Actor::Person { .. }))
            .then(research::Research::default),
            writer,
        })
    }
    pub(crate) fn with_documents(mut self, documents: Documents) -> Self {
        self.documents = documents;
        self
    }
    pub(crate) fn admit(&self) -> Result<()> {
        if self.budget_stop.is_cancelled() {
            return Err(Error::new(Code::BudgetExceeded, run::flow::tools::LIMIT));
        }
        self.check_reviewer()?;
        let result = self.ctx.write(|tx| {
            self.scope.current(tx)?;
            run::flow::tools::charge(tx, &self.run_id)
        });
        if result.as_ref().is_err_and(|e| e.code == Code::BudgetExceeded) {
            self.budget_stop.cancel();
        }
        result
    }
    fn check_reviewer(&self) -> Result<()> {
        if self.ctx.cancel.is_cancelled() {
            return Err(Error::new(Code::Cancelled, "This work was stopped."));
        }
        if self.read_only {
            check_review(&self.ctx, &self.run_id, self.turn)?;
        }
        Ok(())
    }
    fn available_here(&self, name: &str) -> bool {
        if crate::conversation::folder_access::is_tool(name)
            && (self.read_only || !crate::conversation::folder_access::available(&self.ctx))
        {
            return false;
        }
        if matches!(name, FOLLOW_UPS | CHANGE_FOLLOW_UP) && !self.private_chat {
            return false;
        }
        if matches!(name, crate::side_work::OP | crate::agent::profile_proposal::OP) && !self.side_work {
            return false;
        }
        if name == crate::incoming_call::REQUEST
            && (self.read_only || !crate::incoming_call::available(&self.ctx))
        {
            return false;
        }
        if name.starts_with("mcp.")
            && (self.mcp_blocked || self.requested.as_deref().is_some_and(|t| t != name))
        {
            return false;
        }
        // Workflows can dispatch a tool under a different identity.
        if (self.mcp_blocked || self.requested.is_some())
            && matches!(name, "workflows.run" | "workflows.run_retry" | "workflows.test_run")
        {
            return false;
        }
        true
    }
    fn callable(&self, t: &ToolSpec) -> bool {
        t.agent && (!self.read_only || reviewable(t))
    }
    fn check_tool(&self, name: &str) -> Result<()> {
        if self.available_here(name) {
            self.ctx.read(|db| {
                let result = self.scope.check(db, name);
                if name == COMPUTER_STATUS
                    && result.as_ref().is_err_and(|e| e.code == Code::Denied)
                    && self.scope.allows_run(db, name)?
                {
                    return Err(Error::new(
                        Code::Denied,
                        "This agent’s tools do not allow it to check computer control.",
                    )
                    .recovery("Open the agent’s page, choose What it may do, and check Tools."));
                }
                result
            })
        } else {
            Err(Error::new(Code::Denied, "This piece of work may not use that tool.")
                .recovery("Finish with what you have been given, and say what is missing."))
        }
    }
    pub(crate) async fn review_read(&self, name: &str, input: Value) -> Result<Value> {
        self.admit()?;
        self.check_tool(name)?;
        let (spec, facts) = self.ctx.facts(name, &input).await?;
        if self.ctx.k.ops().get(name).is_none() || !reviewable(&spec) || facts.effect != Some(Effect::Read) {
            let op = name;
            return Err(Error::invalid(format!("\"{op}\" cannot be used as a check.")));
        }
        self.check_tool(name)?;
        let result = self.scope.guarded(&self.ctx, name).without_optional_fetches().call(name, input).await;
        self.check_reviewer()?;
        self.check_tool(name)?;
        result
    }
    async fn all(&self) -> Result<Vec<ToolSpec>> {
        let mut all = self.ctx.k.tools(&self.ctx).await?;
        // Contextual discovery can read the database itself. Check the saved ceiling after it
        // and after the asynchronous tool sources return.
        all.retain(|t| self.callable(t) && self.available_here(&t.name));
        self.ctx.read(|db| {
            let saved = self.scope.current(db)?;
            all.retain(|t| {
                // Offer a way to explain a disabled check without running the host probe.
                (t.name == COMPUTER_STATUS || self.scope.allows_profile(&saved, &t.name))
                    && self.scope.allows_run(db, &t.name).unwrap_or(false)
            });
            Ok(())
        })?;
        // `runs.own_tool` is asked by the run itself, never by a model.
        all.retain(|t| !matches!(t.name.as_str(), "tools.search" | "tools.call" | crate::permit::OP));
        self.check_reviewer()?;
        Ok(all)
    }
    /// Some runtimes only take letters, digits and underscores in names, or add their own prefix.
    async fn real_name(&self, name: &str) -> Result<String> {
        if name.starts_with("tools.") || name.starts_with("mcp.") || self.ctx.k.ops().get(name).is_some() {
            return Ok(name.into());
        }
        let flat = |s: &str| s.replace(['.', '-'], "_");
        let want = flat(name.rsplit("__").next().unwrap_or(name));
        let bare = want.strip_prefix("chausar_").unwrap_or(&want);
        if matches!(bare, "tools_search" | "tools_call") {
            return Ok(bare.replacen('_', ".", 1));
        }
        if want == "view" {
            return Ok("view.show".into());
        }
        // Recognize a scoped read even when discovery no longer offers it. A refused call
        // can still carry private arguments in the runtime's session.
        if let Some(name) = project_name(bare) {
            return Ok(name.into());
        }
        Ok(self
            .all()
            .await?
            .into_iter()
            .find(|t| t.name == name || flat(&t.name) == want)
            .map_or_else(|| name.to_string(), |t| t.name))
    }
    fn search_spec(&self) -> Result<Vec<ToolSpec>> {
        let mut out = vec![];
        for n in ["tools.search", "tools.call"] {
            out.extend(self.ctx.k.ops().get(n).map(|o| o.spec.clone()));
        }
        Ok(out)
    }

    /// Write the call down, or answer it from what is already known.
    fn begin(&self, spec: &ToolSpec, effect: Effect, input: &Value) -> Result<Ready> {
        let own = OWN.contains(&spec.name.as_str());
        let (effect, repeats) =
            if own { (Effect::Write, spec.name == "runs.plan") } else { (effect, spec.idempotent) };
        let digest = call_digest(&spec.name, input);
        self.ctx.write(|tx| {
            self.scope.check(tx, &spec.name)?;
            let private = approval::reply_write(&spec.name, input)
                && !chausar_files::store::reply::workspace_edit(tx, self.ctx.workspace()?, &self.run_id, input)?;
            let mut old = tx
                .query_row(
                    "SELECT * FROM run_calls WHERE run_id=? AND digest=? AND replay=1 ORDER BY created_at DESC LIMIT 1",
                    params![self.run_id, digest],
                    load_call,
                )
                .optional()?;
            // A discarded private draft is not a completed workspace save. A new
            // request must pass policy again and stage bytes for this turn.
            if private && let Some(o) = old.take() {
                tx.execute("UPDATE run_calls SET replay=0 WHERE id=?", [&o.id])?;
            }
            if effect.leaves_chausar() {
                let run = run::get(tx, &self.run_id)?;
                // Its receipts say more than the call does, also for one that is safe to repeat.
                if let Some(o) = &old {
                    match outside::ending(tx, &run, o)? {
                        Ending::Happened | Ending::Partly => {
                            return Ok(Ready::Known(o.id.clone(), outside::answer(&self.ctx, tx, &run, o)?));
                        }
                        // Settled as not done, so this is the first time it would happen.
                        Ending::DidNot => {
                            tx.execute("UPDATE run_calls SET replay=0 WHERE id=?", [&o.id])?;
                            old = None;
                        }
                        Ending::Open | Ending::Unrecorded => {}
                    }
                }
                if let Some(e) = outside::hold(tx, &run, &spec.name, &spec.title)? {
                    return Ok(Ready::Refused(e));
                }
            }
            if let Some(o) = old.filter(|_| effect > Effect::Fetch && !repeats) {
                match o.state {
                    // Said and done before the restart: the same answer, not the same act.
                    CallState::Done => {
                        tx.execute("UPDATE run_calls SET replay=0 WHERE id=?", [&o.id])?;
                        return Ok(Ready::Known(o.id, o.output.unwrap_or(Value::Null)));
                    }
                    CallState::Lost if effect.leaves_chausar() => {
                        return Ok(Ready::Refused(
                            Error::new(
                                Code::Uncertain,
                                format!("\"{}\" was running when Chausar stopped, so it may already have happened.", spec.title),
                            )
                            .recovery("Do not do it again. Check whether it happened, or ask the owner."),
                        ));
                    }
                    CallState::Lost => {
                        tx.execute("UPDATE run_calls SET replay=0 WHERE id=?", [&o.id])?;
                        return Ok(Ready::Refused(
                            Error::new(
                                Code::Uncertain,
                                format!("\"{}\" was running when Chausar stopped. It may have finished.", spec.title),
                            )
                            .recovery("Look at the current state first. If it did not happen, call it again."),
                        ));
                    }
                    _ => {}
                }
            }
            let id = new_id("call");
            // An opaque selection belongs only to this request and its approval.
            let saved = if private {
                chausar_files::store::reply::admit(tx, &id, &self.run_id, self.turn, &redact::value(input), &digest)?
            } else if matches!(spec.name.as_str(),
                CHANGE_FOLLOW_UP | crate::agent::profile_proposal::OP | run::routine_report::TOOL
            ) {
                json!({})
            } else {
                redact::value(input)
            };
            tx.execute(
                "INSERT INTO run_calls(id,workspace_id,run_id,turn,name,title,effect,idempotent,digest,input,state,created_at,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,'started',?11,?11)",
                params![id, self.ctx.workspace()?, self.run_id, self.turn, spec.name, spec.title, enum_str(&effect)?, repeats, digest, saved.to_string(), tx.now],
            )?;
            Ok(Ready::Go(id))
        })
    }
    fn finish(&self, id: &str, name: &str, r: &Result<Value>) -> Result<()> {
        self.ctx.write(|tx| {
            let state: Option<String> =
                tx.query_row("SELECT state FROM run_calls WHERE id=?", [id], |r| r.get(0)).optional()?;
            if state.as_deref() != Some("started") {
                return Ok(());
            }
            // Stop can win the race with a host's reply. Cancelling our wait
            // says nothing about whether the action happened. Keep the call
            // open for a receipt, just as when the waiting future is dropped.
            if r.as_ref().is_err_and(|e| e.code == Code::Cancelled)
                && !run::holds(tx, &self.run_id, self.turn)?
            {
                return Ok(());
            }
            let mut asked = None;
            let (out, event) = match r {
                Ok(v) => (v.to_string(), CallEvent::Finish),
                Err(e) if e.code == Code::ApprovalRequired => {
                    let a = e.data.as_ref().and_then(|d| d["approval_id"].as_str()).unwrap_or_default();
                    tx.execute("UPDATE run_calls SET approval_id=? WHERE id=?", [a, id])?;
                    let request = approval::get(tx, a)?;
                    if !matches!(
                        request.state,
                        approval::ApprovalState::Pending | approval::ApprovalState::Approved
                    ) {
                        asked = Some(request);
                    }
                    (serde_json::to_string(e)?, CallEvent::Ask)
                }
                Err(e) => {
                    self.reconnect(tx, name, e)?;
                    (serde_json::to_string(e)?, CallEvent::Fail)
                }
            };
            let out = if out.len() <= KEPT {
                out
            } else if let Ok(value) = r {
                continuation::preview(value)
            } else {
                json!(cut(&out, 0, KEPT / 4).0).to_string()
            };
            calls::save_output(tx, id, &out)?;
            tx.advance::<CallMachine>(id, event, None)?;
            if let Some(request) = asked {
                settle_asked(tx, &request)?;
            }
            Ok(())
        })
    }
    fn show(&self, kind: CardKind, id: &str) -> Result<()> {
        match &self.writer {
            Some(w) => w.add(None, Part::Card { kind, id: id.into() }),
            None => Ok(()),
        }
    }
    /// What the model reads back.
    fn say(&self, id: &str, spec: &ToolSpec, r: Result<Value>, key: Option<&str>) -> Result<Value> {
        self.ctx.read(|db| self.scope.check_profile(db, &spec.name))?;
        let outside = from_outside(&spec.name);
        match r {
            Ok(v) => {
                // Only the registered catalogue operation can supply a package reference.
                // A repeated suggestion in one reply updates its existing card.
                if spec.name == "market.suggest"
                    && self.ctx.k.ops().get(&spec.name).is_some()
                    && let Some(reference) = v["reference"].as_str()
                    && let Some(writer) = &self.writer
                {
                    writer.add(
                        Some(&format!("package:{reference}")),
                        Part::Card { kind: CardKind::Package, id: reference.into() },
                    )?;
                }
                let text = as_text(&v);
                if text.chars().count() > SHOWN {
                    return self.shortened(id, &spec.name, &v, outside);
                }
                Ok(if outside { json!(untrusted(&spec.name, &text)) } else { v })
            }
            Err(e) => match e.code {
                Code::ApprovalRequired => {
                    let a = e
                        .data
                        .as_ref()
                        .and_then(|d| d["approval_id"].as_str())
                        .unwrap_or_default()
                        .to_string();
                    let sequence = matches!(spec.name.as_str(), "browser.run_steps" | "browser.replay");
                    let completed = e.data.as_ref().and_then(|d| d["completed"].as_u64());
                    let what = e.message.trim_start_matches("Waiting for the owner: ").to_string();
                    let wait: Option<String> = self.ctx.write(|tx| {
                        self.scope.check_profile(tx, &spec.name)?;
                        let request = approval::get(tx, &a)?;
                        if request.state == approval::ApprovalState::Withdrawn {
                            return Err(Error::new(Code::Denied, REVOKED));
                        }
                        waits::on_approval(tx, &request)?;
                        Ok(tx.query_row(
                            "SELECT id FROM run_waits WHERE run_id=? AND key=? AND kind='approval' ORDER BY rowid DESC LIMIT 1",
                            params![self.run_id,format!("approval:{a}")], |r| r.get(0),
                        ).optional()?)
                    })?;
                    self.show(CardKind::Approval, &a)?;
                    let next = if spec.name == crate::side_work::OP {
                        "The owner can decide in this chat. Continue your reply without waiting or repeating the request. If approved, the side result will appear here when ready."
                    } else if sequence {
                        "The browser stopped for the owner's decision. Earlier steps may already have run. Chausar handles the pending request. Do not repeat the sequence or try another route. Wait for the result, then inspect the tab before considering any remaining steps."
                    } else {
                        "The owner has been asked. Nothing has been done yet. If they agree, Chausar does it exactly as you requested and tells you the result. Do not call it again and do not look for another way. Carry on with anything that does not depend on it, then say what you are waiting for and end your turn."
                    };
                    let mut result = json!({
                        "status": "waiting_for_owner",
                        "approval_id": a,
                        "request": what,
                        "what_happens_next": next,
                    });
                    if sequence && let Some(count) = completed {
                        result["completed"] = json!(count);
                    }
                    if let (Some(writer), Some(key), Some(wait)) = (&self.writer, key, wait) {
                        writer.wait_for(key, wait, &result);
                    }
                    Ok(result)
                }
                Code::AuthRequired | Code::Missing => {
                    let Some(c) = e.data.as_ref().and_then(|d| d["connector"].as_str()).map(str::to_string)
                    else {
                        return Err(e);
                    };
                    // Keep a request for a particular account bound to it, even if the owner has
                    // another account on this service. Never include the address or sign-in data.
                    let account = e.data.as_ref().and_then(|d| d["connection_id"].as_str());
                    let target = account.map_or_else(|| c.clone(), |id| format!("{c}:{id}"));
                    let wait = self.ctx.write(|tx| {
                        let run = run::get(tx, &self.run_id)?;
                        if run.state != RunState::Working {
                            return Ok(None);
                        }
                        let what = format!("{c} to be connected");
                        waits::on_connection(tx, &run, &format!("connection:{target}"), &what, id).map(Some)
                    })?;
                    self.show(CardKind::Connection, &target)?;
                    let result = json!({
                        "status": "waiting_for_connection",
                        "connector": c,
                        "what_happens_next": format!("{} The owner has been shown a button to connect it, and you will be told when it is ready. Carry on with anything else, then end your turn.", e.message),
                    });
                    if let (Some(writer), Some(key), Some(wait)) = (&self.writer, key, wait) {
                        writer.wait_for(key, wait, &result);
                    }
                    Ok(result)
                }
                // A service outside may have written why it failed. What to do next is ours.
                _ if self.ctx.k.ops().get(&spec.name).is_none() || spec.effect == Effect::Fetch => {
                    Err(Error { message: untrusted(&spec.name, &e.message), ..e })
                }
                _ => Err(e),
            },
        }
    }
}

#[async_trait::async_trait]
impl ToolHost for Toolbox {
    async fn tools(&self) -> Result<Vec<ToolSpec>> {
        self.check_reviewer()?;
        if self.scope.only.as_ref().is_some_and(Vec::is_empty) {
            return Ok(vec![]);
        }
        let mut all = self.all().await?;
        if self.scope.only.is_some() && all.len() <= LISTED {
            return Ok(all); // so few that there is nothing to search for
        }
        let has_document = self.documents.values().any(documents::Document::offered);
        let attached = |name: &str| has_document && name == documents::READ;
        all.retain(|t| {
            let n = t.name.as_str();
            attached(n)
                || (CORE.contains(&n) && !QUIET.contains(&n))
                || self.requested.as_deref() == Some(n)
                || HANDY.contains(&n)
                || self.scope.initially_named(n)
        });
        all.sort_by_key(|t| {
            (!attached(&t.name), CORE.iter().position(|c| *c == t.name).unwrap_or(usize::MAX))
        });
        all.truncate(LISTED);
        let mut out = self.search_spec()?;
        out.extend(all);
        Ok(out)
    }
    fn refused_call(&self) -> Result<()> {
        self.admit()
    }
    fn check_usage(&self, usage: &chausar_providers::runtime::Usage) -> Result<()> {
        if self.budget_stop.is_cancelled() {
            return Err(Error::new(Code::BudgetExceeded, run::flow::tools::LIMIT));
        }
        if !self.read_only {
            let extra = Used::model(usage, self.started.elapsed());
            if let Some(why) = self.ctx.read(|db| {
                let active = run::get(db, &self.run_id)?;
                run::flow::while_working(db, &active, &extra)
            })? {
                return Err(Error::new(Code::BudgetExceeded, why));
            }
        }
        Ok(())
    }
    async fn call(&self, name: &str, input: Value) -> Result<Value> {
        self.admit()?;
        chausar_kernel::saved_signins::check_indirect(name, &input)?;
        let (mut name, mut input) = (self.real_name(name).await?, input);
        if name == "tools.call" {
            input = object_input(input);
            let inner = input["name"]
                .as_str()
                .ok_or_else(|| Error::invalid("Say which tool: {\"name\": ..., \"input\": {...}}."))?
                .to_string();
            name = self.real_name(&inner).await?;
            input = input.get_mut("input").map(Value::take).unwrap_or(Value::Null);
            if name.starts_with("tools.") {
                return Err(Error::invalid("Call the tool itself, not tools.call or tools.search."));
            }
        }
        input = object_input(input);
        chausar_kernel::saved_signins::check_indirect(&name, &input)?;
        if folder_access::is_tool(&name) {
            return self.project(&name, input).await;
        }
        if name == crate::permit::OP || self.scope.only.as_ref().is_some_and(Vec::is_empty) {
            return Err(Error::new(Code::Denied, "This piece of work may not use that tool.")
                .recovery("Finish with what you have been given, and say what is missing."));
        }
        input = crate::own::private_input::safe_input(&name, input);
        if name == run::routine_report::TOOL {
            run::routine_report::clean_input(&mut input);
        }
        if name == "tools.search" {
            let limit = input["limit"].as_u64().unwrap_or(12).clamp(1, 30) as usize;
            let hits = rank_tools(self.all().await?, input["query"].as_str().unwrap_or_default(), limit);
            if hits.is_empty() {
                return Ok(json!("Nothing matches. Try other words, or do it with what you have."));
            }
            let known = |t: &ToolSpec| self.ctx.k.ops().get(&t.name).is_some();
            // What a connected service says about its own tools is its word, not ours.
            let all = hits.into_iter().map(|t| {
                let about = if known(&t) { t.description } else { untrusted("about this tool", &t.description) };
                json!({ "name": t.name, "description": about, "effect": t.effect, "input_schema": t.input_schema })
            });
            return Ok(all.collect());
        }
        // Do not run even a tool's preflight after its permission has been removed.
        self.check_tool(&name)?;
        // Match the adapter's arguments before browser aliases are repaired.
        let step = self.writer.as_ref().map(|_| call_key(&name, &input));
        if self.ctx.k.ops().get(&name).is_some() {
            input = browser_input::repair(&name, input)?;
        }
        // A named tool may need live discovery before it has a call record.
        let (spec, facts) = match self.ctx.facts(&name, &input).await {
            Err(e) if name.starts_with("mcp.") && e.code == Code::AuthRequired => {
                self.ctx.write(|tx| self.reconnect(tx, &name, &e))?;
                return Err(e);
            }
            result => result?,
        };
        let effect = facts.effect.map_or(spec.effect, |e| e.max(spec.effect));
        if !self.callable(&spec) || self.read_only && effect != Effect::Read {
            let why = if self.read_only {
                "A reviewer only looks."
            } else {
                "The owner has not given you this tool."
            };
            return Err(Error::new(Code::Denied, format!("You cannot use \"{}\". {why}", spec.title))
                .recovery("Do it another way with the tools you have, or tell the owner what you need."));
        }
        self.check_tool(&name)?;
        let research = self.research_check(&spec.name, effect, &input).await?;
        let document = (name == documents::READ)
            .then(|| input["file_id"].as_str().and_then(|id| self.documents.get(id)))
            .flatten();
        if let Some(document) = document {
            document.check(&self.ctx, &self.run_id)?;
            if !document.first_request()? {
                return Ok(json!(
                    "This attachment was already requested this turn. Use the first result or its continuation. If it failed, explain the problem and ask for a readable copy."
                ));
            }
        }
        if let (Some(w), Some(key), Some(what)) =
            (&self.writer, &step, in_words(&spec.title, facts.summary.as_deref()))
        {
            w.called(key, what)?;
        }
        let ctx = self.scope.guarded(&self.ctx, &name);
        if self.read_only {
            return self.call_for_review(ctx, &name, &spec, input).await;
        }
        let id = match self.begin(&spec, effect, &input)? {
            Ready::Go(id) => id,
            Ready::Known(id, v) => return self.say(&id, &spec, Ok(v), None),
            Ready::Refused(e) => return Err(e),
        };
        let mut ctx = ctx.with_tool_call(&id);
        if self.check_tool("providers.recheck").is_err() {
            ctx = ctx.without_optional_fetches();
        }
        if name == "files.read" {
            return self.read_file(ctx, &id, &spec, input, step.as_deref()).await;
        }
        let r = ctx.call(&name, input).await.and_then(|v| {
            if let Some(document) = document {
                document.check(&self.ctx, &self.run_id)?;
            }
            Ok(v)
        });
        self.finish(&id, &name, &r)?;
        if let Some(check) = research {
            check.record(&r);
        }
        self.say(&id, &spec, r, step.as_deref())
    }
    async fn permit(&self, act: &OwnAct) -> Result<Permit> {
        if self.ctx.read(|db| run::flow::tools::bounded(db, &self.run_id))? {
            self.admit()?;
            return Ok(Permit::No);
        }
        if self.ctx.read(|db| self.scope.check_native(db)).is_err() {
            return Ok(Permit::No);
        }
        let scope = self.scope.clone();
        let ctx = self.ctx.clone().with_write_check(move |db| scope.check_native(db));
        crate::permit::ask(&ctx, &self.run_id, act, |id| self.show(CardKind::Approval, id)).await
    }
}

pub(crate) fn register(s: &mut chausar_kernel::Setup) {
    reply::register(s);
    s.machine::<CallMachine>();
}
