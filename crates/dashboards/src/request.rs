//! Asking the agent that made a page for a draft that answers a comment. The owner picks what it
//! gets, reads exactly that, and says yes to those words. A job does the asking, so it survives a
//! closed window or a restart. The agent only answers: it has no tools here, code checks what it
//! says, and the draft waits for the owner like any other (`revision`).
use crate::{
    check_changes,
    doc::Doc,
    hash, page_routine, reports,
    revision::{self, Seen},
    says,
    store::{self, Dashboard},
    suggest::{self, RevisionContext},
};
use chausar_kernel::{
    Actor, Code, Ctx, Error, JobCtx, JobHandler, Kernel, Ms, NewJob, Op, Outcome, Result, Setup, Tx,
    enum_col, json_col, new_id,
};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

chausar_kernel::machine! {
    /// One time the agent that made a page was asked for a draft.
    RequestMachine: "dashboard revision request" on "dashboard_revision_requests";
    states RevisionRequestState {
        Working = "working" ("The agent is working on a draft."),
        Ready = "ready" final ("Its answer became a draft."),
        Failed = "failed" final ("No draft came of it. The owner can ask again."),
        Stopped = "stopped" final ("It was stopped before there was a draft."),
    }
    events RevisionRequestEvent { Finish = "finish", Fail = "fail", Stop = "stop" }
    Working: Finish => Ready, Fail => Failed, Stop => Stopped;
}

const JOB: &str = "dashboards.revise";
const MOST_TEXT: usize = 12_000;

