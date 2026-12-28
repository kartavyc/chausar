//! A destination is an offer to review a finished reply, never permission to send.
//! The owner submits one occurrence. Inbox owns routing, quiet hours and the receipt.
use super::{Routine, RoutineAction, RoutineSave, RoutineState, get};
use crate::engine::store::{self, Mode, Source};
use crate::machines::RunState;
use chausar_kernel::check_in::RoutineThreads;
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{ById, Code, Ctx, Effect, Error, HOUR, Op, Result, Setup, base, hold};
use chausar_server::transfer::instance::InstanceAgents;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

/// A linked app other than Telegram, named in the saved destination so that agreeing to one app
/// never stands for another.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RoutineReplyApp {
    Slack,
    Whatsapp,
}

/// The saved destination. The name and the absent `app` are kept from when Telegram was the only
/// one, so routines saved then read and hash exactly as they did.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RoutineTelegram {
    /// Left out for Telegram.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<RoutineReplyApp>,
    pub thread_id: String,
    /// Inbox's fingerprint of the workspace, conversation, recipient and sending account.
    pub route: String,
}

#[derive(Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
struct RoutineReplyTarget {
    destination: RoutineTelegram,
    connection_id: String,
    account_id: String,
    handle: Option<String>,
    recipient: String,
    name: Option<String>,
}

fn owner(ctx: &Ctx) -> Result<()> {
    if !ctx.is_host_owner() || ctx.is_local_script() || ctx.approval().is_some() {
        return Err(Error::new(Code::Denied, "Only the owner can do this directly."));
    }
    Ok(())
}

fn unavailable() -> Error {
    Error::conflict("Check the linked messaging account and choose an open direct conversation again.")
}

fn withheld() -> Error {
    Error::conflict("This run has no final reply available to share.")
}

fn unknown() -> Error {
    Error::new(Code::Uncertain, "Check delivery in Inbox before trying again.")
}

fn active(ctx: &Ctx, db: &Connection) -> Result<()> {
    let ws = ctx.workspace()?;
    if hold::is_held(db, ws)? || base::workspace(db, ws)?.state != base::WorkspaceState::Active {
        return Err(Error::new(Code::NotAllowedNow, "Open an active workspace to share a reply."));
    }
    Ok(())
}

/// The app a one-to-one chat belongs to, judged from the address that will really be written to.
/// Groups, Slack channels and threads, and apps Inbox cannot send through are never offered.
fn direct(channel: &str, address: &str) -> Option<Option<RoutineReplyApp>> {
    let all = |s: &str, ok: fn(&u8) -> bool| !s.is_empty() && s.bytes().all(|b| ok(&b));
    match channel {
        "telegram" if address.parse::<i64>().is_ok_and(|n| n > 0) => Some(None),
        "slack"
            if address
                .strip_prefix('D')
                .is_some_and(|s| all(s, |b| b.is_ascii_uppercase() || b.is_ascii_digit())) =>
        {
            Some(Some(RoutineReplyApp::Slack))
        }
        "whatsapp" if address.strip_prefix('+').is_some_and(|s| all(s, u8::is_ascii_digit)) => {
            Some(Some(RoutineReplyApp::Whatsapp))
        }
        _ => None,
    }
}

// Keep contact details out of routine bodies, run inputs and history.
// Also returns when they last wrote, which changes too often to be part of a reviewed target.
async fn target(ctx: &Ctx, id: &str) -> Result<(RoutineReplyTarget, i64)> {
    owner(ctx)?;
    ctx.read(|db| active(ctx, db))?;
    let ws = ctx.workspace()?;
    let view = ctx.call("inbox.thread", json!({"id":id})).await?;
    let t = &view["thread"];
    let person = &view["person"];
    let recipient = view["reply_to"].as_str().ok_or_else(unavailable)?;
    let channel = t["channel"].as_str().ok_or_else(unavailable)?;
    let app = direct(channel, recipient).ok_or_else(unavailable)?;
    let last_inbound = t["last_inbound_at"].as_i64().ok_or_else(unavailable)?;
    if t["workspace_id"] != ws
        || t["id"] != id
        || t["group_chat"] != false
        || !matches!(t["state"].as_str(), Some("open" | "waiting"))
        || t["external_thread"] != recipient
        || !person["id"].is_string()
        || person["id"] != t["person_id"]
        || !person["opted_out_at"].is_null()
        || person["asked_forgotten"] != false
    {
        return Err(unavailable());
    }
    if view["messages"].as_array().is_some_and(|messages| {
        messages.iter().any(|m| matches!(m["delivery"].as_str(), Some("uncertain" | "sending")))
    }) {
        return Err(unknown());
    }
    let connection_id = t["connection_id"].as_str().ok_or_else(unavailable)?;
    let row = ctx.call("connections.get", json!({"id":connection_id})).await?;
    if row["workspace_id"] != ws
        || row["id"] != connection_id
        || row["connector"] != channel
        || row["state"] != "ready"
        || row["orphaned"] != false
        || !row["belongs_to"].is_null()
    {
        return Err(unavailable());
    }
    let account = &row["account"];
    let account_id = account["id"].as_str().filter(|s| !s.is_empty()).ok_or_else(unavailable)?;
    let route = view["route"].as_str().filter(|s| !s.is_empty()).ok_or_else(unavailable)?;
    let target = RoutineReplyTarget {
        destination: RoutineTelegram { app, thread_id: id.into(), route: route.into() },
        connection_id: connection_id.into(),
        account_id: account_id.into(),
        handle: account["handle"].as_str().map(String::from),
        recipient: recipient.into(),
        name: person["name"].as_str().map(String::from),
    };
    Ok((target, last_inbound))
}

