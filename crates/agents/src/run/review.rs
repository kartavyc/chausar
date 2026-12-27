//! A local caution on an existing answer, never a verdict or a second turn.
//! Calculated when a person reads a run or its notice so edits, deletion and
//! revoked access cannot leave a second copy of a chat in another store.
use super::deliverables::DELIVERY_WARNING;
use chausar_kernel::Result;
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FinishReview {
    OpenPlan,
    ActionFailed,
    ActionUncertain,
    FileMissing,
    RepeatReply,
}

struct Reply {
    turn: i64,
    message: String,
    seq: i64,
    chat: String,
    plan_open: bool,
}

// At most the last 64 receipts and 96 parts. Outsize or unfamiliar evidence
// is inconclusive. Never deserialize a tool's arguments or send its results on.
pub(super) fn check(db: &Connection, ws: &str, run: &str) -> Result<Option<FinishReview>> {
    let mut query = db.prepare_cached(
        "SELECT r.turn,m.id,m.seq,m.conversation_id,
           CASE WHEN length(CAST(r.plan AS BLOB))<=65536 AND json_valid(r.plan) THEN EXISTS(
             SELECT 1 FROM json_each(r.plan) p WHERE p.type='object'
             AND json_extract(p.value,'$.state') IN ('active','pending')) ELSE 0 END
         FROM runs r JOIN agents a ON a.id=r.agent_id AND a.workspace_id=r.workspace_id
           JOIN conversations c ON c.id=r.conversation_id AND c.workspace_id=r.workspace_id
           JOIN messages m ON m.seq=(SELECT max(seq) FROM messages WHERE run_id=r.id)
         WHERE r.workspace_id=?1 AND r.id=?2 AND r.state='done' AND r.kind='chat'
           AND r.parent_run_id IS NULL AND r.task_id IS NULL AND r.goal IS NULL
           AND c.kind='direct' AND c.state<>'archived' AND a.hidden=0 AND a.state<>'archived'
           AND json_extract(a.profile,'$.finish_check')=1
           AND m.workspace_id=?1 AND m.conversation_id=c.id AND m.turn=r.turn AND m.agent_id=a.id
           AND m.state='complete' AND m.sender='agent' AND m.edited_at IS NULL
           AND EXISTS(SELECT 1 FROM messages h WHERE h.id IN (
             SELECT i.ref FROM run_inputs i WHERE i.run_id=r.id AND i.turn=r.turn
               AND i.kind='message' LIMIT 16)
               AND h.workspace_id=?1 AND h.conversation_id=c.id AND h.state='complete'
               AND h.edited_at IS NULL AND h.seq<m.seq
               AND h.sender IN ('owner','person') AND h.sender=json_extract(r.actor,'$.kind')
               AND h.device_id IS json_extract(r.actor,'$.device_id'))",
    )?;
    let Some(reply) = query
        .query_row(params![ws, run], |r| {
            Ok(Reply {
                turn: r.get(0)?,
                message: r.get(1)?,
                seq: r.get(2)?,
                chat: r.get(3)?,
                plan_open: r.get(4)?,
            })
        })
        .optional()?
    else {
        return Ok(None);
    };

    let mut calls = db.prepare_cached(
        "SELECT turn,name,effect,state,
           CASE WHEN state='failed' AND length(CAST(output AS BLOB))<=4096
             AND json_valid(output) THEN coalesce(json_extract(output,'$.code')='uncertain',0) ELSE 0 END
         FROM run_calls WHERE run_id=?1 AND workspace_id=?2 ORDER BY created_at DESC,rowid DESC LIMIT 65",
    )?;
    let mut rows = calls.query(params![run, ws])?;
    let mut count = 0;
    let mut write = false;
    let mut file = false;
    let mut action = None;
    while let Some(row) = rows.next()? {
        if row.get::<_, i64>(0)? != reply.turn {
            break;
        }
        count += 1;
        if count > 64 {
            return Ok(None);
        }
        let name: String = row.get(1)?;
        let effect: String = row.get(2)?;
        let state: String = row.get(3)?;
        if matches!(state.as_str(), "asked" | "started") {
            return Ok(None);
        }
        if matches!(effect.as_str(), "read" | "fetch")
            || matches!(
                name.as_str(),
                "runs.plan" | "runs.report" | "runs.wait" | "messages.ask" | "market.suggest" | "view.show"
            )
        {
            continue;
        }
        // A read after a failed change is not a second attempt. A later
        // successful change may have repaired it, so do not assume failure.
        if !write {
            if state == "lost" || row.get::<_, bool>(4)? {
                action = Some(FinishReview::ActionUncertain);
            } else if state == "failed" {
                action = Some(FinishReview::ActionFailed);
            }
            write = true;
        }
        file |= name == "files.write" && state == "done";
    }
    if count == 0 {
        return Ok(None);
    }
    let Some(parts) = parts(db, &reply.message)? else { return Ok(None) };
    if !parts.text {
        return Ok(None);
    }
    if action.is_some() {
        return Ok(action);
    }
    if file && parts.missing {
        return Ok(Some(FinishReview::FileMissing));
    }
    if reply.plan_open {
        return Ok(Some(FinishReview::OpenPlan));
    }
    if !write && !parts.structured && repeated(db, ws, &reply)? {
        return Ok(Some(FinishReview::RepeatReply));
    }
    Ok(None)
}

