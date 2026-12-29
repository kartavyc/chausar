//! Only an actual, successful write can offer a file in a chat reply.
//! The host receipt identifies a private draft or an explicit workspace save.
//! Closing a run and making its deliverables visible commit together.

use super::{Run, RunKind};
use crate::{agent, message, only, types::Part};
use chausar_files::{model::File, store::sendable_revision};
use chausar_kernel::{Actor, Result, Role, Tx};
use rusqlite::{OptionalExtension, params};
use std::collections::HashSet;

const MAX_FILES: usize = 20;
pub(super) const DELIVERY_WARNING: &str =
    "Some files could not be attached. Check the latest versions in Files before using them.";

fn permits(tx: &Tx, run: &Run) -> Result<bool> {
    if !crate::access::run_is_allowed(tx, run)?
        || crate::access::limited(tx, &run.workspace_id, &crate::access::of_run(tx, &run.id)?)?
    {
        return Ok(false);
    }
    let device = match &run.actor {
        Actor::Owner => None,
        Actor::Person { device_id, role: Role::Member }
            if tx.member_can_write(device_id, &run.workspace_id)? =>
        {
            Some(device_id)
        }
        _ => return Ok(false),
    };
    // A channel bridge, scheduled task or delegated turn is never a request
    // from a human in this direct conversation.
    let human: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM run_inputs i
            JOIN messages m ON m.id=i.ref
            JOIN conversations c ON c.id=m.conversation_id
            WHERE i.run_id=?1 AND i.kind='message' AND i.turn IS NOT NULL AND m.edited_at IS NULL
            AND i.id=(SELECT id FROM run_inputs WHERE run_id=?1 AND kind='message' ORDER BY id DESC LIMIT 1)
            AND c.id=?2 AND c.workspace_id=?3 AND c.kind='direct' AND c.state='open'
            AND m.workspace_id=?3 AND m.state='complete'
            AND ((?4 IS NULL AND m.sender='owner') OR (m.sender='person' AND m.device_id=?4)))",
        params![run.id, run.conversation_id, run.workspace_id, device],
        |r| r.get(0),
    )?;
    if !human {
        return Ok(false);
    }
    let a = agent::in_workspace(tx, &run.workspace_id, &run.agent_id)?;
    Ok(a.state == agent::AgentState::Active
        && !a.hidden
        && ["files.write", "files.read"].iter().all(|name| {
            only::within(run.tools.as_deref(), name)
                && (a.profile.tools.is_empty()
                    || a.profile.tools.iter().any(|pattern| only::fits(pattern, name)))
        }))
}

/// A request can precede an approval wait. Only the release query decides
/// which receipts actually authorize a file in the final reply.
pub(super) fn requested(tx: &Tx, run: &str) -> Result<bool> {
    Ok(tx
        .prepare_cached(
            "SELECT 1 FROM run_calls a JOIN runs r ON r.id=a.run_id
         WHERE r.id=? AND r.kind='chat' AND r.parent_run_id IS NULL AND r.task_id IS NULL
         AND a.name='files.write' AND json_valid(a.input) AND json_type(a.input,'$.attach_to_reply')='true'",
        )?
        .exists([run])?)
}

pub(super) fn release(tx: &Tx, run: &Run) -> Result<()> {
    if tx
        .prepare_cached("SELECT 1 FROM messages WHERE run_id=? AND turn=? AND state='writing'")?
        .exists(params![run.id, run.turn])?
    {
        release_files(tx, run)?;
        super::write::settle(tx, &run.id, Some(run.turn), message::MessageEvent::Finish, None)?;
    }
    chausar_files::store::reply::discard(tx, &run.id)
}

