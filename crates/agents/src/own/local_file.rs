//! A question in a paired member's direct chat. Only its original author can supply bytes.
//! The ordinary run input records the decision. The selected text exists only in memory until
//! that exact run takes it once. It never enters Files, the transcript or a retry.
use super::{Told, question, told};
use crate::agent::{self, AgentState};
use crate::conversation::{self, Conversation, ConversationKind, ConversationState};
use crate::run::live::{self, Live};
use crate::run::waits::{self, WaitEvent, WaitKind, WaitMachine, kind};
use crate::run::{Run, RunKind};
use crate::types::{Part, Sender};
use crate::{access, mark, message, redact};
use chausar_kernel::op::Registry;
use chausar_kernel::{
    Actor, Code, Ctx, DONE, Error, Kernel, MINUTE, Ms, NewEvent, Op, Result, Role, Tx, base, hold, new_id,
};
use chausar_providers::runtime::Input;
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use std::sync::Mutex;

const LIFETIME: Ms = 10 * MINUTE;
const MAX_BYTES: usize = 200_000;
const EXPIRED: &str = "This local file request expired.";
const SUBMITTED: &str = "Local file submitted once.";
const DECLINED: &str = "Local file request declined.";

pub(crate) fn is_request(id: &str) -> bool {
    id.starts_with("lfr_")
}

fn requesting_device(run: &Run) -> Option<&str> {
    match &run.actor {
        Actor::Person { device_id, role: Role::Member }
            if run.kind == RunKind::Chat && run.parent_run_id.is_none() && run.task_id.is_none() =>
        {
            Some(device_id)
        }
        _ => None,
    }
}

fn recipient(db: &Connection, run: &Run, since: Ms) -> Result<Option<(Conversation, String)>> {
    let Some(device) = requesting_device(run) else { return Ok(None) };
    let ws = &run.workspace_id;
    let chat = conversation::in_workspace(db, ws, &run.conversation_id)?;
    if chat.kind != ConversationKind::Direct
        || chat.state != ConversationState::Open
        || chat.agent_ids.len() != 1
        || chat.agent_ids.first() != Some(&run.agent_id)
        || base::workspace(db, ws)?.state != base::WorkspaceState::Active
        || hold::is_held(db, ws)?
    {
        return Ok(None);
    }
    let a = agent::in_workspace(db, ws, &run.agent_id)?;
    if a.hidden || a.state != AgentState::Active {
        return Ok(None);
    }
    // The first input was a real message from this member. A newer message or edit supersedes it.
    let current = db
        .prepare_cached(
            "SELECT 1 FROM run_inputs i JOIN messages m ON m.id=i.ref
         WHERE i.run_id=?1 AND i.kind='message' AND i.turn=1 AND m.workspace_id=?2
         AND m.conversation_id=?3 AND m.sender='person' AND m.device_id=?4 AND m.state='complete'
         AND (m.edited_at IS NULL OR m.edited_at<=?5) AND NOT EXISTS (
           SELECT 1 FROM messages newer WHERE newer.conversation_id=m.conversation_id
           AND newer.sender IN ('owner','person') AND newer.seq>m.seq)",
        )?
        .exists(params![run.id, ws, chat.id, device, since])?;
    Ok(current.then_some((chat, a.name)))
}

fn filename(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 240
        && name == name.trim()
        && !matches!(name, "." | "..")
        && !name.contains(['/', '\\', ':'])
        && !name
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
}

pub(super) fn ask(c: &Ctx, run: &Run, reason: &str, name: String) -> Result<Told> {
    if !filename(&name) {
        return Err(Error::invalid("Request one file by its name, including the extension if it has one."));
    }
    let Some(device) = requesting_device(run).filter(|_| run.turn == 1) else {
        return Err(unavailable());
    };
    let id = new_id("lfr");
    let part = Part::Question {
        id: id.clone(),
        text: crate::types::brief(&redact::text(reason), 500),
        options: vec![],
        multiple: false,
        answer: None,
        answered_by: None,
        gone: None,
    };
    let writer = c.k.ext::<Live>().and_then(|l| l.writer(&run.id)).ok_or_else(unavailable)?;
    // Check the conversation and origin before allocating a reply slot, then again under the write lock.
    if c.read(|db| recipient(db, run, c.k.now()))?.is_none() {
        return Err(unavailable());
    }
    writer.question(c, &id, &part, |tx| {
        if recipient(tx, run, tx.now)?.is_none()
            || !tx.member_can_write(device, &run.workspace_id)?
            || !access::run_is_allowed(tx, run)?
            || tx
                .prepare_cached("SELECT 1 FROM run_waits WHERE run_id=? AND key GLOB 'question:lfr_*'")?
                .exists([&run.id])?
        {
            return Err(unavailable());
        }
        waits::on(tx, run, WaitKind::Owner, &format!("question:{id}"), &name, Some(tx.now + LIFETIME))?;
        tx.emit(NewEvent::new(
            &run.workspace_id,
            "messages",
            "question",
            &id,
            json!({ "conversation_id": run.conversation_id, "run_id": run.id, "agent_id": run.agent_id }),
        ))?;
        Ok(())
    })?;
    Ok(told("Local file requested. End your turn and wait for the person's decision."))
}