/// What the owner chose to share, and the comment and version it is about.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RevisionScope {
    pub id: String,
    /// The open comment to answer. Its text is always shared.
    pub comment: String,
    /// `stamp` of that comment as it was on screen.
    pub stamp: u32,
    /// The version that was on screen.
    pub version: u32,
    pub page: String,
    /// Widget ids of the cards it may see and change. With none it can only suggest a new note.
    pub cards: Vec<String>,
    /// Share the text of chosen notes too.
    #[serde(default)]
    pub notes: bool,
    /// Anything to add to the comment.
    #[serde(default)]
    pub request: String,
}
/// Everything the agent would get from this dashboard, and which agent that is.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RevisionBrief {
    pub agent_id: String,
    pub instructions: String,
    pub context: RevisionContext,
    /// Marks exactly this. Asking needs it, so what was read is what is shared.
    pub content: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RevisionAsk {
    pub scope: RevisionScope,
    /// `content` from `dashboards.revision_brief`.
    pub content: String,
    /// The newest request for this comment that was on screen. Asking the same again after a lost
    /// answer finds the request that was made.
    #[serde(default)]
    pub after: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RevisionRequestRef {
    pub id: String,
    pub request: String,
}
/// Why there is no draft, in plain words.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RevisionProblem {
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RevisionRequest {
    pub id: String,
    pub state: RevisionRequestState,
    pub at: Ms,
    pub agent_id: String,
    /// What was shared, to look at again or to ask once more.
    pub scope: RevisionScope,
    /// Suggestions that could not be used and are not in the draft.
    pub left_out: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<RevisionProblem>,
}

struct Row {
    view: RevisionRequest,
    content: String,
    after: Option<String>,
    run: Option<String>,
}
const COLS: &str = "id, state, created_at, agent_id, scope, left_out, problem, content, after_id, run_id";
fn row(r: &rusqlite::Row) -> rusqlite::Result<Row> {
    let problem: Option<String> = r.get("problem")?;
    Ok(Row {
        view: RevisionRequest {
            id: r.get("id")?,
            state: enum_col(r, "state")?,
            at: r.get("created_at")?,
            agent_id: r.get("agent_id")?,
            scope: json_col(r, "scope")?,
            left_out: r.get("left_out")?,
            problem: problem.and_then(|p| serde_json::from_str(&p).ok()),
        },
        content: r.get("content")?,
        after: r.get("after_id")?,
        run: r.get("run_id")?,
    })
}
fn latest(c: &Connection, comment: &str) -> Result<Option<Row>> {
    Ok(c.prepare_cached(&format!(
        "SELECT {COLS} FROM dashboard_revision_requests WHERE comment_id=? ORDER BY rowid DESC LIMIT 1"
    ))?
    .query_row([comment], row)
    .optional()?)
}
fn find(c: &Connection, ws: &str, id: &str) -> Result<Option<Row>> {
    Ok(c.prepare_cached(&format!(
        "SELECT {COLS} FROM dashboard_revision_requests WHERE workspace_id=? AND id=?"
    ))?
    .query_row([ws, id], row)
    .optional()?)
}
/// The newest request for a comment, for the owner's list.
pub(crate) fn newest(c: &Connection, comment: &str) -> Result<Option<RevisionRequest>> {
    Ok(latest(c, comment)?.map(|r| r.view))
}
/// The request a draft came from.
pub(crate) fn behind(c: &Connection, revision: &str) -> Result<Option<RevisionRequest>> {
    let sql = format!("SELECT {COLS} FROM dashboard_revision_requests WHERE revision_id=?");
    Ok(c.query_row(&sql, [revision], row).optional()?.map(|r| r.view))
}
pub(crate) fn working(c: &Connection, comment: &str) -> Result<bool> {
    Ok(latest(c, comment)?.is_some_and(|r| r.view.state == RevisionRequestState::Working))
}
pub(crate) fn busy() -> Error {
    Error::new(Code::NotAllowedNow, "The agent is still working on a draft for this comment.")
        .recovery("Wait for it, or stop it first.")
}
fn stopped() -> Error {
    Error::new(Code::Cancelled, "This request was stopped.")
}

/// The dashboard and what would be shared of it, if all of it is still as the owner saw it.
fn prepare(k: &Kernel, c: &Connection, ws: &str, i: &RevisionScope) -> Result<(Dashboard, RevisionBrief)> {
    let (board, comment) = revision::basis(c, k.now(), ws, seen(i))?;
    let page = board
        .pages
        .iter()
        .find(|p| p.id == i.page)
        .ok_or_else(|| Error::not_found("dashboard page", &i.page))?;
    if reports::is_report(page) {
        return Err(Error::invalid("A report page cannot be revised from a comment.")
            .recovery("Open the report to edit it."));
    }
    if comment.widget.as_ref().is_some_and(|id| !page.widgets.iter().any(|w| w.id == *id)) {
        return Err(Error::invalid("This comment is about a card on another page."));
    }
    if i.request.chars().count() > 2000 {
        return Err(Error::invalid("Write a request of up to 2,000 characters."));
    }
    let from = page_routine::chat(k, c, ws, &i.id, &i.page)?.ok_or_else(|| {
        Error::new(Code::NotAllowedNow, "This page has no open private chat with the agent that made it.")
            .recovery("Draft a revision from the comment yourself.")
    })?;
    let about = (comment.widget.as_deref(), comment.text.as_str());
    let context = suggest::context(page, &i.cards, i.notes, &i.request, about)?;
    if serde_json::to_string(&context)?.chars().count() > MOST_TEXT {
        return Err(Error::invalid("This is too much text to share at once.")
            .recovery("Choose fewer cards or write a shorter request."));
    }
    let content = hash(&json!([i, from, suggest::INSTRUCTIONS, context]).to_string());
    let instructions = suggest::INSTRUCTIONS.into();
    Ok((board, RevisionBrief { agent_id: from.agent_id, instructions, context, content }))
}
fn seen(i: &RevisionScope) -> Seen<'_> {
    Seen { id: &i.id, comment: &i.comment, stamp: i.stamp, version: i.version }
}
/// What `prepare` gives, for a request nobody stopped and that would still share just what was read.
fn still(k: &Kernel, c: &Connection, ws: &str, id: &str) -> Result<(Dashboard, RevisionBrief)> {
    let r = find(c, ws, id)?.filter(|r| r.view.state == RevisionRequestState::Working).ok_or_else(stopped)?;
    let now = prepare(k, c, ws, &r.view.scope)?;
    if now.1.content != r.content {
        return Err(changed());
    }
    Ok(now)
}
fn changed() -> Error {
    Error::conflict("What would be shared changed since you looked at it.")
        .recovery("Look at it again, then ask.")
}

fn ask(k: &Kernel, tx: &Tx, ws: &str, i: &RevisionAsk) -> Result<RevisionRequest> {
    let scope = &i.scope;
    // The comment has to be on this dashboard before anything is said about its requests.
    store::get(tx, tx.now, ws, &scope.id)?;
    crate::discussion::find(tx, ws, &scope.id, &scope.comment)?;
    let last = latest(tx, &scope.comment)?;
    if last.as_ref().map(|r| &r.view.id) != i.after.as_ref() {
        // The answer to this very request was lost: here it is, and the agent is not asked twice.
        return match last {
            Some(r) if r.after == i.after && r.content == i.content => Ok(r.view),
            _ => Err(Error::conflict("This comment has a newer request to the agent.")
                .recovery("Look at the discussion again, then choose.")),
        };
    }
    if last.is_some_and(|r| r.view.state == RevisionRequestState::Working) {
        return Err(busy());
    }
    if revision::waiting(tx, &scope.comment)?.is_some() {
        return Err(Error::new(Code::NotAllowedNow, "This comment already has a draft.")
            .recovery("Publish or discard that draft first."));
    }
    let (_, brief) = prepare(k, tx, ws, scope)?;
    if brief.content != i.content {
        return Err(changed());
    }
    let id = new_id("rvq");
    tx.execute(
        "INSERT INTO dashboard_revision_requests(id,workspace_id,dashboard_id,comment_id,agent_id,scope,content,after_id,state,created_at,updated_at)
         VALUES(?,?,?,?,?,?,?,?,'working',?,?)",
        params![id, ws, scope.id, scope.comment, brief.agent_id, serde_json::to_string(scope)?, i.content, i.after, tx.now, tx.now],
    )?;
    tx.enqueue(NewJob::new(ws, JOB, json!({"id": id})).dedupe(format!("{JOB}:{id}")).attempts(3))?;
    newest(tx, &scope.comment)?.ok_or_else(|| Error::not_found("dashboard revision request", &id))
}

