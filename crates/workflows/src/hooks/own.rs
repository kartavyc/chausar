//! Telling what a workflow did on GitHub itself from what others did, when GitHub reports both.
//!
//! What a workflow does must not set the same workflow off again. The proof is the receipt of the
//! action, never who did it or what it says: the owner often works from the same account, and their
//! own comment has to count. A comment, review or issue has an ID, which its receipt keeps. A label
//! has none, so a receipt that says a label really changed accounts for one such event, soon after.
//!
//! A matching workflow reference can hold a signed event in line until review.
//! An uncertain receipt alone never discards it.

use crate::trigger::Trigger;
use chausar_kernel::external::{self, Receipt, ReceiptState};
use chausar_kernel::rusqlite::{self, Connection, OptionalExtension, params};
use chausar_kernel::{MINUTE, Ms, Result, Tx};
use serde_json::Value;
use std::time::Duration;

/// GitHub can report an action before it has answered it. It gives up on a delivery after ten
/// seconds, so this is how long one waits for the answer.
pub(super) const PATIENCE: Duration = Duration::from_secs(8);
pub(super) const LOOK: Duration = Duration::from_millis(200);
/// A label event later than this is not taken for the workflow's own.
const SOON: Ms = 10 * MINUTE;

/// A change on GitHub, in the terms of the tools that can make it.
#[derive(Debug, PartialEq)]
pub(super) struct Change {
    pub tools: &'static [&'static str],
    /// owner/name
    pub repo: String,
    pub number: u64,
    pub what: What,
    pub sender: Option<u64>,
    pub commit: Option<String>,
}
#[derive(Debug, PartialEq)]
pub(super) enum What {
    /// Something that GitHub gave an ID.
    New { id: String, url: Option<String> },
    /// A label that was put on or taken off, and the ID of the account that did it.
    Label { name: String, by: String },
}

/// The workflow's own action behind an event.
pub(super) struct Echo {
    /// Set when the receipt accounts for only one event.
    once: Option<String>,
}
impl Echo {
    pub(super) fn settle(self, tx: &Tx, t: &Trigger) -> Result<()> {
        if let Some(key) = self.once {
            tx.execute(
                "INSERT INTO workflow_fires(trigger_id,key,note,at) VALUES(?,?,'own action',?)",
                params![t.id, key, tx.now],
            )?;
        }
        Ok(())
    }
}

/// The confirmed action of this workflow that GitHub is reporting, if it is one.
pub(super) fn find(c: &Tx, t: &Trigger, change: &Change) -> Result<Option<Echo>> {
    for tool in change.tools {
        match &change.what {
            What::New { id, url } => {
                for run in made(c, &t.workspace_id, tool, id, url.as_deref(), change)? {
                    if ours(c, t, &run)? {
                        return Ok(Some(Echo { once: None }));
                    }
                }
            }
            What::Label { name, by } => {
                for r in receipts(c, &t.workspace_id, tool, ReceiptState::Confirmed, c.now - SOON)? {
                    let key = format!("own:{}:{}", r.id, name.to_lowercase());
                    if relabelled(&r, change, name, by) && !used(c, t, &key)? && belongs(c, t, &r)? {
                        return Ok(Some(Echo { once: Some(key) }));
                    }
                }
            }
        }
    }
    Ok(None)
}

/// A new issue can be on a different item from the run that opened it.
/// Queue its event while the original attempt is open. Even the exact body
/// digest can only defer it. Only a confirmed provider ID can discard it.
pub(super) fn pending(tx: &Tx, t: &Trigger, change: &Change, body: &Value) -> Result<Option<(String, u32)>> {
    use sha2::{Digest, Sha256};
    let What::New { .. } = change.what else { return Ok(None) };
    let Some(by) = change.sender else { return Ok(None) };
    let tool = change.tools[0];
    let object = match tool {
        "github.comment" => &body["comment"],
        "github.review" => &body["review"],
        "github.create_issue" => &body["issue"],
        _ => return Ok(None),
    };
    let words = &object["body"];
    if !words.as_str().is_some_and(|s| s.contains("<!-- chausar:")) {
        return Ok(None);
    }
    let digest = hex::encode(Sha256::digest(words.to_string().as_bytes()));
    for state in [ReceiptState::Sending, ReceiptState::Uncertain] {
        for r in receipts(tx, &t.workspace_id, tool, state, 0)? {
            let req = &r.request;
            if req["github"]["body_digest"] == digest
                && req["github"]["account"] == by
                && named(&req["repo"], &change.repo)
                && (tool == "github.create_issue" || req["number"] == change.number)
                && (tool != "github.create_issue" || req["title"] == object["title"])
                && (tool != "github.review"
                    || named(&req["commit"], change.commit.as_deref().unwrap_or_default()))
                && belongs(tx, t, &r)?
            {
                return Ok(Some((r.id, r.attempts)));
            }
        }
    }
    Ok(None)
}

