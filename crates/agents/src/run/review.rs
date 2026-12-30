//! Recheck local evidence on every human read. An optional model finding can
//! add a warning, never clear one or start another turn.
mod semantic;
use super::deliverables::DELIVERY_WARNING;
use chausar_kernel::Result;
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
pub(super) use semantic::{consider, register};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FinishReview {
    OpenPlan,
    ActionFailed,
    ActionUncertain,
    FileMissing,
    RepeatReply,
    Incomplete,
}

enum Review {
    Warning(FinishReview),
    Candidate { reply: Reply, words: VisibleText, previous: Option<Previous> },
}

struct Previous {
    run: String,
    message: String,
    words: VisibleText,
}

struct Reply {
    first_turn: i64,
    turn: i64,
    request: String,
    follow_up: bool,
    message: String,
    seq: i64,
    chat: String,
    plan_open: bool,
}

// At most the last 64 calls and 96 parts per message. Outsize or unfamiliar evidence
// is inconclusive. Never deserialize a tool's arguments or send its results on.
pub(super) fn check(db: &Connection, ws: &str, run: &str) -> Result<Option<FinishReview>> {
    match local(db, ws, run)? {
        Some(Review::Warning(reason)) => Ok(Some(reason)),
        Some(Review::Candidate { reply, previous, .. }) => {
            semantic::warning(db, ws, run, &reply, previous.as_ref().map(|p| p.run.as_str()))
        }
        None => Ok(None),
    }
}

