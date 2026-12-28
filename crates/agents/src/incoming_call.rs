//! An offer to talk in the current owner chat. The engine owns the ring and the answer race.

use crate::{access, agent, conversation, only, plan, queue, redact, run, side_work};
use chausar_kernel::{
    Actor, ById, Code, Ctx, Dispatch, Effect, Empty, Error, Event, Facts, JobCtx, JobHandler, Kernel, MINUTE,
    Ms, NewEvent, NewJob, Op, Outcome, Result, Setup, Subscriber, Tx, base, enum_col, hold, new_id, policy,
    shown::Shown,
};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

pub(crate) const REQUEST: &str = "voice.request_call";
const CANCEL: &str = "voice.cancel_call";
const JOB: &str = "agents.expire_call";
const RING: Ms = 45_000;
const COOLDOWN: Ms = 2 * MINUTE;
const SUMMARY: &str = "Ring the owner in Chausar for a voice chat.";

chausar_kernel::machine! {
    CallMachine: "agent call" on "agent_calls";
    states CallState {
        Ringing = "ringing" ("The agent is waiting for the owner to answer."),
        Answered = "answered" final ("The owner answered on one device."),
        Declined = "declined" final ("The owner declined the call."),
        Missed = "missed" final ("The call expired before the owner answered."),
        Cancelled = "cancelled" final ("The call was cancelled."),
    }
    events CallEvent { Answer = "answer", Decline = "decline", Expire = "expire", Cancel = "cancel" }
    Ringing: Answer => Answered, Decline => Declined, Expire => Missed, Cancel => Cancelled;
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CallRequest {
    /// A short reason for asking to talk, shown on the owner's screens.
    reason: String,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct IncomingCallSetting {
    enabled: bool,
}

#[derive(Deserialize, Serialize, JsonSchema)]
struct CallTicket {
    id: String,
    expires_at: Ms,
}

#[derive(Serialize, JsonSchema)]
struct IncomingCall {
    id: String,
    workspace_id: String,
    conversation_id: String,
    agent_id: String,
    agent_name: String,
    reason: String,
    remaining_ms: Ms,
}

struct StoredCall {
    id: String,
    workspace_id: String,
    run_id: String,
    state: CallState,
    reason: String,
    approved: bool,
    expires_at: Ms,
}

fn load(row: &rusqlite::Row) -> rusqlite::Result<StoredCall> {
    Ok(StoredCall {
        id: row.get("id")?,
        workspace_id: row.get("workspace_id")?,
        run_id: row.get("run_id")?,
        state: enum_col(row, "state")?,
        reason: row.get("reason")?,
        approved: row.get("approved")?,
        expires_at: row.get("expires_at")?,
    })
}

fn by_id(db: &Connection, id: &str) -> Result<Option<StoredCall>> {
    Ok(db.prepare_cached("SELECT * FROM agent_calls WHERE id=?")?.query_row([id], load).optional()?)
}

fn ringing(db: &Connection) -> Result<Option<StoredCall>> {
    Ok(db
        .prepare_cached("SELECT * FROM agent_calls WHERE state='ringing'")?
        .query_row([], load)
        .optional()?)
}

fn enabled(db: &Connection, ws: &str) -> Result<bool> {
    Ok(db.prepare_cached("SELECT 1 FROM agent_call_preferences WHERE workspace_id=?")?.exists([ws])?)
}

pub(crate) fn owner(c: &Ctx, db: &Connection) -> Result<()> {
    if c.is_host_owner() {
        return Ok(());
    }
    if c.actor == Actor::Owner
        && let Some(id) = c.protected_device()
        && db
            .prepare_cached("SELECT 1 FROM devices WHERE id=? AND role='owner' AND revoked_at IS NULL")?
            .exists([id])?
    {
        return Ok(());
    }
    Err(Error::new(Code::Denied, "Use this computer or a securely connected owner device for agent calls."))
}

fn changed() -> Error {
    Error::new(Code::NotAllowedNow, "Request a call from the owner’s active one-to-one chat.")
}

fn reason(input: &CallRequest) -> Result<&str> {
    let reason = input.reason.trim();
    if reason.is_empty()
        || reason.chars().count() > 160
        || reason.chars().any(char::is_control)
        || !redact::safe_to_share(reason)
    {
        return Err(Error::invalid("Give a one-line reason of up to 160 characters without secrets."));
    }
    Ok(reason)
}

fn source(db: &Connection, ws: &str, run_id: &str) -> Result<(run::Run, agent::Agent)> {
    let r = run::in_workspace(db, ws, run_id)?;
    let a = agent::in_workspace(db, ws, &r.agent_id)?;
    let chat = conversation::in_workspace(db, ws, &r.conversation_id)?;
    let actor = Actor::Agent { run_id: r.id.clone(), agent_id: a.id.clone() };
    if !side_work::source_kind(&r)
        || !matches!(r.state, run::RunState::Working | run::RunState::Waiting | run::RunState::Done)
        || !access::of_run(db, &r.id)?.is_empty()
        || queue::request::restricted(db, &r.id)?
        || !only::within(r.tools.as_deref(), REQUEST)
        || (!a.profile.tools.is_empty() && !only::within(Some(&a.profile.tools), REQUEST))
        || a.hidden
        || a.state != agent::AgentState::Active
        || chat.kind != conversation::ConversationKind::Direct
        || chat.state != conversation::ConversationState::Open
        || chat.parent_id.is_some()
        || chat.channel_id.is_some()
        || chat.about.is_some()
        || chat.origin != "owner"
        || chat.agent_ids.len() != 1
        || chat.agent_ids[0] != a.id
        || plan::gate(db, &actor)?.is_some()
        || base::workspace(db, ws)?.state != base::WorkspaceState::Active
        || hold::is_held(db, ws)?
    {
        return Err(changed());
    }
    if !enabled(db, ws)? {
        return Err(Error::new(Code::NotAllowedNow, "The owner has incoming agent calls turned off here."));
    }
    Ok((r, a))
}

fn caller(c: &Ctx, db: &Connection) -> Result<run::Run> {
    let Actor::Agent { agent_id, run_id } = &c.actor else { return Err(changed()) };
    let (r, a) = source(db, c.workspace()?, run_id)?;
    if a.id != *agent_id || !matches!(r.state, run::RunState::Working | run::RunState::Waiting) {
        return Err(changed());
    }
    Ok(r)
}

fn facts(r: &run::Run, reason: &str) -> Facts {
    Facts {
        recipient: Some("chausar:owner".into()),
        object_id: Some(r.conversation_id.clone()),
        connector: Some("chausar".into()),
        place: Some("Chausar".into()),
        content: Some(reason.into()),
        summary: Some(SUMMARY.into()),
        ..Default::default()
    }
}

async fn call_review(c: Ctx, input: serde_json::Value) -> Result<Vec<Shown>> {
    let input: CallRequest = chausar_kernel::op::parse(input)?;
    let reason = reason(&input)?;
    c.read(|db| {
        let r = caller(&c, db)?;
        let chat = conversation::in_workspace(db, &r.workspace_id, &r.conversation_id)?;
        let note = "Note";
        Ok(vec![
            Shown::new("Conversation", format!("{} ({})", chat.title, chat.id)),
            Shown::new("Call reason", reason),
            Shown::new(note, format!("Ring the owner in Chausar for up to {} seconds. The voice chat starts only if the owner answers.", RING / 1_000)),
        ])
    })
}

fn allowed(db: &Connection, now: Ms, r: &run::Run, reason: &str, approved: bool) -> Result<bool> {
    let ws = &r.workspace_id;
    let q = policy::Question {
        workspace_id: ws,
        agent_id: Some(&r.agent_id),
        workflow_id: None,
        authors: &crate::hand::of_run(db, &r.agent_id, &r.id)?,
        tool: REQUEST,
        usual: Effect::Send,
        effect: Effect::Send,
        facts: &facts(r, reason),
        autonomy: agent::autonomy(db, &r.agent_id, &r.id)?,
        timezone: &base::workspace(db, ws)?.timezone,
    };
    Ok(match policy::recheck(db, now, &q)?.rule {
        policy::Rule::Allow => true,
        policy::Rule::Ask => approved,
        policy::Rule::Deny => false,
    })
}

fn publish(tx: &Tx, ws: &str, id: &str, kind: &str) -> Result<()> {
    tx.emit(NewEvent::new(ws, "agent_calls", kind, id, json!({})))?;
    Ok(())
}

fn settle(tx: &Tx, ring: &StoredCall, event: CallEvent) -> Result<CallState> {
    let event = if ring.expires_at <= tx.now { CallEvent::Expire } else { event };
    let state = tx.advance::<CallMachine>(&ring.id, event, None)?;
    // The reason is only needed while the call can be answered.
    tx.execute("UPDATE agent_calls SET reason='' WHERE id=?", [&ring.id])?;
    Ok(state)
}

fn offer(db: &Connection, now: Ms, ring: &StoredCall) -> Result<Option<IncomingCall>> {
    if ring.state != CallState::Ringing || ring.expires_at <= now {
        return Ok(None);
    }
    let (r, a) = match source(db, &ring.workspace_id, &ring.run_id) {
        Ok(pair) => pair,
        Err(e) if matches!(e.code, Code::NotFound | Code::NotAllowedNow) => return Ok(None),
        Err(e) => return Err(e),
    };
    if !allowed(db, now, &r, &ring.reason, ring.approved)? {
        return Ok(None);
    }
    Ok(Some(IncomingCall {
        id: ring.id.clone(),
        workspace_id: ring.workspace_id.clone(),
        conversation_id: r.conversation_id,
        agent_id: a.id,
        agent_name: a.name,
        reason: ring.reason.clone(),
        remaining_ms: ring.expires_at - now,
    }))
}

fn check_cooldown(db: &Connection, now: Ms) -> Result<()> {
    if db.prepare_cached("SELECT 1 FROM agent_calls WHERE created_at>? LIMIT 1")?.exists([now - COOLDOWN])? {
        return Err(Error::new(
            Code::NotAllowedNow,
            "A call was requested recently. Send a chat message instead.",
        ));
    }
    Ok(())
}

fn begin(c: &Ctx, tx: &Tx, conversation: &str, reason: &str) -> Result<CallTicket> {
    let r = caller(c, tx)?;
    if r.conversation_id != conversation {
        return Err(changed());
    }
    let approved = c.approval().is_some();
    if !allowed(tx, tx.now, &r, reason, approved)? {
        return Err(Error::new(Code::Denied, "This agent no longer has permission to ask for a call."));
    }
    check_cooldown(tx, tx.now)?;
    if let Some(previous) = ringing(tx)? {
        settle(tx, &previous, CallEvent::Expire)?;
    }
    let id = new_id("ring");
    let expires_at = tx.now + RING;
    let ws = &r.workspace_id;
    tx.execute(
        "INSERT INTO agent_calls(id,workspace_id,run_id,state,reason,approved,created_at,updated_at,expires_at)
         VALUES(?,?,?,'ringing',?,?,?,?,?)",
        params![id, ws, r.id, reason, approved, tx.now, tx.now, expires_at],
    )?;
    tx.enqueue(NewJob::new(ws, JOB, json!({ "id": id })).at(expires_at))?;
    publish(tx, ws, &id, "ringing")?;
    Ok(CallTicket { id, expires_at })
}

async fn request(c: Ctx, input: CallRequest) -> Result<CallTicket> {
    let reason = reason(&input)?;
    let r = c.read(|db| caller(&c, db))?;
    let agreed = c.agreed()?;
    if agreed.as_ref().is_some_and(|f| f.object_id.as_ref() != Some(&r.conversation_id)) {
        return Err(changed());
    }
    let receipt = c
        .external(
            REQUEST,
            &format!("agent-call:{}", r.id),
            SUMMARY,
            json!({ "conversation_id": r.conversation_id }),
            || async {
                match c.write(|tx| begin(&c, tx, &r.conversation_id, reason)) {
                    Ok(ticket) => Dispatch::Confirmed(json!(ticket)),
                    Err(e) => Dispatch::Rejected(e),
                }
            },
        )
        .await?;
    serde_json::from_value(receipt.response.unwrap_or_default()).map_err(Into::into)
}

fn respond(c: &Ctx, id: &str, event: CallEvent) -> Result<Option<IncomingCall>> {
    c.write(|tx| {
        owner(c, tx)?;
        let Some(ring) = by_id(tx, id)?.filter(|r| r.state == CallState::Ringing) else { return Ok(None) };
        if ring.expires_at <= tx.now {
            settle(tx, &ring, CallEvent::Expire)?;
            return Ok(None);
        }
        let current = offer(tx, tx.now, &ring)?;
        if current.is_some() && event == CallEvent::Answer {
            tx.execute(
                "UPDATE agent_calls SET answered_by=? WHERE id=?",
                params![c.protected_device().unwrap_or("host"), ring.id],
            )?;
        }
        settle(tx, &ring, if current.is_some() { event } else { CallEvent::Cancel })?;
        Ok(current)
    })
}

fn cancel(c: &Ctx, id: &str) -> Result<bool> {
    let ws = c.workspace()?;
    c.write(|tx| {
        if !matches!(c.actor, Actor::Agent { .. }) {
            owner(c, tx)?;
        }
        let Some(ring) = by_id(tx, id)?.filter(|r| r.workspace_id == ws && r.state == CallState::Ringing)
        else {
            return Ok(false);
        };
        if let Actor::Agent { agent_id, run_id } = &c.actor {
            let r = run::in_workspace(tx, ws, run_id)?;
            if *run_id != ring.run_id || *agent_id != r.agent_id {
                return Ok(false);
            }
        }
        Ok(settle(tx, &ring, CallEvent::Cancel)? == CallState::Cancelled)
    })
}

struct Expire;
#[async_trait::async_trait]
impl JobHandler for Expire {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let input: ById = job.payload()?;
        job.k.db().write(|tx| {
            if let Some(ring) = by_id(tx, &input.id)?.filter(|r| r.state == CallState::Ringing) {
                if ring.expires_at > tx.now {
                    return Ok(Outcome::Again { at: ring.expires_at });
                }
                settle(tx, &ring, CallEvent::Expire)?;
            }
            Outcome::done()
        })
    }
}

pub(crate) fn recover(k: &Kernel) -> Result<()> {
    k.db().write(|tx| {
        if let Some(ring) = ringing(tx)? {
            settle(tx, &ring, CallEvent::Cancel)?;
        }
        Ok(())
    })
}

struct AuthorityChanged;
#[async_trait::async_trait]
impl Subscriber for AuthorityChanged {
    async fn on_event(&self, k: &Kernel, e: &Event) -> Result<()> {
        let Some(ws) = e.workspace_id.as_deref() else { return Ok(()) };
        let current = k.db().read(|db| Ok(ringing(db)?.filter(|r| r.workspace_id == ws)))?;
        let Some(current) = current else { return Ok(()) };
        k.db().write(|tx| {
            if let Some(ring) = by_id(tx, &current.id)?.filter(|r| r.state == CallState::Ringing) {
                if ring.expires_at <= tx.now {
                    settle(tx, &ring, CallEvent::Expire)?;
                } else if offer(tx, tx.now, &ring)?.is_none() {
                    settle(tx, &ring, CallEvent::Cancel)?;
                }
            }
            Ok(())
        })
    }
}

pub(crate) fn available(c: &Ctx) -> bool {
    c.read(|db| caller(c, db).map(|_| ())).is_ok()
}

pub(crate) fn forget(tx: &Tx, ws: &str, who: &chausar_kernel::forget::Who) -> Result<()> {
    if let Some(ring) = ringing(tx)?.filter(|r| r.workspace_id == ws && who.is_in(&r.reason)) {
        settle(tx, &ring, CallEvent::Cancel)?;
    }
    Ok(())
}

pub(crate) fn register(s: &mut Setup) {
    s.machine::<CallMachine>();
    s.job(JOB, Expire);
    s.subscribe(
        "agents.call_authority",
        &["agents", "conversations", "policies", "runs", "workspaces"],
        AuthorityChanged,
    );
    s.ops.add(Op::new(Effect::Send, REQUEST, "Request an in-app voice call")
        .describe("Ring the owner’s open Chausar screens from your current one-to-one chat. Give a brief reason. The owner needs to answer and start voice mode. If unavailable, use a chat message.")
        .ready(|c, v| async move {
            reason(&serde_json::from_value(v)?)?;
            c.read(|db| {
                let r = caller(&c, db)?;
                if db.prepare_cached("SELECT 1 FROM agent_calls WHERE run_id=?")?.exists([&r.id])? {
                    return Ok(()); // A resumed tool call can recover its own receipt.
                }
                check_cooldown(db, c.k.now())
            })
        })
        .facts_in(|c, v| async move {
            let inspect = || {
                let input = serde_json::from_value(v)?;
                let r = c.read(|db| caller(&c, db))?;
                Ok(facts(&r, reason(&input)?))
            };
            inspect().unwrap_or_else(|e| Facts { unread: Some(e), ..Default::default() })
        })
        .shows_or(call_review), request);
    s.ops.add(
        Op::write(CANCEL, "Cancel an in-app call request").owner_only(),
        |c: Ctx, input: ById| async move { cancel(&c, &input.id) },
    );
    s.ops.add(
        Op::read("voice.incoming_calls", "See the owner’s current incoming call").ui_only().owner_only(),
        |c: Ctx, _: Empty| async move {
            c.read(|db| {
                owner(&c, db)?;
                let Some(ring) = ringing(db)? else { return Ok(None) };
                offer(db, c.k.now(), &ring)
            })
        },
    );
    s.ops.add(
        Op::write("voice.answer_call", "Answer an incoming agent call").ui_only(),
        |c: Ctx, input: ById| async move { respond(&c, &input.id, CallEvent::Answer) },
    );
    s.ops.add(
        Op::write("voice.decline_call", "Decline an incoming agent call").ui_only(),
        |c: Ctx, input: ById| async move { Ok(respond(&c, &input.id, CallEvent::Decline)?.is_some()) },
    );
    s.ops.add(
        Op::read("voice.incoming_call_setting", "See incoming agent call settings").ui_only().owner_only(),
        |c: Ctx, _: Empty| async move {
            let ws = c.workspace()?;
            c.read(|db| {
                owner(&c, db)?;
                Ok(IncomingCallSetting { enabled: enabled(db, ws)? })
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "voice.configure_incoming_calls", "Allow or turn off incoming agent calls")
            .ui_only(),
        |c: Ctx, input: IncomingCallSetting| async move {
            let ws = c.workspace()?;
            c.write(|tx| {
                owner(&c, tx)?;
                if input.enabled {
                    tx.execute("INSERT OR IGNORE INTO agent_call_preferences(workspace_id) VALUES(?)", [ws])?;
                } else {
                    tx.execute("DELETE FROM agent_call_preferences WHERE workspace_id=?", [ws])?;
                    if let Some(ring) = ringing(tx)?.filter(|r| r.workspace_id == ws) {
                        settle(tx, &ring, CallEvent::Cancel)?;
                    }
                }
                publish(tx, ws, ws, "settings_changed")?;
                Ok(input)
            })
        },
    );
}

#[test]
fn call_transitions_are_sound() {
    assert!(chausar_kernel::machine::describe::<CallMachine>().audit().is_empty());
}
