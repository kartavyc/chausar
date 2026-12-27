//! A chat's own background tasks across turns. Do not walk the delegation tree or
//! copy results into chat messages, which would also send them to the next model.
use super::TaskState;
use crate::{conversation, run::RunState};
use chausar_kernel::{Actor, Ctx, Error, Ms, Op, Result, Setup, enum_col};
use rusqlite::params;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const PAGE: usize = 12;

#[derive(Deserialize, JsonSchema)]
struct ChatJobsQuery {
    id: String,
    #[serde(default)]
    offset: u32,
    focus: Option<ChatJobFocus>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum ChatJobFocus {
    Active,
    Completed,
    Attention,
}

#[derive(Default, Serialize, JsonSchema)]
struct ChatJobs {
    active: u32,
    completed: u32,
    attention: u32,
    jobs: Vec<ChatJob>,
    more: bool,
}

#[derive(Serialize, JsonSchema)]
struct ChatJob {
    id: String,
    title: String,
    state: TaskState,
    agent_id: String,
    conversation_id: Option<String>,
    run_id: Option<String>,
    run_state: Option<RunState>,
    attempts: u32,
    updated_at: Ms,
    ended_at: Option<Ms>,
    result: Option<String>,
    problem: Option<String>,
    evidence_count: u32,
    /// A device can remember this instead of keeping a copy of the outcome.
    revision: String,
}

// A task can have both an explicit subject and a caller. Both must agree.
// The caller must be the direct chat turn itself, never another task in its
// family. Without a caller, require a human-authored, explicitly linked task.
// Keep the index small and fetch text only for the page we are displaying.
const JOBS: &str = "
WITH linked AS MATERIALIZED (
    SELECT t.id, t.updated_at,
        CASE WHEN t.state IN ('stuck','failed') THEN 0 WHEN t.state='done' THEN 2 ELSE 1 END AS bucket
    FROM tasks t
    JOIN agents a ON a.id=t.agent_id AND a.workspace_id=t.workspace_id AND a.hidden=0
    WHERE t.workspace_id=?1 AND t.state<>'cancelled' AND t.parent_id IS NULL AND
        ((t.parent_run_id IS NULL AND json_extract(t.hand,'$.by.kind') IN ('owner','person')
            AND json_extract(t.about,'$.type')='conversation' AND json_extract(t.about,'$.id')=?2)
        OR (t.parent_run_id IS NOT NULL AND
            (t.about IS NULL OR (json_extract(t.about,'$.type')='conversation' AND json_extract(t.about,'$.id')=?2))
            AND EXISTS (SELECT 1 FROM runs p WHERE p.id=t.parent_run_id AND p.workspace_id=t.workspace_id
                AND p.kind='chat' AND p.parent_run_id IS NULL AND p.task_id IS NULL AND p.conversation_id=?2)))
        AND ((t.run_id IS NULL AND t.conversation_id IS NULL)
        OR EXISTS (
            SELECT 1 FROM conversations w
            JOIN runs r ON r.id=t.run_id AND r.conversation_id=w.id AND r.workspace_id=w.workspace_id
            WHERE w.workspace_id=t.workspace_id AND w.id=t.conversation_id AND w.kind='work'
                AND w.state<>'archived' AND json_extract(w.about,'$.type')='task' AND json_extract(w.about,'$.id')=t.id
                AND r.task_id=t.id AND r.agent_id=t.agent_id AND r.kind='task'))
), totals AS (
    SELECT count(*) FILTER (WHERE bucket=0) AS attention, count(*) FILTER (WHERE bucket=1) AS active,
           count(*) FILTER (WHERE bucket=2) AS completed FROM linked
), page AS (
    SELECT * FROM linked WHERE ?3 IS NULL OR bucket=?3
    ORDER BY bucket,updated_at DESC,id DESC LIMIT ?4 OFFSET ?5
)
SELECT totals.*, r.state AS run_state, t.id,t.title,t.state,t.agent_id,t.conversation_id,t.run_id,t.attempts,t.updated_at,t.ended_at,
       CASE WHEN t.state='done' THEN substr(t.result,1,901) END AS result,
       CASE WHEN t.state IN ('stuck','failed') THEN substr(t.problem,1,901) END AS problem,
       json_array_length(t.evidence) AS evidence_count
FROM totals LEFT JOIN page ON TRUE LEFT JOIN tasks t ON t.id=page.id LEFT JOIN runs r ON r.id=t.run_id
ORDER BY page.bucket,page.updated_at DESC,page.id DESC";

fn preview(text: Option<String>) -> Option<String> {
    let mut s = text?;
    if let Some((end, _)) = s.char_indices().nth(900) {
        s.truncate(end);
        s.push('…');
    }
    (!s.trim().is_empty()).then_some(s)
}

fn jobs(c: &Ctx, input: ChatJobsQuery) -> Result<ChatJobs> {
    let ws = c.workspace()?;
    let missing = || Error::not_found("conversation", &input.id);
    if !matches!(c.actor, Actor::Owner | Actor::Person { .. }) {
        return Err(missing());
    }
    let bucket = input.focus.map(|f| match f {
        ChatJobFocus::Attention => 0,
        ChatJobFocus::Active => 1,
        ChatJobFocus::Completed => 2,
    });
    c.read(|db| {
        let tx = db.unchecked_transaction()?;
        let reader = conversation::reader(c, &tx)?;
        let chat = conversation::get_for(&tx, &input.id, reader.as_ref())?;
        if chat.workspace_id != ws
            || !matches!(
                chat.kind,
                conversation::ConversationKind::Direct | conversation::ConversationKind::Group
            )
            || chat.state == conversation::ConversationState::Archived
        {
            return Err(missing());
        }
        let mut q = tx.prepare_cached(JOBS)?;
        let mut rows = q.query(params![ws, input.id, bucket, PAGE as u32 + 1, input.offset])?;
        let mut out = ChatJobs::default();
        while let Some(r) = rows.next()? {
            out.attention = r.get("attention")?;
            out.active = r.get("active")?;
            out.completed = r.get("completed")?;
            let Some(id) = r.get::<_, Option<String>>("id")? else { break };
            if out.jobs.len() == PAGE {
                out.more = true;
                break;
            }
            let mut job = ChatJob {
                id,
                title: r.get("title")?,
                state: enum_col(r, "state")?,
                agent_id: r.get("agent_id")?,
                conversation_id: r.get("conversation_id")?,
                run_id: r.get("run_id")?,
                run_state: if r.get::<_, Option<String>>("run_state")?.is_some() {
                    Some(enum_col(r, "run_state")?)
                } else {
                    None
                },
                attempts: r.get("attempts")?,
                updated_at: r.get("updated_at")?,
                ended_at: r.get("ended_at")?,
                result: preview(r.get("result")?),
                problem: preview(r.get("problem")?),
                evidence_count: r.get("evidence_count")?,
                revision: String::new(),
            };
            job.revision = hex::encode(Sha256::digest(serde_json::to_vec(&job)?));
            out.jobs.push(job);
        }
        Ok(out)
    })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("tasks.chat_jobs", "Background tasks in this chat").ui_only(),
        |c: Ctx, i: ChatJobsQuery| async move { jobs(&c, i) },
    );
}