/// Stop what is being worked on for a comment. Gives the agent's run, which `stop_run` ends.
pub(crate) fn halt(tx: &Tx, comment: &str) -> Result<Option<String>> {
    match latest(tx, comment)? {
        Some(r) if r.view.state == RevisionRequestState::Working => {
            tx.advance::<RequestMachine>(&r.view.id, RevisionRequestEvent::Stop, None)?;
            Ok(r.run)
        }
        _ => Ok(None),
    }
}
/// End a run whose answer nobody will use. If this is cut short, the job does it again.
pub(crate) async fn stop_run(k: &Kernel, ws: &str, run: Option<&str>) {
    let Some(run) = run else { return };
    let c = k.ctx(Actor::system("dashboards"), Some(ws));
    if let Err(e) = Box::pin(c.call("runs.stop", json!({"id": run}))).await {
        tracing::warn!(run, error = ?e, "could not stop a revision nobody needs");
    }
}
fn stop(tx: &Tx, ws: &str, i: &RevisionRequestRef) -> Result<Option<String>> {
    store::get(tx, tx.now, ws, &i.id)?;
    let r = find(tx, ws, &i.request)?
        .filter(|r| r.view.scope.id == i.id)
        .ok_or_else(|| Error::not_found("dashboard revision request", &i.request))?;
    match r.view.state {
        RevisionRequestState::Working => halt(tx, &r.view.scope.comment),
        RevisionRequestState::Ready => {
            Err(Error::new(Code::NotAllowedNow, "The agent's draft is already there.")
                .recovery("Look at the draft, then publish or discard it."))
        }
        RevisionRequestState::Failed | RevisionRequestState::Stopped => Ok(None),
    }
}

/// Write down why there is no draft. Gives the run it was left with. Nothing happens to a request
/// that was stopped or answered meanwhile.
fn fail(c: &Ctx, ws: &str, id: &str, why: &Error) -> Result<Option<String>> {
    let problem = RevisionProblem { message: why.message.clone(), recovery: why.recovery.clone() };
    c.write(|tx| {
        let Some(r) = find(tx, ws, id)? else { return Ok(None) };
        if r.view.state == RevisionRequestState::Working {
            tx.execute(
                "UPDATE dashboard_revision_requests SET problem=? WHERE id=?",
                params![serde_json::to_string(&problem)?, id],
            )?;
            tx.advance::<RequestMachine>(id, RevisionRequestEvent::Fail, None)?;
        }
        Ok(r.run)
    })
}

/// Have the agent think. The key belongs to this request alone: after a restart it finds the run that
/// was started, and a run that failed is never handed to a later request.
async fn think(j: &JobCtx, ws: &str, r: &Row) -> Result<Value> {
    let (_, brief) = j.read(|db| still(&j.k, db, ws, &r.view.id))?;
    let (k, own, id) = (j.k.clone(), ws.to_string(), r.view.id.clone());
    // Looked at again in the transaction that starts the run.
    let c = j.ctx.clone().with_write_check(move |db| still(&k, db, &own, &id).map(drop));
    let mut input = json!({
        "agent_id": brief.agent_id, "title": "Revise a dashboard page", "prompt": brief.instructions,
        "context": brief.context, "tools": [], "output_schema": suggest::schema(),
        "key": format!("{JOB}:{}", r.view.id), "background": true,
    });
    let run = Box::pin(c.call("agents.ask", input.clone())).await?;
    let run = run["run_id"].as_str().unwrap_or_default().to_string();
    let wanted = j.write(|tx| {
        Ok(tx.execute(
            "UPDATE dashboard_revision_requests SET run_id=? WHERE id=? AND state='working'",
            params![run, r.view.id],
        )?)
    })?;
    if wanted == 0 {
        stop_run(&j.k, ws, Some(&run)).await;
        return Err(stopped());
    }
    input["background"] = json!(false);
    let mut out = Box::pin(c.call("agents.ask", input)).await?;
    Ok(out["data"].take())
}