fn local(db: &Connection, ws: &str, run: &str) -> Result<Option<Review>> {
    // A timer or approval can wake the run without another human message.
    // Select the latest instruction *before* validating it. A removed request
    // or a manual resume without a message must never select an older one.
    // Recovery can move the original input to a later turn, leaving its calls
    // behind. Only look back to the start when there was just one request.
    let mut query = db.prepare_cached(
        "SELECT i.turn,m.id,m.seq,m.conversation_id,h.id,
           EXISTS(SELECT 1 FROM run_inputs earlier WHERE earlier.run_id=r.id
                  AND earlier.kind='message' AND earlier.id<>i.id),
           CASE WHEN length(CAST(r.plan AS BLOB))<=65536 AND json_valid(r.plan) THEN EXISTS(
             SELECT 1 FROM json_each(r.plan) p WHERE p.type='object'
             AND json_extract(p.value,'$.state') IN ('active','pending')) ELSE 0 END,r.turn
         FROM runs r JOIN agents a ON a.id=r.agent_id AND a.workspace_id=r.workspace_id
           JOIN conversations c ON c.id=r.conversation_id AND c.workspace_id=r.workspace_id
           JOIN messages m ON m.seq=(SELECT max(seq) FROM messages WHERE run_id=r.id)
           JOIN run_inputs i ON i.id=(SELECT id FROM run_inputs WHERE run_id=r.id
             AND kind='message' ORDER BY turn DESC,id DESC LIMIT 1)
           JOIN messages h ON h.id=i.ref
         WHERE r.workspace_id=?1 AND r.id=?2 AND r.state='done' AND r.kind='chat'
           AND r.turn_open=0 AND i.turn BETWEEN 1 AND r.turn
           AND NOT EXISTS(SELECT 1 FROM run_inputs WHERE run_id=r.id AND turn IS NULL)
           AND r.parent_run_id IS NULL AND r.task_id IS NULL AND r.goal IS NULL
           AND c.kind='direct' AND c.state<>'archived' AND a.hidden=0 AND a.state<>'archived'
           AND json_extract(a.profile,'$.finish_check')=1
           AND m.workspace_id=?1 AND m.conversation_id=c.id AND m.turn=r.turn AND m.agent_id=a.id
           AND m.state='complete' AND m.sender='agent' AND m.edited_at IS NULL
           AND h.workspace_id=?1 AND h.conversation_id=c.id AND h.state='complete'
           AND h.edited_at IS NULL AND h.seq<m.seq
           AND h.sender IN ('owner','person') AND h.sender=json_extract(r.actor,'$.kind')
           AND h.device_id IS json_extract(r.actor,'$.device_id')",
    )?;
    let Some(reply) = query
        .query_row(params![ws, run], |r| {
            let follow_up = r.get(5)?;
            Ok(Reply {
                first_turn: if follow_up { r.get(0)? } else { 1 },
                turn: r.get(7)?,
                request: r.get(4)?,
                follow_up,
                message: r.get(1)?,
                seq: r.get(2)?,
                chat: r.get(3)?,
                plan_open: r.get(6)?,
            })
        })
        .optional()?
    else {
        return Ok(None);
    };

    let mut calls = db.prepare_cached(
        "SELECT id,name,effect,state,
           CASE WHEN state='failed' AND length(CAST(output AS BLOB))<=4096
             AND json_valid(output) THEN coalesce(json_extract(output,'$.code')='uncertain',0) ELSE 0 END,
           EXISTS(SELECT 1 FROM approvals a WHERE a.id=run_calls.approval_id AND a.workspace_id=?2
             AND a.state IN ('declined','withdrawn','expired'))
         FROM run_calls WHERE run_id=?1 AND workspace_id=?2 AND turn BETWEEN ?3 AND ?4
         ORDER BY created_at DESC,rowid DESC LIMIT 65",
    )?;
    let mut rows = calls.query(params![run, ws, reply.first_turn, reply.turn])?;
    let mut count = 0;
    let mut write = false;
    let mut file = false;
    let mut planned = false;
    let mut action = None;
    while let Some(row) = rows.next()? {
        count += 1;
        if count > 64 {
            return Ok(None);
        }
        let name: String = row.get(1)?;
        let effect: String = row.get(2)?;
        let state: String = row.get(3)?;
        if !matches!(state.as_str(), "done" | "failed" | "lost") {
            return Ok(None);
        }
        planned |= name == "runs.plan" && state == "done";
        if matches!(effect.as_str(), "read" | "fetch")
            || matches!(
                name.as_str(),
                "runs.plan" | "runs.report" | "runs.wait" | "messages.ask" | "market.suggest" | "view.show"
            )
        {
            continue;
        }
        // A later change could repair a failure, but cannot settle an
        // interrupted action. Only receipts for that exact attempt can.
        if state != "done" && !row.get::<_, bool>(5)? {
            let call: String = row.get(0)?;
            let uncertain = state == "lost" || row.get::<_, bool>(4)?;
            match outcome(db, ws, run, &call, uncertain)? {
                Some(FinishReview::ActionUncertain) => action = Some(FinishReview::ActionUncertain),
                failed if !write => action = failed,
                _ => {}
            }
        }
        write = true;
        file |= name == "files.write" && state == "done";
    }
    if count == 0 {
        return Ok(None);
    }
    let Some(parts) = parts(db, &reply.message)? else { return Ok(None) };
    if !parts.text {
        return Ok(None);
    }
    if let Some(reason) = action {
        return Ok(Some(Review::Warning(reason)));
    }
    if file && parts.missing {
        return Ok(Some(Review::Warning(FinishReview::FileMissing)));
    }
    // The run keeps its plan when a person changes the request.
    if reply.plan_open && (!reply.follow_up || planned || parts.plan) {
        return Ok(Some(Review::Warning(FinishReview::OpenPlan)));
    }
    if parts.structured || parts.missing || reply.follow_up {
        return Ok(None);
    }
    let previous = if write {
        None
    } else {
        match compare(db, ws, &reply, &parts.words)? {
            Comparison::Repeat => return Ok(Some(Review::Warning(FinishReview::RepeatReply))),
            Comparison::Skip => return Ok(None),
            Comparison::Check(previous) => previous,
        }
    };
    Ok(Some(Review::Candidate { reply, words: parts.words, previous }))
}

// Project only state, never receipt payloads. Like external::Attempt::state,
// a later attempt means the earlier one did not happen. Its confirmation
// cannot be used to clear an earlier run's warning.
fn outcome(
    db: &Connection,
    ws: &str,
    run: &str,
    call: &str,
    uncertain: bool,
) -> Result<Option<FinishReview>> {
    let mut q = db.prepare_cached(
        "SELECT CASE WHEN r.attempts>a.attempt THEN 'not_done'
                     WHEN r.attempts=a.attempt THEN r.state END
         FROM receipt_calls a JOIN receipts r ON r.id=a.receipt_id AND r.workspace_id=?1
         WHERE a.workspace_id=?1 AND a.run_id=?2 AND a.call_id=?3 LIMIT 65",
    )?;
    let mut rows = q.query(params![ws, run, call])?;
    let mut confirmed = false;
    let mut failed = false;
    let mut count = 0;
    while let Some(row) = rows.next()? {
        count += 1;
        if count > 64 {
            return Ok(Some(FinishReview::ActionUncertain));
        }
        match row.get::<_, Option<String>>(0)?.as_deref() {
            Some("confirmed") => confirmed = true,
            Some("failed" | "not_done") => failed = true,
            _ => return Ok(Some(FinishReview::ActionUncertain)),
        }
    }
    Ok(match (confirmed, failed) {
        (true, false) => None,
        (false, true) => Some(FinishReview::ActionFailed),
        (false, false) if !uncertain => Some(FinishReview::ActionFailed),
        _ => Some(FinishReview::ActionUncertain),
    })
}