/// Whether this workflow is doing something right now that could be this change, so that its answer
/// will tell.
pub(super) fn leaving(c: &Tx, t: &Trigger, change: &Change) -> Result<bool> {
    for tool in change.tools {
        for r in receipts(c, &t.workspace_id, tool, ReceiptState::Sending, 0)? {
            let asked = &r.request;
            // An issue that is being opened has no number yet.
            let here = asked.get("number").is_none_or(|n| n.as_u64() == Some(change.number));
            let label = match &change.what {
                What::New { .. } => true,
                What::Label { name, .. } => names(&asked["labels"], name) || named(&asked["label"], name),
            };
            if here && label && named(&asked["repo"], &change.repo) && belongs(c, t, &r)? {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn named(v: &Value, name: &str) -> bool {
    v.as_str().is_some_and(|s| s.trim().to_lowercase() == name.trim().to_lowercase())
}
fn names(list: &Value, name: &str) -> bool {
    list.as_array().is_some_and(|all| all.iter().any(|v| named(v, name)))
}

/// The runs behind confirmed actions that made the thing with this ID. An action can still name its
/// repository as it was called before, and then the address in GitHub's answer is the one to compare.
fn made(
    c: &Connection,
    ws: &str,
    tool: &str,
    id: &str,
    url: Option<&str>,
    change: &Change,
) -> Result<Vec<String>> {
    // `connect::tools::action_key` starts every key with the tool, which is what the index is on.
    let mut q = c.prepare_cached(
        "SELECT run_id FROM receipts WHERE coalesce(workspace_id,'')=?1 AND key>=?2||':' AND key<?2||';'
         AND tool=?2 AND state='confirmed' AND run_id IS NOT NULL AND response->>'$.id'=?3
         AND coalesce(request->>'$.number',response->>'$.number')=?6
         AND (response->>'$.url'=?4 OR
              (lower(request->>'$.repo')=lower(?5) AND (?4 IS NULL OR response->>'$.url' IS NULL)))
         AND (request->>'$.github.account' IS NULL OR
              (request->>'$.github.account'=?7 AND response->>'$.url'=?4
               AND (?2<>'github.review' OR lower(request->>'$.commit')=lower(?8))))",
    )?;
    // SQLite represents integers as signed 64-bit values. Never truncate an
    // out-of-range delivery into a different issue or account.
    let Ok(number) = i64::try_from(change.number) else { return Ok(Vec::new()) };
    let Ok(sender) = change.sender.map(i64::try_from).transpose() else { return Ok(Vec::new()) };
    Ok(q.query_map(params![ws, tool, id, url, change.repo, number, sender, change.commit], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}
fn receipts(c: &Connection, ws: &str, tool: &str, state: ReceiptState, since: Ms) -> Result<Vec<Receipt>> {
    let mut q = c.prepare_cached(
        "SELECT id FROM receipts WHERE coalesce(workspace_id,'')=?1 AND key>=?2||':' AND key<?2||';'
         AND tool=?2 AND state=?3 AND run_id IS NOT NULL AND updated_at>=?4 ORDER BY created_at, rowid",
    )?;
    let ids = q
        .query_map(params![ws, tool, state.as_str(), since], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    ids.iter().map(|id| external::get(c, id)).collect()
}

/// Whether this action really put on, or took off, this label here, from this account. One that
/// changed nothing has no event, so the event is someone else's.
fn relabelled(r: &Receipt, change: &Change, name: &str, by: &str) -> bool {
    // Empty when the owner told us that it happened: that does not say what changed.
    let Some(answer) = &r.response else { return false };
    let number = r.request.get("number").unwrap_or(&answer["number"]);
    named(&r.request["repo"], &change.repo)
        && number.as_u64() == Some(change.number)
        && answer["account_id"].as_str() == Some(by)
        && (names(&answer["added"], name) || (answer["removed"] == true && named(&r.request["label"], name)))
}
fn used(c: &Connection, t: &Trigger, key: &str) -> Result<bool> {
    Ok(c.prepare_cached("SELECT 1 FROM workflow_fires WHERE trigger_id=? AND key=?")?
        .exists(params![t.id, key])?)
}

fn belongs(c: &Connection, t: &Trigger, r: &Receipt) -> Result<bool> {
    r.run_id.as_deref().map_or(Ok(false), |run| ours(c, t, run))
}
/// Whether a run is this workflow's, or was started by it: another workflow in one of its steps, an
/// agent it asked, or a helper of that agent.
fn ours(c: &Connection, t: &Trigger, run: &str) -> Result<bool> {
    // The agents module may not be there (`engine/agent_review.rs`).
    let agents =
        c.prepare_cached("SELECT 1 FROM sqlite_schema WHERE type='table' AND name='runs'")?.exists([])?;
    let asked = if agents {
        "UNION SELECT r.parent_run_id FROM line JOIN runs r ON r.id=line.id AND r.workspace_id=?2
          WHERE r.parent_run_id IS NOT NULL
         UNION SELECT r.actor->>'$.run_id' FROM line JOIN runs r ON r.id=line.id AND r.workspace_id=?2
          WHERE r.actor->>'$.run_id' IS NOT NULL"
    } else {
        ""
    };
    let found = c
        .prepare_cached(&format!(
            "WITH RECURSIVE line(id) AS (
               SELECT ?1
               UNION SELECT s.run_id FROM line JOIN workflow_runs w ON w.id=line.id AND w.workspace_id=?2
                JOIN workflow_steps s ON s.id=w.parent_step_id
               {asked}
             ) SELECT 1 FROM line JOIN workflow_runs w ON w.id=line.id
               WHERE w.workspace_id=?2 AND w.workflow_id=?3 LIMIT 1"
        ))?
        .query_row(params![run, t.workspace_id, t.workflow_id], |_| Ok(()))
        .optional()?;
    Ok(found.is_some())
}