/// Turn the answer into a draft, if everything it rests on is still as it was.
async fn propose(j: &JobCtx, ws: &str, r: &Row, answer: &Value) -> Result<()> {
    let (id, scope) = (&r.view.id, &r.view.scope);
    let (board, brief) = j.read(|db| still(&j.k, db, ws, id))?;
    let mut pages = board.pages.clone();
    let page = pages
        .iter_mut()
        .find(|p| p.id == scope.page)
        .ok_or_else(|| Error::not_found("dashboard page", &scope.page))?;
    let (revised, left_out) = suggest::apply(page, &scope.cards, &brief.context, answer)?;
    *page = revised;
    if revision::changes(&board.pages, &pages)?.is_empty() {
        return Err(Error::invalid("The agent suggested nothing that can be used.")
            .recovery("Say more exactly what should change, then ask again."));
    }
    let doc = check_changes(j, Doc { title: board.title, pages }, &board.pages).await?;
    j.write(|tx| {
        // The cards took time to run, so everything is looked at again with the save.
        let (board, _) = still(&j.k, tx, ws, id)?;
        revision::changes(&board.pages, &doc.pages)?;
        let draft = revision::keep(tx, ws, seen(scope), &doc)?;
        tx.execute(
            "UPDATE dashboard_revision_requests SET revision_id=?, left_out=? WHERE id=?",
            params![draft, left_out, id],
        )?;
        tx.advance::<RequestMachine>(id, RevisionRequestEvent::Finish, None)?;
        Ok(())
    })
}

struct ReviseJob;
#[async_trait::async_trait]
impl JobHandler for ReviseJob {
    async fn run(&self, j: JobCtx) -> Result<Outcome> {
        let id = j.job.payload.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let ws = j.workspace()?.to_string();
        let Some(r) = j.read(|db| find(db, &ws, &id))? else { return Outcome::done() };
        if r.view.state != RevisionRequestState::Working {
            if r.view.state == RevisionRequestState::Stopped {
                stop_run(&j.k, &ws, r.run.as_deref()).await;
            }
            return Outcome::done();
        }
        let made = match think(&j, &ws, &r).await {
            Ok(answer) => propose(&j, &ws, &r, &answer).await,
            Err(e) => Err(e),
        };
        if let Err(e) = made {
            // Chausar is closing. The next start takes this up again and finds the same run.
            if j.cancel.is_cancelled() || j.k.stopping().is_cancelled() {
                return Err(e);
            }
            // The run may still be waiting for something, such as an AI account to be connected. The
            // owner is told now and asks again, so it must not start by itself later.
            let run = fail(&j, &ws, &id, &e)?;
            stop_run(&j.k, &ws, run.as_deref()).await;
        }
        Outcome::done()
    }
    async fn gave_up(&self, k: &Kernel, job: &chausar_kernel::job::Job, _: &Error) {
        let (Some(ws), Some(id)) = (&job.workspace_id, job.payload.get("id").and_then(Value::as_str)) else {
            return;
        };
        let c = k.ctx(Actor::system("dashboards"), Some(ws));
        let why =
            Error::unavailable("The agent's answer could not be turned into a draft.").recovery("Ask again.");
        match fail(&c, ws, id, &why) {
            Ok(run) => stop_run(k, ws, run.as_deref()).await,
            Err(e) => tracing::error!(request = id, error = ?e, "could not close a revision request"),
        }
    }
}

/// The owner's alone (`owner_only`, also for the read) and off the agents' list.
pub(crate) fn register(s: &mut Setup) {
    s.job(JOB, ReviseJob);
    s.machine::<RequestMachine>();
    s.ops.add(
        Op::read("dashboards.revision_brief", "See what an agent would get for a revision")
            .ui_only()
            .owner_only()
            .facts_in(says::of("dashboards.revision_brief")),
        |c: Ctx, i: RevisionScope| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| Ok(prepare(&c.k, db, &ws, &i)?.1))
        },
    );
    s.ops.add(
        Op::write("dashboards.revision_ask", "Ask the agent that made a page for a revision")
            .ui_only()
            .owner_only()
            .facts_in(says::of("dashboards.revision_ask")),
        |c: Ctx, i: RevisionAsk| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| ask(&c.k, tx, &ws, &i))
        },
    );
    s.ops.add(
        Op::write("dashboards.revision_stop", "Stop an agent's revision")
            .ui_only()
            .owner_only()
            .idempotent()
            .facts_in(says::of("dashboards.revision_stop")),
        |c: Ctx, i: RevisionRequestRef| async move {
            let ws = c.workspace()?.to_string();
            let run = c.write(|tx| stop(tx, &ws, &i))?;
            stop_run(&c.k, &ws, run.as_deref()).await;
            Ok(chausar_kernel::DONE)
        },
    );
}
