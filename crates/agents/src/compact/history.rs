use crate::types::{Part, Sender, plain};
use crate::{agent, context::tokens, forget, message};
use chausar_kernel::Result;
use rusqlite::Connection;

const MESSAGE_LIMIT: usize = 2_000;

pub(super) struct PendingMessage {
    pub(super) seq: i64,
    pub(super) text: String,
    pub(super) tokens: usize,
    pub(super) reply: bool,
}

pub(super) struct PendingHistory {
    pub(super) mark: i64,
    pub(super) upto: i64,
    pub(super) messages: Vec<PendingMessage>,
    pub(super) complete: bool,
}

impl PendingHistory {
    pub(super) fn tokens(&self) -> usize {
        self.messages.iter().map(|m| m.tokens).sum()
    }
}

pub(super) fn unseen_tokens(db: &Connection, conversation: &str, seen: i64) -> Result<u64> {
    // The regular prompt likewise catches up on at most 200 posts.
    Ok(message::range(db, conversation, seen, i64::MAX, 200)?
        .iter()
        .filter(|m| m.sender != Sender::Chausar || crate::heard::is_note(m))
        .map(|m| plain(&m.parts))
        .filter(|text| !text.is_empty())
        .map(|text| tokens(&text) as u64)
        .sum())
}

/// Messages not yet covered by the summary.
pub(super) fn pending(db: &Connection, conversation: &str) -> Result<PendingHistory> {
    // Take the mark before reading: on a pooled reader an edit can commit
    // between this history read and the rest of summary preparation.
    let mark = forget::mark(db)?;
    let upto =
        db.query_row("SELECT summary_upto FROM conversations WHERE id=?", [conversation], |r| r.get(0))?;
    let messages = message::range(db, conversation, upto, i64::MAX, MESSAGE_LIMIT + 1)?;
    // There is a gap before the loaded messages. A summary may not skip it.
    let complete = messages.len() <= MESSAGE_LIMIT;
    let messages = messages
        .into_iter()
        .filter_map(|m| {
            let text = summary_parts(&m.parts);
            if text.is_empty() {
                return None;
            }
            let who = match &m.sender {
                Sender::Owner => "Owner".into(),
                Sender::Agent { agent_id } => agent::get(db, agent_id).map(|a| a.name).unwrap_or_default(),
                Sender::Person { .. } => "Someone who is not the owner".into(),
                Sender::Chausar if matches!(m.parts.as_slice(), [Part::ImportedTurn { .. }]) => {
                    "Imported quotation".into()
                }
                Sender::Chausar => "Chausar".into(),
            };
            // Lines after the first are set in, so nobody can put words in another's mouth.
            let text = format!("{who}: {}", text.replace('\n', "\n  "));
            Some(PendingMessage {
                seq: m.seq,
                tokens: tokens(&text),
                text,
                reply: matches!(m.sender, Sender::Agent { .. }),
            })
        })
        .collect();
    Ok(PendingHistory { mark, upto, messages, complete })
}

fn summary_parts(parts: &[Part]) -> String {
    parts
        .iter()
        .filter_map(|part| match part {
            // A copied passage would outlive the revision check on its pointer.
            // The comment belongs to this message, even if the source is withdrawn.
            Part::MessageQuote { quote } => {
                let comment = quote.comment.trim();
                Some(if comment.is_empty() {
                    "[Quoted passage omitted]".into()
                } else {
                    format!("[Quoted passage omitted]\nComment on the quote: {comment}")
                })
            }
            _ => part.plain(),
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}
