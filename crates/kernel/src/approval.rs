//! Exceptions that need the owner. An approval stores the exact call, so saying yes runs that call
//! and nothing else, once, even after a restart.

use crate::clock::{DAY, HOUR, Ms, SECOND};
use crate::db::{Tx, json_col, new_id};
use crate::error::{Code, Error, Result};
use crate::event::NewEvent;
use crate::external::{self, Receipt, ReceiptState};
use crate::job::{JobCtx, JobHandler, NewJob, Outcome};
use crate::kernel::{Actor, Ctx, Kernel};
use crate::op::{Effect, Facts, ToolSpec};
use crate::policy::{self, Decision, Limits, PolicyInput, Question, Rule, Scope};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs::{File, TryLockError};
use tokio_util::sync::CancellationToken;

mod expiry;
pub(crate) mod reply;
pub use reply::{ReplyReview, check_reply_approval, private_receipt, private_reply, reply_write};
pub mod native;
pub(crate) use expiry::{ApprovalExpiry, WatchApproval, expired_call, watch};

const LIFETIME: Ms = 7 * DAY;

pub const TOOL_DISPATCHED: &str = "tool_approval_dispatched";
pub const TOOL_REVOKED_WHILE_RUNNING: &str = "tool_approval_revoked_while_running";
pub const MEMBER_MAIL_CONFIRMED: &str = "member_confirmed_mail";