pub(super) fn authorise(ctx: &Ctx, db: &Connection, i: &RoutineSave) -> Result<()> {
    let old = i.id.as_deref().map(|id| get(db, ctx.workspace()?, id)).transpose()?;
    if i.body.telegram_reply.is_none() && old.as_ref().is_none_or(|r| r.body.telegram_reply.is_none()) {
        return Ok(());
    }
    owner(ctx)?;
    if !crate::hands::package(i.origin.as_deref()).is_empty() || old.is_some() && i.expected.is_none() {
        return Err(super::changed());
    }
    if let Some(r) = old {
        r.check_revision(i.expected.as_deref())?;
    }
    Ok(())
}

fn eligible(body: &super::RoutineBody) -> bool {
    matches!(body.action, RoutineAction::Agent { conversation_id: None, .. })
        && body.event_watch().is_none()
        && body.file_watch().is_none()
}

pub(super) async fn validate(ctx: &Ctx, i: &RoutineSave, hands: &[crate::hands::Hand]) -> Result<()> {
    let Some(saved) = &i.body.telegram_reply else { return Ok(()) };
    if !hands.is_empty() || !eligible(&i.body) {
        return Err(Error::invalid("Choose a scheduled agent outside a chat to share a final reply."));
    }
    if target(ctx, &saved.thread_id).await?.0.destination != *saved {
        return Err(unavailable());
    }
    Ok(())
}

#[derive(Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
struct RoutineReplyRequest {
    run_id: String,
    expected: String,
}

#[derive(Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
struct RoutineReplyReview {
    request: RoutineReplyRequest,
    target: RoutineReplyTarget,
    text: String,
}

#[derive(Serialize, JsonSchema)]
struct RoutineReplyDelivery {
    state: String,
    message_id: String,
}

fn current(ctx: &Ctx, db: &Connection, i: &RoutineReplyRequest) -> Result<(Routine, store::Run, String)> {
    active(ctx, db)?;
    let ws = ctx.workspace()?;
    let run = store::run(db, &i.run_id)?;
    if run.workspace_id != ws
        || run.workflow_id.is_some()
        || run.root_run_id != run.id
        || run.mode != Mode::Live
        || run.state != RunState::Done
        || run.error.is_some()
        || !matches!(run.cause.source, Source::Schedule | Source::Manual)
        || !run.hands.is_empty()
    {
        return Err(withheld());
    }
    let r = get(db, ws, run.routine_id.as_deref().ok_or_else(withheld)?)?;
    r.check_revision(Some(&i.expected))?;
    let offered = db
        .prepare_cached(
            "SELECT 1 FROM routine_log WHERE run_id=? AND routine_id=? AND outcome='done'
         AND provenance->>'$.reply_hash'=?",
        )?
        .exists(params![run.id, r.id, r.hash])?;
    let threads = ctx.k.ext::<RoutineThreads>().ok_or_else(withheld)?;
    if matches!(r.state, RoutineState::Paused | RoutineState::Removed)
        || !eligible(&r.body)
        || r.body.telegram_reply.is_none()
        || !r.hands.is_empty()
        || !offered
        || (threads.private_input)(db, ws, &run.id)?.is_some()
    {
        return Err(withheld());
    }
    let chat = (threads.find)(db, ws, &run.id)?.ok_or_else(withheld)?;
    Ok((r, run, chat))
}