// messages.text joins visible text items with a blank line (types::plain).
// Locate the first displayed tool without reading its input, output or any
// thinking. Use byte offsets so a streamed item can contain arbitrary lines.
#[derive(Default)]
struct VisibleText {
    bytes: u32,
    before_first_tool: Option<u32>,
    ended_with_tool: bool,
}

impl VisibleText {
    fn answer_start(&self) -> u32 {
        let before = self.before_first_tool.unwrap_or(0);
        if before > 0 && before < self.bytes { before + 2 } else { before }
    }

    fn split<'a>(&self, text: &'a str) -> Option<(&'a str, &'a str)> {
        if text.len() != self.bytes as usize {
            return None;
        }
        Some((
            text.get(..self.before_first_tool.unwrap_or(0) as usize)?,
            text.get(self.answer_start() as usize..)?,
        ))
    }
}

#[derive(Default)]
struct Parts {
    text: bool,
    words: VisibleText,
    plan: bool,
    missing: bool,
    structured: bool,
}
fn parts(db: &Connection, id: &str) -> Result<Option<Parts>> {
    let mut q = db.prepare_cached(
        "SELECT kind, body=?2, CASE WHEN kind='text' THEN length(CAST(body->>'$.text' AS BLOB)) END
         FROM (
           SELECT body, CASE WHEN length(CAST(body AS BLOB))<=65536 THEN
             CASE WHEN json_valid(body) THEN CAST(body->>'$.type' AS TEXT) END END AS kind
           FROM message_parts WHERE message_id=?1 ORDER BY idx LIMIT 97
         )",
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
            Some("text") => {
                let Some(bytes) = r.get::<_, Option<u32>>(2)? else { return Ok(None) };
                if seen.text {
                    seen.words.bytes += 2;
                }
                seen.text = true;
                seen.words.bytes += bytes;
                if bytes > 0 {
                    seen.words.ended_with_tool = false;
                }
            }
            Some("plan") => seen.plan = true,
            Some("tool") => {
                // Count results between tools too, even when the closing words match.
                seen.words.before_first_tool.get_or_insert(seen.words.bytes);
                seen.words.ended_with_tool = true;
            }
            Some("thinking") => {}
            Some("note") if r.get::<_, bool>(1)? => seen.missing = true,
            None => return Ok(None),
            _ => seen.structured = true,
        }
    }
    Ok(None)
}

enum Comparison {
    Repeat,
    Skip,
    Check(Option<Previous>),
}