#[derive(Default)]
struct Parts {
    text: bool,
    missing: bool,
    structured: bool,
}
fn parts(db: &Connection, id: &str) -> Result<Option<Parts>> {
    let mut q = db.prepare_cached(
        "SELECT CASE WHEN length(CAST(body AS BLOB))<=65536 THEN
             CASE WHEN json_valid(body) THEN CAST(json_extract(body,'$.type') AS TEXT) END END,
          body=?2 FROM message_parts WHERE message_id=?1 ORDER BY idx LIMIT 97",
    )?;
    let marker = serde_json::to_string(&crate::types::Part::note(DELIVERY_WARNING))?;
    let mut rows = q.query(params![id, marker])?;
    let mut seen = Parts::default();
    for n in 0..=96 {
        let Some(r) = rows.next()? else { return Ok(Some(seen)) };
        if n == 96 {
            break;
        }
        match r.get::<_, Option<String>>(0)?.as_deref() {
            Some("text") => seen.text = true,
            Some("tool" | "thinking" | "plan") => {}
            Some("note") if r.get::<_, bool>(1)? => seen.missing = true,
            None => return Ok(None),
            _ => seen.structured = true,
        }
    }
    Ok(None)
}

fn repeated(db: &Connection, ws: &str, reply: &Reply) -> Result<bool> {
    // Compare just two adjacent exchanges in one chat. No old text leaves
    // SQLite. Exclude repeated prompts, short stock answers, imports, edits
    // and replies with distinct files, cards or other structured results.
    let mut q = db.prepare_cached(
        "WITH recent AS MATERIALIZED (
           SELECT seq,id,sender,agent_id,device_id,run_id,edited_at,state,
             CASE WHEN length(CAST(text AS BLOB))<=16384 THEN text END AS words
           FROM messages WHERE workspace_id=?1 AND conversation_id=?2 AND seq<=?3
           ORDER BY seq DESC LIMIT 4
         ), pair AS (SELECT *,row_number() OVER (ORDER BY seq DESC) AS n FROM recent)
         SELECT prior.id FROM pair a,pair h,pair prior,pair before
         JOIN runs prev ON prev.id=prior.run_id AND prev.workspace_id=?1 AND prev.conversation_id=?2
         WHERE a.n=1 AND h.n=2 AND prior.n=3 AND before.n=4
           AND prev.kind='chat' AND prev.state='done' AND prev.parent_run_id IS NULL
           AND h.sender IN ('owner','person') AND before.sender=h.sender AND before.device_id IS h.device_id
           AND prior.sender='agent' AND prior.agent_id=a.agent_id AND prior.run_id<>a.run_id
           AND h.state='complete' AND before.state='complete' AND prior.state='complete'
           AND h.edited_at IS NULL AND before.edited_at IS NULL AND prior.edited_at IS NULL
           AND length(trim(h.words))>0 AND length(trim(before.words))>0 AND trim(h.words)<>trim(before.words)
           AND length(trim(a.words))>=160 AND trim(prior.words)=trim(a.words)",
    )?;
    let previous: Option<String> =
        q.query_row(params![ws, reply.chat, reply.seq], |r| r.get(0)).optional()?;
    let Some(id) = previous else { return Ok(false) };
    Ok(parts(db, &id)?.is_some_and(|p| p.text && !p.structured && !p.missing))
}
