//! A continuation always refers to the original saved result, never to another page.
//! Offsets count Unicode scalar values in the displayed source, before outside marks.
use super::{KEPT, SHOWN, Toolbox, as_text, profile_allows, scope};
use crate::mark::untrusted;
use crate::run::{self, call_history};
use crate::{only, redact};
use chausar_kernel::{Error, Result};
use regex::Regex;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::sync::LazyLock;

const RESULT_BYTES: usize = 1_000_000;
const ATTEMPT_BYTES: usize = 4_000_000;
const PAGE_BYTES: usize = 4_096;

// A literal backslash consumes its partner. Starting the search on the wrong
// half of a pair would turn a literal "\\u1234" into a Unicode escape.
fn boundary(text: &str, chars: usize) -> usize {
    static ESCAPE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?s)\\(?:u[Dd][89AaBb][[:xdigit:]]{2}\\u[Dd][C-Fc-f][[:xdigit:]]{2}|u[[:xdigit:]]{4}|.)")
            .expect("JSON escape")
    });
    let Some((end, _)) = text.char_indices().nth(chars) else { return text.len() };
    let mut start = text.floor_char_boundary(end.saturating_sub(11));
    let bytes = text.as_bytes();
    let mut run = start;
    while run > 0 && bytes[run - 1] == b'\\' {
        run -= 1;
    }
    start -= (start - run) % 2;
    let window = &text[start..text.ceil_char_boundary((end + 11).min(text.len()))];
    for escape in ESCAPE.find_iter(window) {
        if start + escape.start() < end && start + escape.end() > end {
            return start + escape.start();
        }
    }
    end
}

// A serialized receipt that no longer fits cannot back a cursor. Keep
// only its visible prefix, without wrapping a broken JSON fragment in JSON.
pub(super) fn preview(value: &Value) -> String {
    let text = as_text(&redact::value(value));
    json!(&text[..boundary(&text, SHOWN)]).to_string()
}

fn bad_position() -> Error {
    Error::invalid(
        "That position is not valid. Use the previous page’s next_offset or omit offset and limit to start again.",
    )
}

fn page(name: &str, text: &str, offset: usize, limit: usize) -> Result<Value> {
    let total = text.chars().count();
    if offset >= total {
        return Err(bad_position());
    }
    let start = boundary(text, offset);
    if text[..start].chars().count() != offset {
        return Err(bad_position());
    }
    let tail = &text[start..];
    let encode = |count| {
        let part = &tail[..boundary(tail, count)];
        let next = offset + part.chars().count();
        json!({
            "text": untrusted(name, part), "offset": offset, "total": total,
            "next_offset": (next < total).then_some(next)
        })
    };
    // Include the mark, escaping and cursor in the wire budget. Try the final
    // page first, since null can be shorter than the numeric next offset.
    let mut high = limit.clamp(1, PAGE_BYTES).min(total - offset);
    let full = encode(high);
    if full["next_offset"] == offset {
        return Err(bad_position());
    }
    if full.to_string().len() <= PAGE_BYTES {
        return Ok(full);
    }
    let mut low = 0;
    while high - low > 1 {
        let mid = low + (high - low) / 2;
        if encode(mid).to_string().len() <= PAGE_BYTES {
            low = mid;
        } else {
            high = mid;
        }
    }
    Ok(encode(low))
}

fn projection(value: &Value) -> Option<(String, usize)> {
    let raw = as_text(value);
    if raw.len() > RESULT_BYTES {
        return None;
    }
    let safe = as_text(&redact::value(value));
    let bytes = raw.len().max(safe.len());
    if bytes > RESULT_BYTES {
        return None;
    }
    let shortened = raw.chars().count() > SHOWN && safe.chars().count() > SHOWN;
    let charge = if shortened { bytes } else { 0 };
    Some((safe, charge))
}