fn unavailable() -> Error {
    Error::new(
        Code::NotAllowedNow,
        "Ask for one local file in the first reply to a paired member's direct message.",
    )
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Request {
    id: String,
    conversation_id: String,
    message_id: String,
}

#[derive(Serialize, JsonSchema)]
struct Review {
    file_name: String,
    agent: String,
    conversation: String,
    reason: String,
    expires_at: Ms,
    remaining_ms: Ms,
    max_bytes: usize,
}

fn review(db: &Connection, c: &Ctx, i: &Request, now: Ms) -> Result<(question::Question, Review)> {
    let ws = c.workspace()?;
    let missing = || Error::not_found("question", &i.id);
    if !is_request(&i.id) {
        return Err(missing());
    }
    let Actor::Person { device_id, role: Role::Member } = &c.actor else { return Err(missing()) };
    if c.protected_device() != Some(device_id.as_str()) {
        return Err(missing());
    }
    let q = question::open(db, ws, &i.id)?;
    if q.message != i.message_id
        || q.child.conversation_id != i.conversation_id
        || requesting_device(&q.child) != Some(device_id.as_str())
    {
        return Err(missing());
    }
    let (file_name, created_at, expires_at): (String, Ms, Ms) =
        db.query_row("SELECT title,created_at,until FROM run_waits WHERE id=?", [&q.wait], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?;
    if now >= expires_at {
        return Err(Error::new(Code::NotAllowedNow, EXPIRED));
    }
    let (chat, agent) = recipient(db, &q.child, created_at)?.ok_or_else(stale)?;
    let Part::Question { text, .. } = &q.part else { return Err(missing()) };
    let info = Review {
        file_name,
        agent,
        conversation: chat.title,
        reason: text.clone(),
        expires_at,
        remaining_ms: expires_at - now,
        max_bytes: MAX_BYTES,
    };
    Ok((q, info))
}

fn stale() -> Error {
    Error::new(Code::NotAllowedNow, "This local file request is no longer open.")
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Selected {
    name: String,
    /// Exact UTF-8 bytes encoded as hex so the paired-device record filter treats them as opaque data.
    #[schemars(length(max = 400000))]
    bytes_hex: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Answer {
    request: Request,
    /// Omit to decline the request.
    file: Option<Selected>,
}

impl Selected {
    fn text(self, expected: &str) -> Result<String> {
        if self.name != expected {
            return Err(Error::invalid("Choose the file named in the request."));
        }
        let invalid = || Error::invalid("Choose a UTF-8 text file up to 200 KB.");
        if self.bytes_hex.len() > MAX_BYTES * 2 {
            return Err(invalid());
        }
        let text =
            String::from_utf8(hex::decode(self.bytes_hex).map_err(|_| invalid())?).map_err(|_| invalid())?;
        if text.chars().any(|c| c.is_control() && !matches!(c, '\t' | '\n' | '\r'))
            || !chausar_files::mime::is_text(&chausar_files::mime::sniff(expected, text.as_bytes()))
        {
            return Err(invalid());
        }
        Ok(text)
    }
}

struct Pending {
    run: String,
    name: String,
    text: String,
    provider: String,
    expires_at: Ms,
}

#[derive(Default)]
pub(super) struct PendingFiles(Mutex<HashMap<String, Pending>>);

fn answer(c: &Ctx, i: Answer) -> Result<()> {
    let ws = c.workspace()?;
    let pending = c.k.ext::<PendingFiles>().ok_or_else(stale)?;
    let mut pending = pending.0.lock().unwrap_or_else(|e| e.into_inner());
    pending.retain(|_, file| file.expires_at > c.k.now());
    let key = format!("question:{}", i.request.id);
    let (q, file) = c.write(|tx| {
        let (mut q, info) = review(tx, c, &i.request, tx.now)?;
        let Some(device) = requesting_device(&q.child) else { return Err(stale()) };
        if !tx.member_can_write(device, ws)?
            || !access::run_is_allowed(tx, &q.child)?
            || c.cancel.is_cancelled()
        {
            return Err(stale());
        }
        let file = if let Some(file) = i.file {
            if pending.len() >= 32 {
                return Err(Error::new(
                    Code::NotAllowedNow,
                    "Other local file shares are waiting. Try again shortly.",
                ));
            }
            Some(Pending {
                run: q.child.id.clone(),
                text: file.text(&info.file_name)?,
                name: info.file_name,
                provider: message::get(tx, &q.message)?
                    .provenance
                    .and_then(|p| p.provider)
                    .ok_or_else(stale)?,
                expires_at: info.expires_at,
            })
        } else {
            None
        };
        let result = if file.is_some() { SUBMITTED } else { DECLINED };
        let Part::Question { answer, answered_by, .. } = &mut q.part else { return Err(stale()) };
        *answer = Some(result.into());
        *answered_by = Some(Sender::of(&c.actor));
        message::set_part(tx, &q.message, q.index, &q.part)?;
        message::index(tx, &q.message)?;
        tx.advance::<WaitMachine>(&q.wait, WaitEvent::Meet, None)?;
        waits::tell(
            tx,
            &q.child.id,
            if file.is_some() { kind::LOCAL_FILE } else { kind::NEWS },
            Some(&key),
            result,
        )?;
        tx.emit(NewEvent::new(
            ws,
            "messages",
            "updated",
            &q.message,
            json!({ "conversation_id": q.child.conversation_id }),
        ))?;
        Ok((q, file))
    })?;
    if let Some(file) = file {
        pending.insert(i.request.id, file);
    }
    drop(pending);
    live::signal_part(&c.k, ws, &q.child.conversation_id, &q.message, q.index, &q.part);
    Ok(())
}

pub(crate) fn expire(tx: &Tx, run: &str, key: &str) -> Result<()> {
    question::close_with(tx, run, key, EXPIRED)
}

pub(crate) fn purge_expired(k: &Kernel) {
    if let Some(pending) = k.ext::<PendingFiles>() {
        pending.0.lock().unwrap_or_else(|e| e.into_inner()).retain(|_, file| file.expires_at > k.now());
    }
}

/// Take the attachment after the turn and its inputs were committed. Recovery can repeat the news
/// that a file was submitted, but it cannot send the contents again.
pub(crate) fn take(c: &Ctx, run: &Run, key: &str, provider: &str) -> Option<Input> {
    let id = key.strip_prefix("question:")?;
    let pending = c.k.ext::<PendingFiles>()?;
    let file = {
        let mut files = pending.0.lock().unwrap_or_else(|e| e.into_inner());
        if files.get(id)?.run != run.id {
            return None;
        }
        files.remove(id)?
    };
    if c.k.now() >= file.expires_at || file.provider != provider || c.cancel.is_cancelled() {
        return None;
    }
    let device = requesting_device(run)?;
    let current =
        c.k.db()
            .write(|tx| {
                Ok(crate::run::holds(tx, &run.id, run.turn)?
                    && tx.member_can_write(device, &run.workspace_id)?
                    && access::run_is_allowed(tx, run)?
                    && recipient(tx, run, file.expires_at - LIFETIME)?.is_some())
            })
            .ok()?;
    current
        .then(|| Input::Text { text: mark::untrusted(&format!("attached file {}", file.name), &file.text) })
}

pub(super) fn register(o: &mut Registry) {
    o.add(
        Op::read("messages.local_file_request", "Review a local file request").ui_only(),
        |c: Ctx, i: Request| async move { c.read(|db| review(db, &c, &i, c.k.now()).map(|(_, info)| info)) },
    );
    o.add(
        Op::write("messages.answer_local_file", "Answer a local file request").ui_only().for_team(),
        |c: Ctx, i: Answer| async move {
            answer(&c, i)?;
            Ok(DONE)
        },
    );
}