fn release_files(tx: &Tx, run: &Run) -> Result<()> {
    if run.kind != RunKind::Chat
        || run.parent_run_id.is_some()
        || run.task_id.is_some()
        || run.result.as_deref().is_none_or(|text| text.trim().is_empty())
    {
        return Ok(());
    }
    // Never load a file body from a tool input. Keep the query bounded even
    // when the same file was revised many times in one turn.
    let continued = chausar_files::store::reply::continued(tx, &run.id, run.turn)?;
    let mut stmt = tx.prepare_cached(
        "SELECT output, created_at, id FROM run_calls WHERE run_id=?1 AND workspace_id=?2
          AND ((turn=?3 AND approval_id IS NULL) OR id IN (SELECT value FROM json_each(?4)))
          AND name='files.write' AND state='done' AND NOT replay AND output IS NOT NULL
          AND json_valid(input) AND json_type(input,'$.attach_to_reply')='true'
          ORDER BY rowid DESC LIMIT 80",
    )?;
    let rows = stmt
        .query_map(params![run.id, run.workspace_id, run.turn, serde_json::to_string(&continued)?], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?))
        })?;
    let requested: Vec<(File, i64, String)> = rows
        .filter_map(|row| match row {
            Ok((text, at, call)) => serde_json::from_str(&text).ok().map(|f| Ok((f, at, call))),
            Err(e) => Some(Err(e)),
        })
        .collect::<rusqlite::Result<_>>()?;
    // A lost receipt cannot authorize delivery. Make the omission visible
    // even if another file was successfully attached in the same reply.
    let mut skipped = tx
        .prepare_cached(
            "SELECT 1 FROM run_calls WHERE run_id=? AND workspace_id=? AND turn=?
         AND name='files.write' AND (state='lost' OR (state='done' AND output IS NULL))
         AND json_valid(input) AND json_type(input,'$.attach_to_reply')='true'",
        )?
        .exists(params![run.id, run.workspace_id, run.turn])?;
    if requested.is_empty() && !skipped {
        return Ok(());
    }
    let id: Option<String> = tx
        .query_row(
            "SELECT id FROM messages WHERE run_id=?1 AND workspace_id=?2 AND conversation_id=?3
         AND turn=?4 AND sender='agent' AND agent_id=?5 AND state='writing'
         AND edited_at IS NULL
         AND seq=(SELECT max(seq) FROM messages WHERE run_id=?1 AND turn=?4 AND sender='agent')
         AND seq>(SELECT max(m.seq) FROM run_inputs i JOIN messages m ON m.id=i.ref
                  WHERE i.run_id=?1 AND i.kind='message' AND i.turn IS NOT NULL)",
            params![run.id, run.workspace_id, run.conversation_id, run.turn, run.agent_id],
            |r| r.get(0),
        )
        .optional()?;
    let Some(id) = id else { return Ok(()) };
    let existing = message::parts(tx, &id)?;
    if !existing.iter().any(|p| matches!(p, Part::Text { text } if !text.trim().is_empty())) {
        return Ok(());
    }
    if !permits(tx, run)? {
        message::append(tx, &id, None, &Part::note(DELIVERY_WARNING))?;
        return Ok(());
    }
    let autonomy = agent::autonomy(tx, &run.agent_id, &run.id)?;
    let mut seen: HashSet<String> = existing
        .into_iter()
        .filter_map(|p| match p {
            Part::File { file_id, .. } => Some(file_id),
            _ => None,
        })
        .collect();
    let mut parts = Vec::new();
    for (f, at, call) in requested {
        if seen.contains(&f.id) {
            continue;
        }
        if seen.len() >= MAX_FILES {
            skipped = true;
            break;
        }
        // Repeating a no-op write to an older file is not authorship of it.
        if f.updated_at < at || f.workspace_id != run.workspace_id
            || f.by != format!("agent:{}", run.agent_id)
            || f.draft
            || f.withheld.is_some()
            || !f.missing.is_empty()
            || f.path.split('/').any(|s| s.starts_with('.'))
            || f.name.chars().any(|c|c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'|'\u{061c}'|'\u{200e}'|'\u{200f}'))
            || !match chausar_files::store::reply::publish(tx, &run.id, run.turn, &run.conversation_id, &call, &f, autonomy)? {
                Some(saved) => saved,
                None => sendable_revision(tx, &run.workspace_id, &f.id, f.version, &f.sha256, &f.path, &f.name)
                    .unwrap_or(false),
            }
        {
            skipped=true;
            continue;
        }
        seen.insert(f.id.clone());
        parts.push(Part::File {
            excluded_at: None,
            file_id: f.id,
            version: Some(f.version),
            sha256: Some(f.sha256),
            name: f.name,
            mime: f.mime,
            size: f.size,
        });
    }
    for part in parts.iter().rev() {
        message::append(tx, &id, None, part)?;
    }
    if skipped {
        message::append(tx, &id, None, &Part::note(DELIVERY_WARNING))?;
    }
    Ok(())
}