// Reconstruct the allocation in completion order, including simultaneous calls.
// The receipt stays intact for replay. Reading a page or restarting the engine
// cannot spend the same allocation twice or displace an earlier reference.
fn admitted(db: &Connection, run: &str, turn: u32, id: &str, bytes: usize) -> Result<bool> {
    if bytes == 0 {
        return Ok(true);
    }
    let mut attempts = db.prepare_cached(
        "SELECT c.id FROM run_calls c
         LEFT JOIN transitions t ON t.entity_id=c.id AND t.machine='tool call' AND t.to_state='done'
         WHERE c.run_id=?1 AND c.turn=?2 AND c.state='done' AND c.output IS NOT NULL
           AND c.name NOT IN ('runs.calls','runs.output')
         ORDER BY t.id, c.rowid",
    )?;
    let mut saved = db.prepare_cached("SELECT output FROM run_calls WHERE id=?")?;
    let mut remaining = ATTEMPT_BYTES;
    for previous in attempts.query_map(params![run, turn], |r| r.get::<_, String>(0))? {
        let previous = previous?;
        if previous == id {
            return Ok(bytes <= remaining);
        }
        let raw: String = saved.query_row([previous], |r| r.get(0))?;
        if raw.len() <= KEPT
            && let Ok(value) = serde_json::from_str(&raw)
            && as_text(&value).chars().count() > SHOWN
            && let Some((_, charge)) = projection(&value)
            && charge <= remaining
        {
            remaining -= charge;
            if bytes > remaining {
                return Ok(false);
            }
        }
    }
    Ok(false)
}

fn retained(db: &Connection, run: &str, id: &str) -> Result<Option<(String, String)>> {
    let snapshot = db.unchecked_transaction()?;
    let reader = run::get(&snapshot, run)?;
    let Some((name, source, turn, raw)) = snapshot
        .query_row(
            "SELECT c.name,c.run_id,c.turn,c.output FROM run_calls c JOIN runs r ON r.id=c.run_id
             WHERE c.id=?1 AND c.workspace_id=r.workspace_id AND r.workspace_id=?2
               AND r.conversation_id=?3 AND r.agent_id=?4 AND c.state='done' AND c.output IS NOT NULL",
            params![id, reader.workspace_id, reader.conversation_id, reader.agent_id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, u32>(2)?,
                    r.get::<_, String>(3)?,
                ))
            },
        )
        .optional()?
    else {
        return Ok(None);
    };
    if raw.len() > KEPT
        || matches!(name.as_str(), super::FOLLOW_UPS | crate::agent::profile_proposal::OP)
        || !only::within(reader.tools.as_deref(), "runs.output")
        || !only::within(reader.tools.as_deref(), &name)
        || !profile_allows(&scope::saved_tools(&snapshot, &reader.agent_id, &reader.workspace_id)?, &name)
        || !call_history::may_page(&snapshot, &source, run, &name)?
    {
        return Ok(None);
    }
    let Ok(value) = serde_json::from_str(&raw) else { return Ok(None) };
    let Some((text, bytes)) = projection(&value) else { return Ok(None) };
    Ok(admitted(&snapshot, &source, turn, id, bytes)?.then_some((name, text)))
}

/// A session can still refer to a previous turn in this agent's conversation.
pub fn output(c: &Connection, run: &str, id: &str, offset: usize, limit: usize) -> Result<Value> {
    let (name, text) = retained(c, run, id)?.ok_or_else(|| Error::not_found("tool result", id))?;
    page(&name, &text, offset, limit)
}