crate::machine! {
    /// A question only the owner can answer.
    ApprovalMachine: "approval" on "approvals";
    states ApprovalState {
        Pending = "pending" ("Waiting for you."),
        Approved = "approved" ("You said yes. It is being done."),
        Done = "done" final ("You said yes and it was done."),
        Failed = "failed" final ("You said yes but it did not work."),
        Declined = "declined" final ("You said no."),
        Expired = "expired" final ("It was not answered in time."),
        Withdrawn = "withdrawn" final ("It is no longer needed."),
    }
    events ApprovalEvent { Approve = "approve", Decline = "decline", Expire = "expire", Withdraw = "withdraw", Succeed = "succeed", Fail = "fail" }
    Pending: Approve => Approved, Decline => Declined, Expire => Expired, Withdraw => Withdrawn;
    Approved: Succeed => Done, Fail => Failed;
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Approval {
    pub id: String,
    pub workspace_id: String,
    pub tool: String,
    pub title: String,
    /// What will happen if approved, in one sentence.
    pub summary: String,
    pub effect: Effect,
    pub input: Value,
    pub facts: Facts,
    /// Why it was not already covered.
    pub because: String,
    pub actor: Actor,
    /// The agents whose work this is. "Always" is a yes to all of them together.
    pub agents: Vec<String>,
    pub state: ApprovalState,
    pub answer_note: Option<String>,
    pub result: Option<Value>,
    /// Set only on an owner's restored draft review. Version checks also apply to private revisions.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub private_reply: bool,
    /// Delivery of the one-time permission reply over ACP. Absent on older requests and other approvals.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_permission_delivery: Option<native::NativePermissionDelivery>,
    pub expires_at: Ms,
    pub created_at: Ms,
    pub updated_at: Ms,
}
/// The Home module checks an approved page again inside the transaction
/// that opens the next agent turn. Never replay the stored result as news.
pub struct RecheckFollowUps(pub fn(&Ctx, &Tx, &Approval) -> Result<Value>);

/// Record who answered for a consumer of the decision, in the transaction that accepts it.
/// The actor on the approval is the requester. Later approval events can be emitted by jobs.
pub struct RecordAnswerOrigin(pub fn(&Ctx, &Tx, &Approval) -> Result<()>);

/// Check a tool's installation in the transaction that binds an approval, and identify it
/// for later revocation. Return `None` for operations without a revocable source.
pub struct BindSource {
    pub bind: fn(&Connection, &str, &str, &Value, &Facts) -> Result<Option<String>>,
    pub legacy_matches: fn(&Connection, &Approval, &str, i64) -> Result<bool>,
}

/// Recover a tool's committed result before rechecking the records it already changed. The
/// reader must verify durable proof tied to the exact request and return only its saved result.
/// Use for local changes through `Ctx::write`, which refuses new writes during shutdown while
/// the approved call waits for any post-commit work to finish.
pub struct RecoverCommittedApproval(
    pub &'static str,
    pub fn(&Connection, &Approval) -> Result<Option<Value>>,
);

/// `facts` as they are stored. Forgetting a person once put a mark in place of the whole stamp of
/// their record, and such a question must still open, or the list it stands in would not: a stamp
/// that cannot be read is left out, and with it what a yes was tied to, so it can never run.
fn facts(r: &rusqlite::Row) -> rusqlite::Result<Facts> {
    let mut v: Value = json_col(r, "facts")?;
    if let Ok(f) = Facts::deserialize(&v) {
        return Ok(f);
    }
    if let Some(o) = v.as_object_mut() {
        o.remove("bound");
        if let Some(s) = o.get_mut("stamps").and_then(Value::as_array_mut) {
            s.retain(|s| crate::shown::Stamp::deserialize(s).is_ok());
        }
    }
    Ok(serde_json::from_value(v).unwrap_or_default())
}
fn load(r: &rusqlite::Row) -> rusqlite::Result<Approval> {
    Ok(Approval {
        id: r.get("id")?,
        workspace_id: r.get("workspace_id")?,
        tool: r.get("tool")?,
        title: r.get("title")?,
        summary: r.get("summary")?,
        effect: crate::db::enum_col(r, "effect")?,
        input: json_col(r, "input")?,
        facts: facts(r)?,
        because: r.get("because")?,
        actor: json_col(r, "actor")?,
        agents: json_col(r, "agents")?,
        state: crate::db::enum_col(r, "state")?,
        answer_note: r.get("answer_note")?,
        result: r.get::<_, Option<String>>("result")?.and_then(|s| serde_json::from_str(&s).ok()),
        private_reply: false,
        native_permission_delivery: native::load(r)?,
        expires_at: r.get("expires_at")?,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
    })
}
pub(crate) fn find(c: &rusqlite::Connection, id: &str) -> Result<Option<Approval>> {
    Ok(c.query_row("SELECT * FROM approvals WHERE id=?", [id], load).optional()?)
}
pub fn get(c: &rusqlite::Connection, id: &str) -> Result<Approval> {
    find(c, id)?.ok_or_else(|| Error::not_found("request", id))
}
pub fn list(
    c: &rusqlite::Connection,
    ws: Option<&str>,
    state: Option<ApprovalState>,
) -> Result<Vec<Approval>> {
    list_at(c, ws, state, None)
}

// The worker may still be asleep when a screen reconnects or a notice is clicked.
// Project the deadline on reads without advancing the machine or waking the run.
// Internal callers without a clock still see the stored state.
pub(crate) fn at_deadline(mut a: Approval, now: Ms) -> Approval {
    if a.state == ApprovalState::Pending && a.expires_at <= now {
        a.state = ApprovalState::Expired;
        a.updated_at = a.expires_at;
    }
    a
}

pub(crate) fn list_at(
    c: &rusqlite::Connection,
    ws: Option<&str>,
    state: Option<ApprovalState>,
    now: Option<Ms>,
) -> Result<Vec<Approval>> {
    // Filter before the limit so a backlog of late timers cannot hide a live request.
    let mut q = c.prepare_cached(
        "SELECT * FROM approvals WHERE (?1 IS NULL OR workspace_id=?1)
         AND (?2 IS NULL OR ?2=CASE WHEN state='pending' AND expires_at<=?3 THEN 'expired' ELSE state END)
         ORDER BY created_at DESC LIMIT 500",
    )?;
    let rows = q.query_map(params![ws, state.map(ApprovalState::as_str), now], load)?;
    Ok(rows
        .map(|row| {
            row.map(|a| match now {
                Some(now) => at_deadline(a, now),
                None => a,
            })
        })
        .collect::<rusqlite::Result<_>>()?)
}

pub(crate) struct Ask<'a> {
    pub fixed: bool,
    pub ws: &'a str,
    pub tool: &'a str,
    pub title: &'a str,
    pub effect: Effect,
    pub input: &'a Value,
    pub facts: &'a Facts,
    pub decision: &'a Decision,
    pub actor: &'a Actor,
    pub agents: &'a [String],
    pub tool_call: Option<&'a str>,
    pub review_until: Option<Ms>,
}
/// Ask once: the same actor repeating the same call gets the same pending request.
pub(crate) fn ask(k: &Kernel, tx: &Tx, a: Ask) -> Result<Approval> {
    let private = reply::private_request(k, tx, &a)?;
    let actor = serde_json::to_string(a.actor)?;
    let digest = request_digest(a.ws, &actor, a.tool, a.input);
    let old: Option<String> = tx
        .query_row("SELECT id FROM approvals WHERE digest=? AND state='pending'", [&digest], |r| r.get(0))
        .optional()?;
    if let Some(id) = old {
        let previous = get(tx, &id)?;
        if private && original_call(tx, &previous)?.as_deref() != a.tool_call {
            // A duplicate invocation cannot borrow another call's eventual result.
            return Err(Error::conflict("This request is already waiting for the owner."));
        }
        if (!a.fixed || previous.facts.bound == a.facts.bound) && same_source(k, tx, &previous, a.facts)? {
            return Ok(previous);
        }
        // Keep a changed request available for rejection until a replacement is actually
        // requested, then retire it in the same transaction.
        tx.advance::<ApprovalMachine>(&id, ApprovalEvent::Withdraw, None)?;
        tx.wake_jobs(&format!("approval:{id}"))?;
    }
    let id = new_id("apr");
    let summary = a.facts.summary.clone().unwrap_or_else(|| a.title.to_string());
    let delivery = native::initial(a.tool, a.input);
    let receipt = private.then(|| reply::receipt(a.facts));
    let (input, facts) = receipt.as_ref().map_or((a.input, a.facts), |(i, f)| (i, f));
    let review_until = a.review_until.map(|limit| limit.min(tx.now + LIFETIME));
    let expires_at = review_until.map_or(tx.now + LIFETIME, |limit| limit.min(tx.now + expiry::UNATTENDED));
    tx.execute(
        "INSERT INTO approvals(id,workspace_id,tool,title,summary,effect,input,facts,because,actor,agents,digest,state,expires_at,created_at,updated_at,native_permission_delivery) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,'pending',?,?,?,?)",
        params![id, a.ws, a.tool, a.title, summary, crate::db::enum_str(&a.effect)?, input.to_string(), serde_json::to_string(facts)?, a.decision.because, actor, serde_json::to_string(a.agents)?, digest, expires_at, tx.now, tx.now, delivery],
    )?;
    let mut created = json!({"tool": a.tool, "summary": summary});
    if let Some(source) = &a.facts.approval_source {
        created["source_id"] = json!(source);
    }
    if let Some(call) = a.tool_call.filter(|_| a.actor.agent_id().is_some()) {
        // The origin must survive a stop between saving the approval and returning it to the agent.
        created["call_id"] = json!(call);
    }
    tx.emit(NewEvent::new(a.ws, "approvals", "created", &id, created))?;
    tx.enqueue(
        NewJob::new(a.ws, "kernel.approval_expiry", json!({"id": id, "review_until": review_until}))
            .at(expires_at)
            .dedupe(format!("expiry:{id}")),
    )?;
    let req = get(tx, &id)?;
    if private {
        let host = k.ext::<ReplyReview>().ok_or_else(revoked)?;
        (host.bind)(tx, &req, a.tool_call.ok_or_else(revoked)?, a.input, a.facts)?;
    }
    Ok(req)
}

