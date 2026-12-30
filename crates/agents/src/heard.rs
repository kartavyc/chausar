//! In a spoken conversation the answer is read aloud and the person may speak over it. What they did
//! not hear must not count as said: Chausar posts a note right after the answer that quotes where the
//! reading stopped, so the agent reads it with the person's next words.

use crate::message;
use crate::types::{Part, Sender};
use chausar_kernel::{Ctx, Error, Op, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HeardUpto {
    /// The answer that was read aloud.
    pub id: String,
    /// How much of its text was said aloud, in UTF-16 units, up to the end of the last whole sentence.
    pub upto: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct HeardNote {
    /// The note's message id. None when all of it was heard, so there is nothing to say.
    pub note_id: Option<String>,
}

/// The answer's words as they are read aloud: its text parts, in order.
pub fn spoken_text(parts: &[Part]) -> String {
    parts
        .iter()
        .filter_map(|p| match p {
            Part::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Split at a UTF-16 position, moved back to a character boundary.
fn split_utf16(text: &str, upto: usize) -> (&str, &str) {
    let mut units = 0;
    for (i, ch) in text.char_indices() {
        if units + ch.len_utf16() > upto {
            return text.split_at(i);
        }
        units += ch.len_utf16();
    }
    (text, "")
}

fn quote_end(s: &str, n: usize) -> String {
    let words: String = s.trim().chars().rev().take(n).collect::<Vec<_>>().into_iter().rev().collect();
    if words.chars().count() < s.trim().chars().count() {
        format!("…{}", words.trim_start())
    } else {
        words
    }
}
fn quote_start(s: &str, n: usize) -> String {
    let words: String = s.trim().chars().take(n).collect();
    if words.chars().count() < s.trim().chars().count() { format!("{}…", words.trim_end()) } else { words }
}

/// Whether a message is such a note, so the agent is told it with what was said meanwhile.
pub fn is_note(m: &message::Message) -> bool {
    m.sender == Sender::Chausar
        && m.reply_to.is_some()
        && matches!(m.parts.as_slice(), [Part::Note { text }] if text.starts_with(SPOKE))
}
const SPOKE: &str = "The person spoke ";

/// The note's words. Plain, and the same each time for the same cut.
pub fn words(text: &str, upto: usize) -> Option<String> {
    let (said, rest) = split_utf16(text, upto);
    if rest.trim().is_empty() {
        return None;
    }
    Some(if said.trim().is_empty() {
        format!(
            "The person spoke before any of this answer was read aloud. None of it was said aloud; it begins “{}”.",
            quote_start(rest, 80)
        )
    } else {
        format!(
            "The person spoke while this answer was read aloud. They heard it up to “{}”. The rest was not said aloud, from “{}”.",
            quote_end(said, 80),
            quote_start(rest, 80)
        )
    })
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::write("messages.heard", "Say how much of an answer was heard")
            .describe("After an answer was read aloud and the person spoke over it: note in the conversation how much of it was said aloud, so the agent knows what they heard.")
            .ui_only()
            .for_team(),
        |c: Ctx, i: HeardUpto| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                let m = message::get(tx, &i.id)?;
                if m.workspace_id != ws {
                    return Err(Error::not_found("message", &i.id));
                }
                if !matches!(m.sender, Sender::Agent { .. }) {
                    return Err(Error::invalid("Only an agent's answer is read aloud."));
                }
                let Some(text) = words(&spoken_text(&m.parts), i.upto as usize) else {
                    return Ok(HeardNote { note_id: None });
                };
                let mut note = message::NewMessage::new(&ws, &m.conversation_id, &Sender::Chausar, vec![Part::note(text)]);
                note.reply_to = Some(m.id.clone());
                Ok(HeardNote { note_id: Some(message::insert(tx, note)?) })
            })
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cut_where_reading_stopped() {
        let text = "First we check the invoices. Then we write to Meera Textiles about May.";
        let upto = "First we check the invoices.".encode_utf16().count();
        let w = words(text, upto).expect("a note");
        assert!(w.contains("“First we check the invoices.”"), "{w}");
        assert!(w.contains("from “Then we write to Meera Textiles about May.”"), "{w}");
        assert_eq!(words(text, text.encode_utf16().count()), None);
        assert_eq!(words(text, 10_000), None);
        assert!(words(text, 0).expect("none heard").starts_with("The person spoke before any"));
    }

    /// Chausar's other notes are for the owner to see, and nobody else's words count as one.
    #[test]
    fn only_chausars_note_under_an_answer_is_one() {
        let m = |sender: Sender, reply_to: Option<&str>, text: &str| message::Message {
            id: "msg_2".into(),
            seq: 2,
            workspace_id: "ws_1".into(),
            conversation_id: "cnv_1".into(),
            sender,
            historical_author: None,
            state: message::MessageState::Complete,
            parts: vec![Part::note(text)],
            reply_to: reply_to.map(Into::into),
            run_id: None,
            provenance: None,
            pinned: false,
            reactions: vec![],
            edited_at: None,
            created_at: 0,
            updated_at: 0,
        };
        let text = words("Two things. Both matter.", 0).expect("a note");
        assert!(is_note(&m(Sender::Chausar, Some("msg_1"), &text)));
        assert!(!is_note(&m(Sender::Chausar, None, &text)));
        assert!(!is_note(&m(Sender::Chausar, Some("msg_1"), "It was stopped.")));
        assert!(!is_note(&m(Sender::Agent { agent_id: "agt_1".into() }, Some("msg_1"), &text)));
        assert!(!is_note(&m(Sender::Person { device_id: "dev_1".into() }, Some("msg_1"), &text)));
    }

    #[test]
    fn hindi_and_signs_outside_the_basic_plane_are_cut_whole() {
        let text = "बिल भेज दिया। 👍 अब अगला काम।";
        for n in 0..=text.encode_utf16().count() {
            let (a, b) = split_utf16(text, n);
            assert_eq!(format!("{a}{b}"), text);
        }
    }
}
