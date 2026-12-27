//! The questions the owner was asked about somebody who is forgotten.

use super::{Who, scrub_table_with};
use crate::Result;
use crate::approval::{ApprovalEvent, ApprovalMachine};
use crate::db::Tx;
use rusqlite::params;
use serde_json::Value;

/// Takes them out of every stored question. What a question was about is read back as `Facts`, so
/// its shape stays, or neither it nor the list it stands in could be opened again: the stamp of
/// their own record goes whole, and the other fields stay without them.
///
/// A question that still waits is withdrawn. What it asked can no longer be shown as it was, so no
/// yes to it could be held to anything, and whoever asked goes on or ends instead of waiting.
pub(super) fn clear(tx: &Tx, ws: &str, who: &Who) -> Result<usize> {
    let (mut facts, mut waiting): (Vec<(String, String)>, Vec<String>) = (vec![], vec![]);
    {
        let mut q = tx.prepare(
            "SELECT id, facts, state='pending', title || ' ' || summary || ' ' || input || ' ' || because FROM approvals WHERE workspace_id=?",
        )?;
        let mut rows = q.query([ws])?;
        while let Some(r) = rows.next()? {
            let (id, stored, pending, rest): (String, String, bool, String) =
                (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?);
            let named = who.is_in(&stored);
            if pending && (named || who.is_in(&rest)) {
                waiting.push(id.clone());
            }
            if named {
                let mut v: Value = serde_json::from_str(&stored)?;
                if let Some(stamps) = v.get_mut("stamps").and_then(Value::as_array_mut) {
                    stamps.retain(|s| !s["id"].as_str().is_some_and(|i| who.is(i)));
                }
                who.data(&mut v);
                facts.push((id, v.to_string()));
            }
        }
    }
    for (id, v) in &facts {
        tx.execute("UPDATE approvals SET facts=? WHERE id=?", params![v, id])?;
    }
    let why = "The person this was about has been forgotten, so nothing was done.";
    for id in &waiting {
        tx.execute("UPDATE approvals SET answer_note=? WHERE id=?", params![why, id])?;
        tx.advance::<ApprovalMachine>(id, ApprovalEvent::Withdraw, Some(why))?;
        tx.wake_jobs(&format!("approval:{id}"))?;
    }
    let rest = ["title", "summary", "input", "because", "answer_note", "result"];
    Ok(facts.len().max(scrub_table_with(tx, "approvals", "id", &rest, Some(ws), who)?))
}