/// Fingerprint of the exact request as stored when an approval is created.
pub fn request_digest(ws: &str, actor: &str, tool: &str, input: &Value) -> String {
    hex::encode(Sha256::digest(format!("{ws}|{actor}|{tool}|{input}").as_bytes()))
}

/// Once automatic review has handed a call to the owner, repeating that same call in the
/// same run must not obtain a second model decision or dispatch alongside its approval job.
pub(crate) fn already_reviewed(
    tx: &Tx,
    ws: &str,
    actor: &Actor,
    tool: &str,
    input: &Value,
) -> Result<Option<Error>> {
    let digest = request_digest(ws, &serde_json::to_string(actor)?, tool, input);
    // An earlier deadline for an unanswered card must not shorten the
    // replay protection on a review that already received an answer.
    let mut rows = tx.prepare_cached(
        "SELECT id, state, because FROM approvals WHERE workspace_id=? AND digest=?
         AND ((state='pending' AND expires_at>?) OR
              (state IN ('approved','done','failed','declined','withdrawn') AND created_at>?))
         ORDER BY created_at DESC",
    )?;
    let mut rows = rows.query(params![ws, digest, tx.now, tx.now - LIFETIME])?;
    while let Some(row) = rows.next()? {
        let because = row.get::<_, String>("because")?;
        if crate::review::asks_owner(&because) {
            let id: String = row.get("id")?;
            if row.get::<_, String>("state")? == "pending" {
                return Ok(Some(
                    Error::new(
                        if private_reply(&get(tx, &id)?) { Code::Denied } else { Code::ApprovalRequired },
                        "This request is already waiting for the owner.",
                    )
                    .data(json!({"approval_id": id})),
                ));
            }
            return Ok(Some(Error::new(
                Code::NotAllowedNow,
                "The owner review for this request has already ended.",
            )));
        }
    }
    Ok(None)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Remember {
    /// Only this once.
    No,
    /// Always allow this tool for this agent, to this recipient if there is one, else at this place
    /// (`Facts::place`), where it covers everyone that control reaches.
    Same,
    /// Always allow this tool for this agent.
    Tool,
    /// Up to ten further file writes in one hour, shared across pending requests.
    FileHour,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Answer {
    pub id: String,
    pub approve: bool,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub remember: Option<Remember>,
    /// Limits for the remembered permission. Spending needs at least one amount.
    #[serde(default)]
    pub limits: Option<Limits>,
    /// An edited version of the call, if the owner changed it before approving.
    #[serde(default)]
    pub input: Option<Value>,
    /// What the person read: `facts.bound` of the request (or of `approvals.preview` for an edited
    /// one) as it was on their screen. A yes without it, or to something that has changed since, is
    /// refused with the new version.
    #[serde(default)]
    pub seen: Option<String>,
}

/// A request with the owner's changes, before they say yes to it.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EditedRequest {
    pub id: String,
    pub input: Value,
}

/// What a request would do now, bound as it is now, worked out as the one who asked would see it.
pub async fn now(ctx: &Ctx, req: &Approval, input: &Value) -> Result<Facts> {
    if private_reply(req) && reply::for_review(ctx, req)?.input != *input {
        return Err(Error::invalid("Approve this request just once, as written."));
    }
    let as_them = ctx.k.ctx(req.actor.clone(), Some(&req.workspace_id));
    bound_facts(&as_them, req, input).await
}

async fn bound_facts(ctx: &Ctx, req: &Approval, input: &Value) -> Result<Facts> {
    let mut f = ctx.facts(&req.tool, input).await?.1;
    ctx.read(|c| {
        ctx.bind(c, &req.workspace_id, &req.tool, input, &mut f)?;
        if !same_source(&ctx.k, c, req, &f)? {
            return Err(Error::conflict("This request changed. Ask the agent to make a new request."));
        }
        Ok(())
    })?;
    Ok(f)
}

fn same_source(k: &Kernel, c: &Connection, req: &Approval, facts: &Facts) -> Result<bool> {
    let Some(check) = k.ext::<BindSource>() else { return Ok(true) };
    let event: Option<(Option<String>, i64)> = c
        .query_row(
            "SELECT data->>'$.source_id', seq FROM events
             WHERE workspace_id=? AND topic='approvals' AND kind='created' AND entity_id=?",
            params![req.workspace_id, req.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    match (event, facts.approval_source.as_deref()) {
        (Some((Some(saved), _)), now) => Ok(now == Some(saved.as_str())),
        (Some((None, seq)), Some(now)) => (check.legacy_matches)(c, req, now, seq),
        _ => Ok(true),
    }
}

/// An exact yes answers an ask. A current refusal still applies to the requester and their work.
pub fn policy_denial(
    requester: &Ctx,
    tx: &Tx,
    tool: &str,
    facts: &Facts,
    original_authors: &[String],
) -> Result<Option<Error>> {
    let mut authors = requester.hands(tx)?;
    for agent in original_authors {
        if !authors.contains(agent) {
            authors.push(agent.clone());
        }
    }
    let usual = requester.k.ops().get(tool).map_or(Effect::Read, |op| op.spec.effect);
    let q = Question {
        workspace_id: requester.workspace()?,
        agent_id: requester.actor.agent_id(),
        workflow_id: requester.actor.workflow_id(),
        authors: &authors,
        tool,
        usual,
        effect: facts.effect.unwrap_or(usual),
        facts,
        // Only a refusal applies here. Autonomy and time windows on allowances cannot refuse a yes.
        autonomy: crate::policy::Autonomy::Suggest,
        timezone: "UTC",
    };
    let decision = policy::recheck(tx, tx.now, &q)?;
    Ok((decision.rule == Rule::Deny).then(|| Error::new(Code::Denied, decision.because)))
}

pub async fn answer(ctx: &Ctx, a: Answer) -> Result<Approval> {
    answer_inner(ctx, a, None).await
}

/// Answer exactly as shown under a module's narrower grant. The check runs before
/// previewing and in the transaction that records the answer.
pub async fn answer_once(
    ctx: &Ctx,
    id: String,
    seen: String,
    check: impl Fn(&Connection, &Approval) -> Result<()> + Send + Sync,
    record: impl Fn(&Tx, &Approval) -> Result<()> + Send + Sync,
) -> Result<Approval> {
    let answer =
        Answer { id, seen: Some(seen), approve: true, note: None, remember: None, limits: None, input: None };
    answer_inner(ctx, answer, Some((&check, &record))).await
}

type OneTimeReview<'a> = (
    &'a (dyn Fn(&Connection, &Approval) -> Result<()> + Send + Sync),
    &'a (dyn Fn(&Tx, &Approval) -> Result<()> + Send + Sync),
);

async fn answer_inner(ctx: &Ctx, a: Answer, delegated: Option<OneTimeReview<'_>>) -> Result<Approval> {
    // A yes is to what would run now, as the person read it. An edited call is a different call:
    // look again at who it reaches, what it costs and what it says.
    let asked = ctx.read(|c| {
        let req = get(c, &a.id)?;
        if let Some((check, _)) = delegated {
            check(c, &req)?;
        }
        Ok(req)
    })?;
    let private = private_reply(&asked);
    // Editing either into or out of private staging breaks the host receipt.
    if matches!(asked.actor, Actor::Agent { .. })
        && a.approve
        && a.input.as_ref().is_some_and(|i| {
            reply_write(&asked.tool, i)
                && (!reply_write(&asked.tool, &asked.input)
                    || ["path", "expect_id", "expect_version"].iter().any(|&key| i[key] != asked.input[key]))
        })
    {
        return Err(Error::invalid("Approve this request just once, as written."));
    }
    let asked =
        if private && a.approve && asked.state == ApprovalState::Pending && asked.expires_at > ctx.k.now() {
            reply::for_review(ctx, &asked)?
        } else {
            asked
        };
    let fixed =
        private || delegated.is_some() || ctx.k.ops().get(&asked.tool).is_some_and(|op| op.fixed_approval);
    if fixed && a.approve && (a.input.is_some() || a.remember.is_some_and(|r| r != Remember::No)) {
        return Err(Error::invalid("Approve this request just once, as written."));
    }
    let current = match (a.approve, asked.state) {
        (true, ApprovalState::Pending) => {
            let requester = ctx.k.ctx(asked.actor.clone(), Some(&asked.workspace_id));
            Some(bound_facts(&requester, &asked, a.input.as_ref().unwrap_or(&asked.input)).await?)
        }
        _ => None,
    };
    let edited = match (&a.input, &current) {
        (Some(input), Some(f)) => Some((input, f.clone())),
        _ => None,
    };
    ctx.k.db().write_as(&ctx.actor.to_string(), |tx| {
        let mut req = get(tx, &a.id)?;
        if let Some((check, _)) = delegated {
            check(tx, &req)?;
        }
        if a.approve {
            crate::hold::require_running(tx, &req.workspace_id)?;
        }
        // The clock decides, not the job that usually does this: that job can be late.
        if req.state == ApprovalState::Expired || expiry::expire_due(tx, &req)? {
            return Ok(Err(Error::new(Code::NotAllowedNow, "This request is too old to answer.")
                .recovery("Start a new request if you still want this action.")));
        }
        if private {
            reply::reviewer(ctx, tx)?;
            if a.approve && req.state == ApprovalState::Pending {
                req = reply::restore(&ctx.k, tx, req)?;
                if req.actor != asked.actor || req.input != asked.input || req.facts.bound != asked.facts.bound {
                    return Err(revoked());
                }
            }
        }
        if let Some(now) = current.as_ref().filter(|_| req.state == ApprovalState::Pending)
            && (a.seen.is_none() || a.seen != now.bound || fixed && req.facts.bound != now.bound)
        {
            if private {
                return Ok(Err(Error::conflict("This request changed. Ask the agent to make a new request.")));
            }
            let changes = crate::shown::diff(&req.facts, now, None);
            // Brought up to date, so the next look shows what would run; an edit is not kept, as
            // nobody has said yes to it.
            if !fixed && edited.is_none() && req.facts.bound != now.bound {
                let summary = now.summary.clone().unwrap_or_else(|| req.title.clone());
                tx.execute(
                    "UPDATE approvals SET facts=?, summary=?, effect=?, updated_at=? WHERE id=?",
                    params![
                        serde_json::to_string(now)?,
                        summary,
                        crate::db::enum_str(&now.effect.unwrap_or(req.effect).max(req.effect))?,
                        tx.now,
                        a.id
                    ],
                )?;
                tx.emit(NewEvent::new(
                    &req.workspace_id,
                    "approvals",
                    "changed",
                    &a.id,
                    json!({"summary": summary}),
                ))?;
            }
            if fixed && req.facts.bound != now.bound {
                return Ok(Err(Error::conflict("This request changed. Ask the agent to make a new request.")));
            }
            let fresh = serde_json::to_value(get(tx, &a.id)?)?;
            return Ok(Err(crate::shown::changed_since(&changes, Some(&fresh))));
        }
        if let Some(facts) = current.as_ref().filter(|_| req.state == ApprovalState::Pending) {
            let requester = ctx.k.ctx(req.actor.clone(), Some(&req.workspace_id));
            if let Some(refusal) = policy_denial(&requester, tx, &req.tool, facts, &req.agents)? {
                tx.advance::<ApprovalMachine>(&a.id, ApprovalEvent::Withdraw, Some(&refusal.message))?;
                tx.wake_jobs(&format!("approval:{}", a.id))?;
                return Ok(Err(refusal));
            }
        }
        if let Some((_, record)) = delegated {
            record(tx, &req)?;
        }
        tx.execute("UPDATE approvals SET answer_note=? WHERE id=?", params![a.note, a.id])?;
        if !a.approve {
            tx.advance::<ApprovalMachine>(&a.id, ApprovalEvent::Decline, a.note.as_deref())?;
        } else {
            if let Some(facts) = current.as_ref().filter(|_| !private && edited.is_none()) {
                // The same call, bound as it was read: kept with the request for the run's check.
                tx.execute(
                    "UPDATE approvals SET facts=? WHERE id=?",
                    params![serde_json::to_string(facts)?, a.id],
                )?;
                req.facts = facts.clone();
            }
            if let Some((input, facts)) = &edited {
                req.effect = facts.effect.unwrap_or(req.effect);
                tx.execute(
                    "UPDATE approvals SET input=?, facts=?, effect=? WHERE id=?",
                    params![
                        input.to_string(),
                        serde_json::to_string(facts)?,
                        crate::db::enum_str(&req.effect)?,
                        a.id
                    ],
                )?;
                req.facts = facts.clone();
            }
            tx.advance::<ApprovalMachine>(&a.id, ApprovalEvent::Approve, a.note.as_deref())?;
            let remember = a.remember.unwrap_or(Remember::No);
            if remember != Remember::No {
                let same = remember == Remember::Same;
                if matches!(req.effect, Effect::Admin | Effect::Delete) {
                    return Err(Error::invalid(
                        "Deleting, and changing what Chausar may do, is asked about every time.",
                    )
                    .recovery("Approve it just this once."));
                }
                let everyone: Vec<String> = req.facts.everyone().map(str::to_string).collect();
                // Nobody named, but one control in one place is: the rule is about that control.
                let place = match (&req.facts.place, &req.facts.object_id) {
                    (Some(p), Some(id)) if same && everyone.is_empty() => Some((p.clone(), id.clone())),
                    _ => None,
                };
                if place.is_some() && req.effect >= Effect::Spend {
                    return Err(Error::invalid(
                        "Chausar cannot see what this would cost, so it cannot always allow it.",
                    )
                    .recovery("Approve it just this once."));
                }
                if same && everyone.is_empty() && place.is_none() && req.effect == Effect::Send {
                    // Saved without a name, this would allow sending to anyone.
                    return Err(Error::invalid(
                        "Chausar cannot tell who this goes to, so it cannot always allow it.",
                    )
                    .recovery("Approve it just this once."));
                }
                // Nothing covers a payment on a web page: only a person can tell what the page costs.
                if req.facts.quoted && req.effect == Effect::Spend {
                    return Err(Error::invalid(
                        "Chausar asks about every payment on a web page, because only a person can tell what the page costs.",
                    )
                    .recovery("Approve it just this once."));
                }
                // A call that did more than its tool usually does: the rule names that, or it would
                // not cover the very call it is made from. A tool from elsewhere is always named so.
                let usual = ctx.k.ops().get(&req.tool).map(|o| o.spec.effect);
                let scope = Scope {
                    tools: vec![req.tool.clone()],
                    effects: match usual {
                        Some(u) if u == req.effect => vec![],
                        Some(u) => vec![u, req.effect],
                        None => vec![req.effect],
                    },
                    // Where several agents had a hand in it, the yes is to all of them together.
                    agent_ids: match (req.agents.as_slice(), req.actor.agent_id()) {
                        ([], Some(a)) => vec![a.to_string()],
                        (all, _) => all.to_vec(),
                    },
                    workflow_ids: req.actor.workflow_id().map(|s| vec![s.to_string()]).unwrap_or_default(),
                    recipients: if same { everyone } else { vec![] },
                    object_ids: place.iter().map(|(_, id)| id.clone()).collect(),
                    ..Default::default()
                };
                let limits = if remember == Remember::FileHour {
                    if req.tool != "files.write"
                        || req.effect != Effect::Write
                        || usual != Some(Effect::Write)
                        || req.actor.agent_id().is_none()
                        || scope.agent_ids.len() != 1
                        || req.actor.agent_id() != Some(scope.agent_ids[0].as_str())
                        || req.because != policy::NO_PERMISSION
                        || a.input.is_some()
                        || a.limits.is_some()
                    {
                        return Err(Error::invalid("Only one agent can have an hour to save files.")
                            .recovery("Approve it just this once."));
                    }
                    Limits { count_per_day: Some(10), expires_at: Some(tx.now + HOUR), ..Default::default() }
                } else {
                    a.limits.clone().unwrap_or_default()
                };
                if req.effect == Effect::Spend && !limits.on_money() {
                    return Err(Error::invalid("Set a spending limit to allow this from now on."));
                }
                let title = match &place {
                    Some((p, _)) => format!("Allow: {}, {p}", req.title),
                    None => format!("Allow: {}", req.title),
                };
                // Usage belongs to the policy ID. Serialise the lookup and insert with
                // the answer so pending cards cannot double the limit or renew the clock.
                // Include timed grants saved by an earlier desktop.
                let shared_window = req.tool == "files.write"
                    && limits.count_per_day == Some(10)
                    && limits.expires_at.is_some()
                    && policy::list(tx, &req.workspace_id)?.iter().any(|p| {
                        p.enabled
                            && p.rule == Rule::Allow
                            && p.scope == scope
                            && p.limits.count_per_day == Some(10)
                            && p.limits.expires_at.is_some_and(|until| until > tx.now)
                    });
                if !shared_window {
                    policy::save(
                        tx,
                        &req.workspace_id,
                        None,
                        PolicyInput { title, rule: Rule::Allow, scope, limits, enabled: true },
                        "owner",
                    )?;
                }
            }
            tx.enqueue(
                NewJob::new(&req.workspace_id, "kernel.approved_call", json!({"id": a.id}))
                    .dedupe(format!("approved:{}", a.id))
                    .attempts(1)
                    .priority(10),
            )?;
        }
        let answered = get(tx, &a.id)?;
        if let Some(record) = ctx.k.ext::<RecordAnswerOrigin>() {
            record.0(ctx, tx, &answered)?;
        }
        tx.wake_jobs(&format!("approval:{}", a.id))?;
        Ok(Ok(answered))
    })?
}

/// The approved call, unless what it would do has changed since the yes: a draft was rewritten, a
/// version replaced, a price went up.
async fn run_approved(ctx: &Ctx, req: &Approval) -> Result<Value> {
    let now = bound_facts(ctx, req, &req.input).await?;
    let mut agreed = req.facts.clone();
    agreed.effect = Some(req.effect);
    let changes = crate::shown::diff(&req.facts, &now, None);
    if let Some((changed, what)) = agreed.changed(&now) {
        return Err(Error::new(
            Code::Conflict,
            format!("After the owner said yes, {what} changed, so nothing was done."),
        )
        .recovery("Ask again, and the owner will see it as it is now.")
        .data(json!({"changed": changed, "changes": changes})));
    }
    // A yes given before yeses were tied to what was read (no `bound`) was given under the old rule:
    // it is asked again, never run as it is.
    if req.facts.bound.is_none() || req.facts.bound != now.bound {
        return Err(Error::new(
            Code::Conflict,
            "After the owner said yes, what it would do changed, so nothing was done.",
        )
        .recovery("Ask again, and the owner will see it as it is now.")
        .data(json!({"changed": "since_yes", "changes": changes})));
    }
    if let Some(refusal) = ctx.k.db().write(|tx| policy_denial(ctx, tx, &req.tool, &now, &req.agents))? {
        return Err(refusal);
    }
    ctx.call_unchecked(&req.tool, req.input.clone()).await
}

fn was_revoked(c: &Connection, id: &str) -> Result<bool> {
    Ok(c.query_row(
        "SELECT EXISTS (
            SELECT 1 FROM approvals a JOIN events e ON e.workspace_id=a.workspace_id AND e.entity_id=a.id
            WHERE a.id=? AND e.topic='approvals' AND e.kind=?
        )",
        params![id, TOOL_REVOKED_WHILE_RUNNING],
        |r| r.get(0),
    )?)
}

fn revoked() -> Error {
    Error::new(Code::Denied, "This piece of work may not use that tool.")
}

pub(crate) fn check_revoked(c: &Connection, id: &str) -> Result<()> {
    if was_revoked(c, id)? {
        return Err(revoked());
    }
    Ok(())
}

/// Cross the dispatch boundary in the same database writer that takes back tool grants.
pub(crate) fn begin_dispatch(ctx: &Ctx, spec: &ToolSpec) -> Result<()> {
    let Some(id) = ctx.approval() else { return Ok(()) };
    ctx.k.db().write_as(&ctx.actor.to_string(), |tx| {
        let req = get(tx, id)?;
        if req.state != ApprovalState::Approved || req.tool != spec.name {
            return Err(revoked());
        }
        check_revoked(tx, id)?;
        if matches!(req.actor, Actor::Agent { .. }) {
            tx.emit(NewEvent::new(&req.workspace_id, "approvals", TOOL_DISPATCHED, id, json!({})))?;
        }
        Ok(())
    })
}

/// Whether the owner's yes to an earlier call answers for this one too, and if so, uses it up.
pub(crate) fn still_covers(
    tx: &Tx,
    id: &str,
    ws: &str,
    actor: &Actor,
    effect: Effect,
    now: &Facts,
) -> Result<bool> {
    let Ok(req) = get(tx, id) else { return Ok(false) };
    let given = matches!(req.state, ApprovalState::Approved | ApprovalState::Done) && !was_revoked(tx, id)?;
    // Tied to people, or else to the very same record: setting it up and doing it may name different
    // records (the conversation, the message), but never different people.
    let someone = now.everyone().next().is_some();
    let something = now.object_id.is_some() && now.object_id == req.facts.object_id;
    let same = Facts {
        effect: Some(req.effect),
        object_id: now.object_id.clone(),
        place: now.place.clone(),
        ..req.facts.clone()
    };
    // Everything this later call would show was read when the yes was given, word for word.
    let read: std::collections::BTreeSet<_> =
        req.facts.shown.iter().map(|s| (&s.label, &s.text, &s.digest)).collect();
    let all_read = now.shown.iter().all(|s| read.contains(&(&s.label, &s.text, &s.digest)));
    if !given
        || !all_read
        || req.workspace_id != ws
        || (req.actor.agent_id(), req.actor.workflow_id()) != (actor.agent_id(), actor.workflow_id())
        || effect == Effect::Admin
        || effect > req.effect
        || now.content.is_none()
        || !(someone || something)
        || same.changed(now).is_some()
    {
        return Ok(false);
    }
    Ok(tx.execute(
        "UPDATE approvals SET used_later_at=? WHERE id=? AND used_later_at IS NULL",
        params![tx.now, id],
    )? == 1)
}

/// Runs the stored call after a yes.
pub(crate) struct ApprovedCall;

pub(crate) fn complete(tx: &Tx, id: &str, out: &Result<Value>) -> Result<()> {
    // A transactional operation may already have committed its result alongside its changes.
    if get(tx, id)?.state != ApprovalState::Approved {
        return Ok(());
    }
    let (event, value) = match out {
        Ok(v) => (ApprovalEvent::Succeed, v.clone()),
        Err(e) => (ApprovalEvent::Fail, serde_json::to_value(e)?),
    };
    tx.execute("UPDATE approvals SET result=? WHERE id=?", params![value.to_string(), id])?;
    tx.advance::<ApprovalMachine>(id, event, out.as_ref().err().map(|e| e.message.as_str()))?;
    tx.wake_jobs(&format!("approval:{id}"))?;
    Ok(())
}

fn check_running(k: &Kernel) -> Result<()> {
    if k.stopping().is_cancelled() {
        return Err(Error::new(Code::Cancelled, "Stopped."));
    }
    Ok(())
}

fn original_call(db: &Connection, req: &Approval) -> Result<Option<String>> {
    Ok(db
        .prepare_cached(
            "SELECT data->>'$.call_id' FROM events
         WHERE workspace_id=? AND topic='approvals' AND kind='created' AND entity_id=?",
        )?
        .query_row(params![req.workspace_id, req.id], |r| r.get::<_, Option<String>>(0))
        .optional()?
        .flatten())
}

fn open_delivery(db: &Connection, req: &Approval, call: &str) -> Result<Option<Receipt>> {
    let Some(run) = req.actor.agent_id().and(req.actor.run_id()).filter(|_| req.effect.leaves_chausar())
    else {
        return Ok(None);
    };
    Ok(external::of_call(db, &req.workspace_id, run, call)?
        .into_iter()
        .find(|a| matches!(a.state(), ReceiptState::Sending | ReceiptState::Uncertain))
        .map(|a| a.receipt))
}

async fn finish(k: &Kernel, req: Approval, recovery: Option<&RecoverCommittedApproval>) -> Result<Outcome> {
    let mut ctx = k.ctx(req.actor.clone(), Some(&req.workspace_id)).under(&req.id);
    let (call, open) = k.db().read(|db| {
        let call = original_call(db, &req)?;
        let open = match &call {
            Some(call) => open_delivery(db, &req, call)?,
            None => None,
        };
        Ok((call, open))
    })?;
    if let Some(call) = call.as_deref() {
        ctx = ctx.with_tool_call(call);
    }
    if recovery.is_some() {
        check_running(k)?;
        let engine = k.clone();
        // Stop admitting writes at shutdown, but keep waiting for any drain that already began.
        ctx = ctx.with_cancel(CancellationToken::new()).with_write_check(move |_| check_running(&engine));
    }
    // A resumed job must stop at an open attempt before the handler can choose another action key.
    let out = match open {
        None if private_reply(&req) => {
            let restored = k.db().write(|tx| {
                let current = get(tx, &req.id)?;
                if current.state != ApprovalState::Approved
                    || !private_reply(&current)
                    || current.workspace_id != req.workspace_id
                    || current.actor != req.actor
                {
                    return Err(revoked());
                }
                reply::restore(k, tx, current)
            });
            match restored {
                // A difference can quote the original text. Never journal that comparison.
                Ok(full) => run_approved(&ctx, &full).await.map_err(|e| Error::new(e.code, e.message)),
                Err(_) => Err(revoked()),
            }
        }
        Some(receipt) => Err(external::uncertain(&receipt)),
        None => run_approved(&ctx, &req).await,
    };
    k.db().write(|tx| {
        let out = match (recovery, out) {
            (Some(recovery), Ok(result)) => Ok((recovery.1)(tx, &get(tx, &req.id)?)?.unwrap_or(result)),
            // Leave the approval available for startup to check its proof or recheck the request.
            (Some(_), Err(e)) if k.stopping().is_cancelled() => return Err(e),
            // Shutdown can cut off the reply after the action began. Recovery keeps this
            // revoked approval uncertain rather than claiming that cancellation stopped it.
            (_, Err(e))
                if e.code == Code::Cancelled && k.stopping().is_cancelled() && was_revoked(tx, &req.id)? =>
            {
                return Err(e);
            }
            (_, out) => out,
        };
        complete(tx, &req.id, &out)
    })?;
    Outcome::done()
}

fn execution_lock(k: &Kernel, id: &str) -> Result<Option<File>> {
    let path = k.home().dir("approval-locks")?.join(hex::encode(Sha256::digest(id)));
    let file = File::options().read(true).write(true).create(true).truncate(false).open(path)?;
    // Keep the inode in place across engines. The OS releases the lock if the engine exits.
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(e.into()),
    }
}

