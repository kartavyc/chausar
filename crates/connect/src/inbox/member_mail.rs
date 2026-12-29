//! A paired member may confirm one reviewed IMAP/SMTP send under an exact owner grant.

use super::{Message, OutboxState, Thread, routing, send::SendInput};
use crate::adapters::email;
use crate::connection::{self, Connection};
use chausar_kernel::approval::{self, Approval, ApprovalState, MEMBER_MAIL_CONFIRMED};
use chausar_kernel::people::agents::AgentLevel;
use chausar_kernel::policy::{self, Limits, Policy, Rule, Scope};
use chausar_kernel::rusqlite::{Connection as Db, OptionalExtension, params};
use chausar_kernel::{
    Actor, Code, Ctx, Effect, Error, NewEvent, Result, Role, Setup, Tx,
    op::{ById, Op},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

const CONFIRM: &str = "approvals.confirm_mail";

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ConfirmMail {
    id: String,
    seen: String,
}

#[derive(Serialize, Deserialize)]
struct Permission {
    device: String,
    policy: String,
    revision: i64,
}

pub(super) fn denied() -> Error {
    Error::new(Code::Denied, "You do not have permission to confirm this email.")
}

fn account(db: &Db, req: &Approval) -> Result<Connection> {
    if !matches!(req.tool.as_str(), "inbox.send" | "mail.send")
        || req.effect != Effect::Send
        || req.facts.connector.as_deref() != Some("mail")
        || req.actor.agent_id().is_none()
        || req.facts.bound.is_none()
        || req.facts.content.is_none()
    {
        return Err(denied());
    }
    let ws = &req.workspace_id;
    if req.tool == "mail.send" {
        return connection::get(db, ws, req.input["connection_id"].as_str().ok_or_else(denied)?);
    }
    let input: SendInput = serde_json::from_value(req.input.clone()).map_err(|_| denied())?;
    let id = if let Some(draft) = &input.draft_id {
        let m = super::message(db, ws, draft)?;
        if m.author != req.actor.to_string()
            || req.state == ApprovalState::Pending && m.delivery != Some(OutboxState::Draft)
        {
            return Err(denied());
        }
        let t = super::thread(db, ws, &m.thread_id)?;
        routing::verify(db, &t, &m)?;
        super::mail_output::Reply::saved(db, &t, &m)?;
        t.connection_id
    } else if let Some(id) = &input.thread_id {
        let t = super::thread(db, ws, id)?;
        super::mail_output::Reply::input(db, Some(&t), &input)?;
        t.connection_id
    } else {
        // For a new conversation the request must name the account, even when only one is connected.
        input.from.map(|f| f.connection_id)
    };
    connection::get(db, ws, &id.ok_or_else(denied)?)
}

fn check_mailbox(row: &Connection, req: &Approval) -> Result<()> {
    let reviewed = if req.tool == "mail.send" {
        req.input["connection_id"] == row.id
            && req.facts.content.as_deref() == Some(email::content(row, &req.input).as_str())
    } else {
        let expected = email::binding(row);
        req.facts.shown.iter().any(|line| {
            !line.written && line.label == "From" && line.digest.as_deref() == Some(expected.as_str())
        })
    };
    if row.connector != "mail"
        || row.state != connection::ConnectionState::Ready
        || !connection::free(row)
        || email::sender(row).is_err()
        || !reviewed
    {
        return Err(denied());
    }
    Ok(())
}

fn still_allowed(ctx: &Ctx, tx: &Tx, req: &Approval, row: &Connection, proof: &Permission) -> Result<()> {
    let policy = policy::get(tx, &proof.policy).map_err(|_| denied())?;
    if !covers(&policy, req, row, &proof.device, tx.now) || revision(tx, &policy)? != proof.revision {
        return Err(denied());
    }
    check_mailbox(row, req)?;
    member(ctx, tx, req, &proof.device)?;
    let requester = ctx.k.ctx(req.actor.clone(), Some(&req.workspace_id));
    if let Some(e) = approval::policy_denial(&requester, tx, &req.tool, &req.facts, &req.agents)? {
        return Err(e);
    }
    Ok(())
}

fn member(ctx: &Ctx, db: &Db, req: &Approval, device: &str) -> Result<()> {
    let ws = &req.workspace_id;
    if !ctx.k.db().member_can_write_in(db, device, ws)? {
        return Err(denied());
    }
    let actor = Actor::Person { device_id: device.into(), role: Role::Member };
    for id in std::iter::once(req.id.as_str()).chain(req.actor.run_id()) {
        if !ctx.k.reader_can_see(db, &actor, id)? {
            return Err(chausar_kernel::people::nothing_here());
        }
    }
    for agent in req.actor.agent_id().into_iter().chain(req.agents.iter().map(String::as_str)) {
        ctx.k.check_agent_access(db, &actor, ws, agent, AgentLevel::Chat)?;
    }
    Ok(())
}

fn covers(p: &Policy, req: &Approval, row: &Connection, device: &str, now: i64) -> bool {
    p.enabled
        && p.origin == "owner"
        && p.workspace_id == req.workspace_id
        && p.rule == Rule::Allow
        && p.limits.expires_at.is_none_or(|at| at > now)
        && p.limits == (Limits { expires_at: p.limits.expires_at, ..Default::default() })
        && p.scope
            == (Scope {
                tools: vec![CONFIRM.into()],
                effects: vec![Effect::Send],
                connectors: vec!["mail".into()],
                object_ids: p.scope.object_ids.clone(),
                ..Default::default()
            })
        && p.scope.object_ids.len() == 3
        && p.scope.object_ids.contains(&row.id)
        && p.scope.object_ids.iter().any(|id| id == device)
        && row
            .account
            .as_ref()
            .and_then(|a| a.email.as_ref())
            .is_some_and(|address| p.scope.object_ids.contains(address))
}

fn revision(db: &Db, p: &Policy) -> Result<i64> {
    let rev: Option<i64> = db.query_row(
        "SELECT max(seq) FROM events WHERE workspace_id=? AND topic='policies' AND entity_id=?",
        params![p.workspace_id, p.id],
        |r| r.get(0),
    )?;
    rev.ok_or_else(denied)
}

fn grant(ctx: &Ctx, db: &Db, req: &Approval) -> Result<Permission> {
    let Actor::Person { device_id, role: Role::Member } = &ctx.actor else { return Err(denied()) };
    ctx.here(Some(&req.workspace_id), "request", &req.id)?;
    member(ctx, db, req, device_id)?;
    let row = account(db, req)?;
    check_mailbox(&row, req)?;
    let now = ctx.k.now();
    let p = if req.state == ApprovalState::Pending && req.expires_at > now {
        policy::list(db, &req.workspace_id)?
            .into_iter()
            .find(|p| covers(p, req, &row, device_id, now))
            .ok_or_else(denied)?
    } else {
        let proof = permission(db, &req.workspace_id, &req.id)?.ok_or_else(denied)?;
        let p = policy::get(db, &proof.policy).map_err(|_| denied())?;
        if proof.device != *device_id
            || !covers(&p, req, &row, device_id, now)
            || revision(db, &p)? != proof.revision
        {
            return Err(denied());
        }
        p
    };
    Ok(Permission { device: device_id.clone(), revision: revision(db, &p)?, policy: p.id })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("approvals.mail_confirmation", "Check who can confirm an email").ui_only(),
        |ctx: Ctx, i: ById| async move {
            let _ = ctx.workspace()?;
            ctx.read(|db| {
                let a = match approval::get(db, &i.id) {
                    Ok(a) => a,
                    Err(e) if e.code == Code::NotFound => return Ok(None),
                    Err(e) => return Err(e),
                };
                Ok(grant(&ctx, db, &a).is_ok().then_some(a))
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Send, CONFIRM, "Confirm this email").ui_only().for_team(),
        |ctx: Ctx, i: ConfirmMail| async move {
            let _ = ctx.workspace()?;
            approval::answer_once(
                &ctx,
                i.id,
                i.seen,
                |db, req| {
                    if req.state != ApprovalState::Pending {
                        return Err(denied());
                    }
                    grant(&ctx, db, req).map(|_| ())
                },
                |tx, req| {
                    let permission = grant(&ctx, tx, req)?;
                    tx.emit(NewEvent::new(
                        &req.workspace_id,
                        "approvals",
                        MEMBER_MAIL_CONFIRMED,
                        &req.id,
                        serde_json::to_value(permission)?,
                    ))?;
                    Ok(())
                },
            )
            .await
        },
    );
}

fn permission(db: &Db, ws: &str, id: &str) -> Result<Option<Permission>> {
    let data: Option<String> = db
        .query_row(
            "SELECT data FROM events WHERE workspace_id=? AND topic='approvals' AND kind=? AND entity_id=?",
            params![ws, MEMBER_MAIL_CONFIRMED, id],
            |r| r.get(0),
        )
        .optional()?;
    data.map(|data| Ok(serde_json::from_str(&data)?)).transpose()
}

pub(super) fn delivery(
    ctx: &Ctx,
    tx: &Tx,
    t: &Thread,
    m: &Message,
    selected: Option<&Connection>,
) -> Result<Option<String>> {
    let saved = m.meta["member_mail_approval"].as_str();
    let Some(id) = saved.or_else(|| ctx.approval()) else { return Ok(None) };
    let Some(proof) = permission(tx, &t.workspace_id, id)? else {
        return if saved.is_some() { Err(denied()) } else { Ok(None) };
    };
    let req = approval::get(tx, id)?;
    let row = connection::get(tx, &t.workspace_id, t.connection_id.as_deref().ok_or_else(denied)?)?;
    if req.workspace_id != t.workspace_id
        || req.tool != "inbox.send"
        || req.effect != Effect::Send
        || t.channel != "mail"
        || req.input["draft_id"].as_str().is_some_and(|draft| draft != m.id)
        || selected.is_some_and(|picked| email::binding(picked) != email::binding(&row))
    {
        return Err(denied());
    }
    still_allowed(ctx, tx, &req, &row, &proof)?;
    Ok(Some(id.into()))
}

pub(crate) fn direct_delivery(ctx: &Ctx, selected: &Connection) -> Result<()> {
    let Some(id) = ctx.approval() else { return Ok(()) };
    let ws = ctx.workspace()?;
    ctx.write(|tx| {
        let Some(proof) = permission(tx, ws, id)? else { return Ok(()) };
        let req = approval::get(tx, id)?;
        let row = connection::get(tx, ws, &selected.id)?;
        if req.workspace_id != ws
            || req.tool != "mail.send"
            || email::binding(&row) != email::binding(selected)
        {
            return Err(denied());
        }
        still_allowed(ctx, tx, &req, &row, &proof)
    })
}