impl Toolbox {
    pub(super) fn shortened(&self, id: &str, name: &str, value: &Value, outside: bool) -> Result<Value> {
        let text = as_text(&redact::value(value));
        let total = text.chars().count();
        let first = &text[..boundary(&text, SHOWN)];
        let shown = first.chars().count();
        let body = if outside { untrusted(name, first) } else { first.to_owned() };
        if shown == total {
            return Ok(json!(body));
        }
        let hint = if id.is_empty() {
            String::new()
        } else if self.check_tool("runs.output").is_ok()
            && self
                .ctx
                .read(|db| retained(db, &self.run_id, id))?
                .is_some_and(|(tool, saved)| tool == name && saved == text)
        {
            format!(" Read on with runs.output {{\"call_id\": \"{id}\", \"offset\": {shown}}}.")
        } else {
            " The rest is unavailable. Do not repeat the call.".into()
        };
        Ok(json!(format!("{body}\n\n[Showing {shown} of {total} characters.{hint}]")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(page: &Value) -> &str {
        page["text"]
            .as_str()
            .unwrap()
            .strip_prefix("<outside source=\"test\">\n")
            .unwrap()
            .strip_suffix("\n</outside>")
            .unwrap()
    }

    #[test]
    fn characters_and_complete_escapes_survive_every_cut() {
        let head = "🧪नमस्ते";
        let at = head.chars().count();
        for unit in [r#"\""#, r"\\", r"\n", r"\u00e4", r"\uD83d\uDe00", "\\🧪"] {
            let source = format!("{head}{unit}tail");
            for inside in 1..unit.chars().count() {
                let first = page("test", &source, 0, at + inside).unwrap();
                assert_eq!(body(&first), head);
                assert_eq!(first["next_offset"], at);
                assert!(page("test", &source, at + inside, 100).is_err());
                assert!(page("test", &source, at, inside).is_err());
            }
            let rest = page("test", &source, at, 100).unwrap();
            assert_eq!(body(&rest), format!("{unit}tail"));
            assert!(rest["next_offset"].is_null());
            assert!(page("test", &source, source.chars().count(), 1).is_err());
            assert!(page("test", &source, usize::MAX, 1).is_err());
        }
    }

    #[test]
    fn literal_backslashes_do_not_start_unicode_escapes() {
        let text = format!("{}u1234{}u1234", "\\".repeat(20), "\\".repeat(21));
        for at in [18, 20, 21, 45] {
            assert_eq!(boundary(&text, at), at);
        }
        assert_eq!(boundary(&text, 19), 18);
        assert_eq!(boundary(&text, 48), 45);
        // The lookback can begin at a non-ASCII character after a slash.
        assert_eq!(boundary("\\🧪1234567end", 9), 12);
    }

    #[test]
    fn wire_budget_includes_marks_and_reescaping() {
        let unit = r#"\uD834\uDd1E\"\\\n"#;
        let text = format!("🧪{unit}\t\0").repeat(2500);
        let mut rebuilt = String::new();
        let mut offset = 0;
        loop {
            let p = page("test", &text, offset, usize::MAX).unwrap();
            assert!(p.to_string().len() <= PAGE_BYTES);
            assert_eq!(p["offset"], offset);
            assert_eq!(p["total"], text.chars().count());
            assert!(!body(&p).is_empty());
            rebuilt.push_str(body(&p));
            let Some(next) = p["next_offset"].as_u64() else { break };
            offset = next as usize;
            assert_eq!(offset, rebuilt.chars().count());
        }
        assert_eq!(rebuilt, text);
        let marked = page("test", &"</outside>".repeat(500), 0, 16_000).unwrap();
        assert!(marked.to_string().len() <= PAGE_BYTES);
        assert!(!body(&marked).contains("</outside>"));
    }

    #[test]
    fn an_oversized_receipt_keeps_only_the_visible_prefix() {
        let head = "z".repeat(SHOWN - 1);
        let value = json!(format!("{head}\\n{}", "\0".repeat(350_000)));
        assert!(value.to_string().len() > KEPT);
        let saved: String = serde_json::from_str(&preview(&value)).unwrap();
        assert_eq!(saved, head);
        assert!(page("test", &saved, SHOWN - 1, 100).is_err());
    }

    #[test]
    fn retention_charges_utf8_and_redaction_growth_only_for_shortened_results() {
        assert_eq!(projection(&json!("x".repeat(SHOWN))).unwrap().1, 0);
        assert_eq!(projection(&json!("🧪".repeat(250_000))).unwrap().1, RESULT_BYTES);
        assert!(projection(&json!("🧪".repeat(250_001))).is_none());
        let expanded = json!(format!("{} password=z", "x".repeat(RESULT_BYTES - 11)));
        assert!(projection(&expanded).is_none());
        let private = json!({"password":"fictional example", "note":"y".repeat(20_000)});
        let (safe, charge) = projection(&private).unwrap();
        assert!(!safe.contains("fictional example"));
        assert_eq!(charge, as_text(&private).len());
    }
}
