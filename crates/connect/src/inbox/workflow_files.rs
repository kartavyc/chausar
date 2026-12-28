//! Resolve just the original incoming message. Never look up a workspace
//! file, provider address or local path supplied by a sender.
use super::{Direction, Message, ThreadState, ingest, message, routing, slack, thread, voice_note};
use crate::connection::{self, ConnectionState};
use chausar_kernel::inbox_files::{Selection, revision};
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Event, Result};
use serde_json::{Value, json};

fn connected(db: &Connection, ws: &str, e: &Event) -> Result<Option<Message>> {
    let d = &e.data;
    let (Some(id), Some(route), Some(person), Some(from)) =
        (d["message_id"].as_str(), d["reply_route"].as_str(), d["person_id"].as_str(), d["from"].as_str())
    else {
        return Ok(None);
    };
    let t = thread(db, ws, &e.entity_id)?;
    let Some(cid) = t.connection_id.as_deref() else { return Ok(None) };
    let c = connection::get(db, ws, cid)?;
    let m = message(db, ws, id)?;
    if !matches!(t.channel.as_str(), "telegram" | "discord")
        || d["channel"] != t.channel
        || t.channel != c.connector
        || d["connection_id"] != cid
        || c.orphaned
        || c.state != ConnectionState::Ready
        || c.account.as_ref().is_none_or(|a| a.id.is_empty())
        || (t.channel == "discord"
            && !c.config["channels"]
                .as_str()
                .is_some_and(|channels| channels.split(',').any(|ch| ch.trim() == t.external_thread)))
        || t.state != ThreadState::Open
        || d["group"] != t.group_chat
        || (t.group_chat && t.channel == "telegram")
        || (!t.group_chat && t.person_id.as_deref() != Some(person))
        || routing::check(db, &t, Some(route)).is_err()
        || m.thread_id != t.id
        || m.direction != Direction::In
        || m.meta["automatic"] == true
        || m.identity_id.as_deref() != Some(m.author.as_str())
        || d["identity_id"] != m.author
        || !db
            .prepare_cached(
                "SELECT 1 FROM inbox_identities i JOIN inbox_people p ON i.person_id=p.id
             WHERE i.workspace_id=?1 AND p.workspace_id=?1 AND i.id=?2 AND i.channel=?3
             AND i.address=?4 AND p.id=?5 AND p.opted_out_at IS NULL
             AND (p.forgotten_at IS NULL OR p.lifted_at IS NOT NULL)",
            )?
            .exists(params![ws, m.author, t.channel, from, person])?
    {
        return Ok(None);
    }
    if e.actor == "system:inbox.voice_note" {
        let note = &m.meta["voice_note"];
        if !voice_note::allowed(db, &c)?
            || note["account"] != ingest::source(&c)
            || note["state"] != "written_down"
            || note["by"] != "this_computer"
        {
            return Ok(None);
        }
    } else if e.actor != "system:connect.poll" {
        return Ok(None);
    }
    Ok(Some(m))
}

pub(super) fn read(db: &Connection, ws: &str, run: &str, source: &Selection) -> Result<Option<Value>> {
    let e = &source.event;
    let d = &e.data;
    if e.workspace_id.as_deref() != Some(ws)
        || d["thread_id"] != e.entity_id
        || d["has_files"] != true
        || d["opted_out"] != false
        || d["automatic"] != false
    {
        return Ok(None);
    }
    let msg = if d["channel"] == "slack" {
        slack::workflow_message(db, ws, run, e, source.exact_sender)?
    } else {
        connected(db, ws, e)?
    };
    let Some(m) = msg else { return Ok(None) };
    if m.attachments.is_empty()
        || m.attachments.len() > 10
        || m.external_id.is_none()
        || d["external_id"] != json!(m.external_id)
        || revision(e, &json!(m)) != source.revision
    {
        return Ok(None);
    }
    let mut files = Vec::new();
    for (index, a) in m.attachments.iter().enumerate() {
        if a.name.len() > 255 || a.mime.len() > 100 {
            return Ok(None);
        }
        let mut file = json!({"index":index,"name":a.name,"mime":a.mime,"size":a.size});
        if d["channel"] == "slack"
            && a.mime.starts_with("text/")
            && let Some(preview) = m.meta["slack_file_previews"][index].as_str().filter(|v| v.len() <= 4096)
        {
            file["text_preview"] = json!(preview);
        } else if index == 0 && e.actor == "system:inbox.voice_note" {
            // The recording itself is owner-only and stays on this computer.
            file["message_with_transcript"] = json!(m.text);
        }
        files.push(file);
    }
    Ok(Some(json!({"channel":d["channel"],"connection_id":d["connection_id"],
        "thread_id":m.thread_id,"message_id":m.id,"attachments":files})))
}
