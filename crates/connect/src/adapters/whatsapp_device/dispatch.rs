//! The selected chat is checked again when the owner sends a reviewed reply.
//! Only an opt-out is filed by this check. Ordinary history stays on the bridge.
use super::{Bridge, inbox};
use crate::{connection::Connection, connector::Inbound, inbox::ingest, inbox::rules};
use chausar_kernel::{
    Code, Ctx, Error, Ms, Result, SECOND,
    rusqlite::{Connection as Db, params},
};
use serde_json::Value;
use std::collections::HashSet;

pub(crate) fn stopped() -> Error {
    Error::new(Code::Denied, "They asked not to be contacted. Nothing was sent.")
        .recovery("Leave this contact alone unless they give you fresh permission.")
}

fn unchecked() -> Error {
    Error::unavailable("Could not verify the latest WhatsApp messages. Nothing was sent.")
        .recovery("Check the chat on your phone and refresh it from Connections before reviewing again.")
}

pub(crate) struct History {
    pub(crate) stop: Option<Inbound>,
    messages: Vec<(Inbound, bool)>,
    complete: bool,
}

impl History {
    pub(crate) async fn read(
        ctx: &Ctx,
        bridge: &Bridge,
        phone: &str,
        chat: &str,
        anchor_at: Ms,
    ) -> Result<Self> {
        // Include the whole second of the approved incoming message. An unimported
        // STOP or a reply from the phone can share that timestamp.
        let page = bridge
            .messages(anchor_at / SECOND, &chat.replace('@', "%40"), true)
            .await
            .map_err(|_| unchecked())?;
        let rows = page.as_array().ok_or_else(unchecked)?;
        let now = ctx.k.now();
        // A full page provides no evidence that more rows were not cut off.
        let mut out = Self { stop: None, messages: vec![], complete: rows.len() < inbox::MESSAGE_LIMIT };
        let mut seen = HashSet::new();
        for m in rows.iter().take(inbox::MESSAGE_LIMIT) {
            let Some(at) = m["timestamp"].as_i64().and_then(|s| s.checked_mul(SECOND)) else {
                out.complete = false;
                continue;
            };
            if at < anchor_at {
                continue;
            }
            let Some(item) = checked_message(m, phone, chat, at, now) else {
                out.complete = false;
                continue;
            };
            // A stop takes precedence, including on a partly unreadable or saturated page.
            if !item.ours && rules::is_opt_out(&item.text) {
                out.stop = Some(item);
                break;
            }
            // Media that we cannot match to our own confirmed send leaves the
            // history incomplete. Never download it to try to resolve that.
            let media = m["hasMedia"] != false || !m["media"].is_null();
            if media && !(item.ours && m["hasMedia"] == true) {
                out.complete = false;
                continue;
            }
            out.complete &= seen.insert(item.external_id.clone());
            out.messages.push((item, media));
        }
        Ok(out)
    }

    pub(crate) fn unchanged(&self, db: &Db, row: &Connection, thread: &str, anchor: &str) -> Result<()> {
        if !self.complete || !self.messages.iter().any(|(m, _)| !m.ours && m.external_id == anchor) {
            return Err(unchecked());
        }
        let source = ingest::source(row);
        let mut q = db.prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM inbox_seen s JOIN inbox_messages m ON m.id=s.message_id
             WHERE s.workspace_id=? AND s.source=? AND s.external_id=? AND m.thread_id=?
             AND m.direction=? AND (
                (?6 AND m.author='owner' AND json_array_length(m.attachments)=1 AND m.text=?7)
                OR (NOT ?6 AND m.sent_at=?8 AND (m.direction='out' OR m.text=?7))
             ))",
        )?;
        for (m, media) in &self.messages {
            let direction = if m.ours { "out" } else { "in" };
            let known: bool = q.query_row(
                params![row.workspace_id, source, m.external_id, thread, direction, media, m.text, m.sent_at],
                |r| r.get(0),
            )?;
            if !known {
                let error = if m.ours {
                    Error::conflict(
                        "A reply from your linked WhatsApp account is already in this chat. Nothing was sent.",
                    )
                } else {
                    Error::conflict("This WhatsApp chat has new or changed messages. Nothing was sent.")
                };
                return Err(error.recovery(
                    "Check the chat on your phone and refresh it from Connections before reviewing again.",
                ));
            }
        }
        Ok(())
    }
}

fn checked_message(m: &Value, phone: &str, chat: &str, at: Ms, now: Ms) -> Option<Inbound> {
    let ours = m["fromMe"].as_bool()?;
    let mid = m["id"].as_str().filter(|s| inbox::valid_id(s))?;
    let same_chat = if ours {
        m["from"] == phone && m["to"] == chat
    } else {
        m["from"] == chat && (m["to"].is_null() || m["to"] == phone)
    };
    if !same_chat
        || at > now
        || (!m["chatId"].is_null() && m["chatId"] != chat)
        || !m["participant"].is_null()
        || (!m["isGroup"].is_null() && m["isGroup"] != false)
    {
        return None;
    }
    let body = m["body"].as_str().filter(|s| !s.trim().is_empty() && s.len() <= 65536)?;
    inbox::text_message(m, phone, chat, ours, mid, body, at)
}
