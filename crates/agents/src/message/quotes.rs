//! A quote points into one revision of a message in the same conversation.
//! Keeping the pointer instead of copying the words makes source erasure effective.
use crate::conversation::Conversation;
use crate::mark::untrusted;
use crate::run;
use crate::types::{Part, Sender};
use chausar_kernel::{Actor, Code, Ctx, Error, Ms, Result, Tx};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

const MAX_QUOTES: usize = 10;
const MAX_PASSAGE: usize = 2_000;
const MAX_COMMENT: usize = 500;
pub(crate) const MAX_MESSAGE: usize = 400_000;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MessageQuote {
    pub message_id: String,
    pub revision: Ms,
    pub part: u32,
    /// Half-open UTF-8 byte range in the source text part.
    pub start: u32,
    pub end: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub comment: String,
}

pub(crate) fn validate(c: &Ctx, i: &crate::queue::MessageSend) -> Result<()> {
    if i.quotes.is_empty() {
        return Ok(());
    }
    if !matches!(c.actor, Actor::Owner | Actor::Person { role: chausar_kernel::Role::Member, .. })
        || c.model_request().is_some()
        || c.approval().is_some()
    {
        return Err(Error::new(Code::Denied, "Only a person writing in the chat can quote passages."));
    }
    if i.reply_to.is_some() {
        return Err(Error::invalid("Choose a reply to one message or quote specific passages."));
    }
    if i.request_id.is_none() {
        return Err(Error::invalid("Use a valid channel request ID."));
    }
    if i.quotes.len() > MAX_QUOTES {
        return Err(Error::invalid("Quote up to 10 passages in one message."));
    }
    for q in &i.quotes {
        if q.message_id.is_empty()
            || q.message_id.len() > 128
            || q.start >= q.end
            || q.end - q.start > (MAX_PASSAGE * 4) as u32
        {
            return Err(Error::invalid("Select up to 2,000 characters for each passage."));
        }
        if q.comment.encode_utf16().count() > MAX_COMMENT {
            return Err(Error::invalid("Use up to 500 characters for each quote comment."));
        }
    }
    check_text(&i.text, i.quotes.iter())
}

pub(crate) fn check_text<'a>(text: &str, quotes: impl IntoIterator<Item = &'a MessageQuote>) -> Result<()> {
    let mut size = text.trim().len();
    for q in quotes {
        let bytes = q.comment.trim().len();
        if bytes != 0 {
            size += if size == 0 { bytes } else { bytes + 2 };
        }
    }
    if size > MAX_MESSAGE {
        return Err(Error::invalid("The message and quote comments are too long."));
    }
    Ok(())
}

pub(crate) fn passage(db: &Connection, ws: &str, chat: &str, q: &MessageQuote) -> Result<Option<String>> {
    let source: Option<String> = db
        .prepare_cached(
            "SELECT p.body->>'$.text' FROM messages m JOIN message_parts p ON p.message_id=m.id
             WHERE m.id=?1 AND m.workspace_id=?2 AND m.conversation_id=?3 AND m.updated_at=?4
             AND m.state='complete' AND m.sender IN ('owner','person','agent')
             AND p.idx=?5 AND p.body->>'$.type'='text'
             AND NOT EXISTS(SELECT 1 FROM message_parts h
                 WHERE h.message_id=m.id AND h.body->>'$.type'='team_post')",
        )?
        .query_row(params![q.message_id, ws, chat, q.revision, q.part], |r| r.get(0))
        .optional()?;
    Ok(source
        .as_deref()
        .and_then(|text| text.get(q.start as usize..q.end as usize))
        .filter(|text| !text.trim().is_empty())
        .map(str::to_owned))
}

pub(crate) fn check(db: &Connection, chat: &Conversation, quotes: &[MessageQuote]) -> Result<()> {
    let mut unavailable = Vec::new();
    for (index, q) in quotes.iter().enumerate() {
        match passage(db, &chat.workspace_id, &chat.id, q)? {
            None => unavailable.push(index),
            Some(words) if words.encode_utf16().count() > MAX_PASSAGE => {
                return Err(Error::invalid("Select up to 2,000 characters for each passage."));
            }
            Some(_) => {}
        }
    }
    if unavailable.is_empty() {
        return Ok(());
    }
    Err(Error::conflict("Some quoted passages are no longer available.")
        .recovery("Choose the passages again or remove them. Your comments are still in the draft.")
        .data(json!({ "unavailable_quotes": unavailable })))
}

pub(crate) fn held_without_content(db: &Connection, chat: &Conversation, parts: &[Part]) -> Result<bool> {
    for part in parts {
        match part {
            Part::MessageQuote { quote } => {
                if !quote.comment.trim().is_empty()
                    || passage(db, &chat.workspace_id, &chat.id, quote)?.is_some()
                {
                    return Ok(false);
                }
            }
            _ => return Ok(false),
        }
    }
    Ok(!parts.is_empty())
}

pub(crate) fn references(parts: &[Part]) -> impl Iterator<Item = &MessageQuote> {
    parts.iter().filter_map(|part| match part {
        Part::MessageQuote { quote } => Some(quote),
        _ => None,
    })
}

/// An open turn can see a quote in its request, transcript or provider session.
/// Include the quoting message itself before deletion removes its references.
pub(crate) fn readers(db: &Connection, source: &super::Message) -> Result<Vec<run::Run>> {
    let carries_quote = references(&source.parts).next().is_some()
        || source.reply_to.is_some() && matches!(source.sender, Sender::Owner | Sender::Person { .. });
    run::many(
        db,
        "workspace_id=?1 AND conversation_id=?2 AND state='working' AND turn_open=1
         AND (?4 OR EXISTS (
             SELECT 1 FROM messages m
             WHERE m.workspace_id=?1 AND m.conversation_id=?2 AND m.sender IN ('owner','person')
             AND (m.reply_to=?3 OR EXISTS (
                 SELECT 1 FROM message_parts p WHERE p.message_id=m.id
                 AND p.body->>'$.type'='message_quote' AND p.body->>'$.quote.message_id'=?3
             ))
         ))",
        params![source.workspace_id, source.conversation_id, source.id, carries_quote],
    )
}

/// Fence the readers in the content transaction, before they can publish more.
pub(crate) fn stop_readers(tx: &Tx, runs: Vec<run::Run>) -> Result<()> {
    let why = "This work was stopped.";
    for r in &runs {
        // Close the checkpoint without allowing the old writer to flush buffered words.
        run::write::close_broken(tx, &r.id, why)?;
    }
    run::flow::stop_all(tx, runs, why, false)?;
    Ok(())
}

pub(crate) fn removed_from_queue() -> Error {
    Error::conflict("The queued passages are no longer available.")
        .recovery("Add text to send this message, or take it back and choose new passages.")
}

pub(crate) fn for_model(db: &Connection, m: &super::Message, q: &MessageQuote) -> Option<String> {
    let mut blocks = Vec::new();
    if let Ok(Some(words)) = passage(db, &m.workspace_id, &m.conversation_id, q)
        && words.encode_utf16().count() <= MAX_PASSAGE
    {
        blocks.push(untrusted("quoted passage", &words));
    }
    if !q.comment.is_empty() {
        blocks.push(untrusted("comment on a quoted passage", &q.comment));
    }
    (!blocks.is_empty()).then(|| blocks.join("\n\n"))
}