async fn review(ctx: &Ctx, request: RoutineReplyRequest) -> Result<RoutineReplyReview> {
    owner(ctx)?;
    let (r, run, chat) = ctx.read(|db| current(ctx, db, &request))?;
    let saved = r.body.telegram_reply.ok_or_else(withheld)?;
    let out = run.output.as_ref().ok_or_else(withheld)?;
    let agent_run = out["run_id"].as_str().ok_or_else(withheld)?;
    let agent = ctx.call("runs.get", json!({"id":agent_run})).await?;
    let actor = &agent["actor"];
    // Never fall back to a transcript, tool output, partial report or history preview.
    let final_text = if run.input.get("routine_hash").is_some() {
        agent["data"]["report"].as_str()
    } else {
        agent["result"].as_str()
    };
    let text = super::watch::report(&run).ok_or_else(withheld)?;
    if agent["id"] != agent_run
        || agent["workspace_id"] != run.workspace_id
        || agent["conversation_id"] != chat
        || agent["state"] != "done"
        || agent["kind"] != "ask"
        || actor["kind"] != "workflow"
        || actor["workflow_id"] != r.id
        || actor["run_id"] != run.id
        || actor["step"] != "work"
        || !agent["data"]["routine_outcome"].is_null()
        || !agent["error"].is_null()
        || final_text != Some(text)
        || !shareable(ctx, text)
    {
        return Err(withheld());
    }
    let (target, last_inbound) = target(ctx, &saved.thread_id).await?;
    if target.destination != saved {
        return Err(unavailable());
    }
    // Inbox enforces this again as it sends. Saying so here keeps a draft from being left behind.
    if saved.app == Some(RoutineReplyApp::Whatsapp) && ctx.k.now() - last_inbound >= 24 * HOUR {
        return Err(Error::new(
            Code::NotAllowedNow,
            "WhatsApp only allows a free message within 24 hours of their last message.",
        ));
    }
    // Slack reads <...> as links and mentions, so it would not show the words the owner agreed to.
    if saved.app == Some(RoutineReplyApp::Slack) && text.split('<').skip(1).any(|part| part.contains('>')) {
        return Err(Error::conflict(
            "Slack would show part of this reply differently from what you reviewed.",
        )
        .recovery("Copy it from History and check it before sending."));
    }
    Ok(RoutineReplyReview { request, target, text: text.trim().into() })
}

fn shareable(ctx: &Ctx, text: &str) -> bool {
    let s = text.trim();
    !s.is_empty()
        && s.chars().count() <= 4096
        && !s.eq_ignore_ascii_case("NO_RESPONSE")
        && !s.eq_ignore_ascii_case("[SILENT]")
        && !s.eq_ignore_ascii_case("[[no-update]]")
        && !s.trim_end_matches('.').eq_ignore_ascii_case("Nothing new")
        && !s.contains("[redacted]")
        && !chausar_kernel::shown::secret_field(s)
        && !["पासवर्ड", "ओटीपी", "सत्यापन कोड"].into_iter().any(|word| s.contains(word))
        && ctx.k.ext::<InstanceAgents>().is_some_and(|agents| (agents.safe)(s))
}

async fn send(ctx: Ctx, i: RoutineReplyReview) -> Result<RoutineReplyDelivery> {
    let previous = &i.request;
    let checked = review(&ctx, previous.clone()).await?;
    if i != checked {
        return Err(super::changed());
    }
    // Recheck under the Inbox writer lock, including after a slow preflight.
    let seen = checked.request;
    let caller = ctx.clone();
    let ctx = ctx.with_write_check(move |db| current(&caller, db, &seen).map(|_| ()));
    let t = checked.target;
    let result = ctx
        .call(
            "inbox.send",
            json!({
                "thread_id": t.destination.thread_id, "route": t.destination.route,
                "from": {"connection_id":t.connection_id, "account_id":t.account_id},
                "text":checked.text, "key":format!("routine-reply:{}", previous.run_id)
            }),
        )
        .await?;
    let state = result["state"]
        .as_str()
        .filter(|s| matches!(*s, "sent" | "delivered" | "read" | "queued"))
        .ok_or_else(unknown)?;
    let message_id = result["message"]["id"].as_str().ok_or_else(unknown)?;
    Ok(RoutineReplyDelivery { state: state.into(), message_id: message_id.into() })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("routines.reply_target", "Check a reply destination").ui_only().owner_only(),
        |c: Ctx, i: ById| async move { target(&c, &i.id).await.map(|(target, _)| target) },
    );
    s.ops.add(
        Op::read("routines.review_reply", "Review a final routine reply").ui_only().owner_only(),
        |c: Ctx, i: RoutineReplyRequest| async move { review(&c, i).await },
    );
    s.ops.add(
        Op::new(Effect::Send, "routines.send_reply", "Send one reviewed routine reply")
            .ui_only()
            .owner_only(),
        send,
    );
}
