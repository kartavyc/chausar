//! A runtime reports observations. Only the host that opened a wait can bind
//! one to a step, and only once, within this writer's run and turn.

use super::{Writer, updated};
use crate::types::{Part, ToolState};
use chausar_kernel::{Result, Tx, enum_str};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Bindings {
    started: HashMap<String, [u8; 32]>,
    receipts: Vec<Receipt>,
}

struct Receipt {
    key: [u8; 32],
    wait: String,
    answer: Value,
}

impl Bindings {
    pub(super) fn started(&mut self, item: &str, key: &str) {
        self.started.insert(item.to_owned(), Sha256::digest(key).into());
    }

    fn take(&mut self, item: &str, output: &Value) -> Option<Receipt> {
        let key = self.started.remove(item)?;
        if self.receipts.is_empty() || output.get("isError") == Some(&Value::Bool(true)) {
            return None;
        }
        // MCP and Claude already unpack their text blocks. Some adapters
        // preserve structuredContent or the Codex dynamic-tool envelope.
        let answer = output.get("structuredContent").unwrap_or(output);
        let decoded;
        let answer = if let Some([block]) = answer.as_array().map(Vec::as_slice)
            && block["type"] == "inputText"
        {
            decoded = serde_json::from_str::<Value>(block["text"].as_str()?).ok()?;
            &decoded
        } else {
            answer
        };
        let at = self.receipts.iter().position(|r| r.key == key && &r.answer == answer)?;
        Some(self.receipts.remove(at))
    }
}

impl Writer {
    pub(crate) fn wait_for(&self, key: &str, wait: String, answer: &Value) {
        self.lock().tool_waits.receipts.push(Receipt {
            key: Sha256::digest(key).into(),
            wait,
            answer: answer.clone(),
        });
    }

    pub(in crate::run) fn finish_step(&self, item: &str, ok: bool, output: &Value) -> Result<()> {
        let mut inner = self.lock();
        let Some(mut part) = inner.slots.get(item).map(|s| s.part.clone()) else {
            return Ok(());
        };
        let Part::Tool { state, output: saved, .. } = &mut part else { return Ok(()) };
        if *state != ToolState::Running {
            return Ok(());
        }
        let binding = inner.tool_waits.take(item, output);
        if ok && let Some(receipt) = binding {
            // Keep the binding even if a long explanation would have been
            // truncated. The adjacent card has the authoritative details.
            *state = ToolState::Waiting;
            let mut report = json!({"wait_id":receipt.wait, "status":receipt.answer["status"]});
            for key in ["approval_id", "connector", "completed"] {
                if let Some(value) = receipt.answer.get(key) {
                    report[key] = value.clone();
                }
            }
            *saved = Some(crate::redact::value(&report));
        } else {
            *state = if ok { ToolState::Done } else { ToolState::Failed };
            // A provider can repeat the draft under any call id. Only the exact
            // host wait above is attributable once it has private arguments.
            *saved =
                (!self.has_private_reply()).then(|| crate::run::turn::short(&crate::redact::value(output)));
        }
        self.put(&mut inner, item, part)
    }
}

fn current(db: &Connection, run: &str, wait: &str) -> Result<ToolState> {
    let row: Option<(String, String, Option<String>)> = db.query_row(
        "SELECT w.kind,w.state,a.state FROM run_waits w
         LEFT JOIN approvals a ON w.kind='approval' AND a.id=substr(w.key,10) AND a.workspace_id=w.workspace_id
         JOIN runs r ON r.id=w.run_id AND r.workspace_id=w.workspace_id
         WHERE w.id=? AND w.run_id=? AND w.kind IN ('approval','connection')
         AND (w.state<>'open' OR r.state IN ('working','waiting','blocked'))",
        params![wait,run], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)),
    ).optional()?;
    Ok(match row.as_ref().map(|(kind, state, a)| (kind.as_str(), state.as_str(), a.as_deref())) {
        Some((_, "dropped", _)) => ToolState::Interrupted,
        Some(("approval", _, Some("done"))) => ToolState::Done,
        Some(("approval", "open", Some("pending" | "approved"))) | Some(("connection", "open", _)) => {
            ToolState::Waiting
        }
        // Connecting does not prove the original failed call succeeded.
        Some(("connection", "met", _)) | Some(("approval", _, Some("failed" | "declined"))) => {
            ToolState::Failed
        }
        _ => ToolState::Interrupted,
    })
}

/// Check while saving and signaling as the answer can beat ToolEnded. On read,
/// older versions' unbound observations must never ask the owner to act.
pub(crate) fn refresh_wait(db: &Connection, run: &str, part: &mut Part) -> Result<()> {
    if let Part::Tool { state, output, .. } = part
        && *state == ToolState::Waiting
    {
        let output = output.as_ref().unwrap_or(&Value::Null);
        *state = match output["wait_id"].as_str() {
            Some(id) => current(db, run, id)?,
            None if matches!(
                output["status"].as_str(),
                Some("waiting_for_owner" | "waiting_for_connection")
            ) =>
            {
                ToolState::Interrupted
            }
            None => ToolState::Done,
        };
    }
    Ok(())
}

/// Update every segment that shared this exact wait. A subsequent request for
/// the same connector has a different id even in the very same turn.
pub(crate) fn settled_wait(tx: &Tx, run: &str, wait: &str) -> Result<()> {
    let state = current(tx, run, wait)?;
    let mut q = tx.prepare_cached(
        "UPDATE message_parts SET body=json_set(body,'$.state',?1)
         WHERE message_id IN (SELECT id FROM messages WHERE run_id=?2)
         AND body->>'$.type'='tool' AND body->>'$.state'='waiting'
         AND body->>'$.output.wait_id'=?3 RETURNING message_id",
    )?;
    let ids = q
        .query_map(params![enum_str(&state)?, run, wait], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<std::collections::BTreeSet<_>>>()?;
    for id in ids {
        updated(tx, &id)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_matching_call_can_consume_a_host_wait_once() {
        let mut bindings = Bindings::default();
        let answer = json!({"status":"waiting_for_connection","connector":"notes"});
        for echo in [
            answer.clone(),
            json!({"structuredContent":answer}),
            json!([{"type":"inputText","text":answer.to_string()}]),
        ] {
            bindings.receipts.push(Receipt {
                key: Sha256::digest("fixture.needs\n{}").into(),
                wait: "wait_notes".into(),
                answer: answer.clone(),
            });
            bindings.started("wrong", "fixture.page\n{}");
            assert!(bindings.take("wrong", &echo).is_none());
            bindings.started("changed", "fixture.needs\n{\"account\":2}");
            assert!(bindings.take("changed", &echo).is_none());
            for quoted in [
                json!(answer.to_string()),
                json!({"content":answer}),
                json!({"outside":answer}),
                json!({"isError":true,"structuredContent":answer}),
            ] {
                bindings.started("quoted", "fixture.needs\n{}");
                assert!(bindings.take("quoted", &quoted).is_none());
            }
            bindings.started("right", "fixture.needs\n{}");
            assert_eq!(bindings.take("right", &echo).unwrap().wait, "wait_notes");
            bindings.started("copy", "fixture.needs\n{}");
            assert!(bindings.take("copy", &echo).is_none());
        }
    }
}