#[async_trait::async_trait]
impl JobHandler for ApprovedCall {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let id = job.payload::<crate::op::ById>()?.id;
        let req = job.k.db().read(|c| get(c, &id))?;
        if req.state != ApprovalState::Approved {
            return Outcome::done();
        }
        let Some(recovery) = job.k.ext::<RecoverCommittedApproval>().filter(|r| r.0 == req.tool) else {
            return finish(&job.k, req, None).await;
        };
        if job.job.workspace_id.as_deref() != Some(req.workspace_id.as_str()) {
            return Err(Error::not_found("request", &id));
        }
        let Some(lock) = execution_lock(&job.k, &id)? else {
            return Ok(Outcome::Wait { key: format!("approval:{id}"), until: Some(job.k.now() + SECOND) });
        };
        let k = job.k.clone();
        // Hold the lock through completion even if shutdown cancels the job while the tool drains.
        tokio::spawn(async move {
            let _lock = lock;
            let pending = k.db().write(|tx| {
                let current = get(tx, &id)?;
                if current.tool != req.tool
                    || current.workspace_id != req.workspace_id
                    || current.actor != req.actor
                {
                    return Err(Error::not_found("request", &id));
                }
                if current.state != ApprovalState::Approved {
                    return Ok(None);
                }
                if let Some(result) = (recovery.1)(tx, &current)? {
                    complete(tx, &id, &Ok(result))?;
                    return Ok(None);
                }
                Ok(Some(current))
            })?;
            match pending {
                Some(req) => finish(&k, req, Some(&recovery)).await,
                None => Outcome::done(),
            }
        })
        .await?
    }
}
/// A call approved just before a crash may or may not have run. Its receipt, if any, says which.
pub(crate) fn recover(k: &Kernel) -> Result<()> {
    k.db().write(|tx| {
        native::recover(tx)?;
        reply::recover(tx)?;
        let ids: Vec<(String, String)> = {
            let mut q = tx.prepare("SELECT id, workspace_id FROM approvals WHERE state='approved'")?;
            q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
        };
        for (id, ws) in ids {
            tx.enqueue(
                NewJob::new(&ws, "kernel.approved_call", json!({"id": id}))
                    .dedupe(format!("approved:{id}"))
                    .attempts(1)
                    .priority(10),
            )?;
        }
        Ok(())
    })
}