fn compare(db: &Connection, ws: &str, reply: &Reply, words: &VisibleText) -> Result<Comparison> {
    if words.bytes < 160 {
        return Ok(Comparison::Check(None));
    }
    // Compare just two adjacent exchanges in one chat inside SQLite.
    // Exclude repeated prompts, short stock answers, imports, edits
    // and replies with distinct files, cards or other structured results.
    let mut q = db.prepare_cached(
        "WITH recent AS MATERIALIZED (
           SELECT seq,id,sender,agent_id,device_id,run_id,turn,edited_at,state,reply_to,
             CASE WHEN length(CAST(text AS BLOB))<=16384
                  THEN trim(text,char(9,10,13,32)) END AS words
           FROM messages WHERE workspace_id=?1 AND conversation_id=?2 AND seq<=?3
           ORDER BY seq DESC LIMIT 4
         ), pair AS (SELECT *,row_number() OVER (ORDER BY seq DESC) AS n FROM recent)
         SELECT prior.id,prior.run_id,prior.words=a.words,
           h.reply_to IS NULL AND before.reply_to IS NULL AND
           NOT EXISTS(SELECT 1 FROM message_parts WHERE message_id IN (h.id,before.id) AND idx>0)
           AND (SELECT count(*) FROM message_parts WHERE message_id IN (h.id,before.id) AND idx=0
                AND CASE WHEN length(CAST(body AS BLOB))<=65536 THEN
                  CASE WHEN json_valid(body) THEN body->>'$.type'='text' END END)=2
         FROM pair a,pair h,pair prior,pair before
         JOIN runs prev ON prev.id=prior.run_id AND prev.workspace_id=?1 AND prev.conversation_id=?2
         WHERE a.n=1 AND h.n=2 AND prior.n=3 AND before.n=4
           AND h.id=?4 AND prev.kind='chat' AND prev.state='done' AND prev.parent_run_id IS NULL
           AND prev.task_id IS NULL AND prev.goal IS NULL AND prev.turn=prior.turn
           AND prev.agent_id=a.agent_id AND before.sender=json_extract(prev.actor,'$.kind')
           AND before.device_id IS json_extract(prev.actor,'$.device_id')
           AND EXISTS(SELECT 1 FROM run_inputs i WHERE i.run_id=prev.id AND i.kind='message'
                      AND i.ref=before.id AND i.turn BETWEEN 1 AND prev.turn)
           AND NOT EXISTS(SELECT 1 FROM run_inputs i WHERE i.run_id=prev.id AND i.kind='message'
                          AND i.ref IS NOT before.id)
           AND h.sender IN ('owner','person') AND before.sender=h.sender AND before.device_id IS h.device_id
           AND prior.sender='agent' AND prior.agent_id=a.agent_id AND prior.run_id<>a.run_id
           AND h.state='complete' AND before.state='complete' AND prior.state='complete'
           AND h.edited_at IS NULL AND before.edited_at IS NULL AND prior.edited_at IS NULL
           AND length(h.words)>0 AND length(before.words)>0 AND h.words<>before.words
           AND length(a.words)>=160 AND length(prior.words)>=160",
    )?;
    let previous = q
        .query_row(params![ws, reply.chat, reply.seq, reply.request], |r| {
            Ok((r.get::<_, String>(0)?, r.get(1)?, r.get::<_, bool>(2)?, r.get::<_, bool>(3)?))
        })
        .optional()?;
    let Some((id, run, same_message, plain_requests)) = previous else { return Ok(Comparison::Check(None)) };
    // Keep a whole-message match local even when the evidence is too
    // ambiguous to flag it. No extra model request for a shared preamble.
    let inconclusive = if same_message { Comparison::Skip } else { Comparison::Check(None) };
    if !plain_requests || words.ended_with_tool {
        return Ok(inconclusive);
    }
    let Some(prior) = parts(db, &id)? else { return Ok(inconclusive) };
    if prior.structured || prior.missing || prior.words.ended_with_tool {
        return Ok(inconclusive);
    }

    // A long progress report cannot turn a short acknowledgement into a
    // duplicate. Compare the whole visible tail, including multiple items.
    // A literal supplied by the requester may be the exact output they want.
    let exact = db
        .prepare_cached(
            "WITH answers AS (
               SELECT trim(CAST(substr(CAST(a.text AS BLOB),?4+1) AS TEXT),char(9,10,13,32)) AS current,
                      trim(CAST(substr(CAST(p.text AS BLOB),?5+1) AS TEXT),char(9,10,13,32)) AS previous,
                      h.text AS request
               FROM messages a, messages p, messages h WHERE a.id=?1 AND p.id=?2 AND h.id=?3
                 AND length(CAST(a.text AS BLOB))=?6 AND length(CAST(p.text AS BLOB))=?7
             )
             SELECT current=previous FROM answers
             WHERE length(current)>=160 AND length(previous)>=160 AND instr(request,current)=0",
        )?
        .query_row(
            params![
                reply.message,
                id,
                reply.request,
                words.answer_start(),
                prior.words.answer_start(),
                words.bytes,
                prior.words.bytes
            ],
            |r| r.get(0),
        )
        .optional()?;
    Ok(match exact {
        Some(true) => Comparison::Repeat,
        Some(false) if !same_message => {
            Comparison::Check(Some(Previous { run, message: id, words: prior.words }))
        }
        _ => inconclusive,
    })
}
