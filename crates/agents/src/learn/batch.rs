//! Only an owner's actual question and the successful final answer belong in a review.
//! Counting rows is cheap. Load words only in the background job, never during preview.
use crate::{conversation::Conversation, message, run, types::Part};
use chausar_kernel::Result;
use chausar_providers::Choice;
use rusqlite::{Connection, params};
use serde::Serialize;
use sha2::{Digest, Sha256};

#[derive(Serialize)]
struct Pair {
    input: String,
    reply: String,
    run: String,
    seq: i64,
    provider: String,
    model: Option<String>,
}

#[derive(Serialize)]
pub(super) struct Batch {
    pub from: i64,
    agent: String,
    pairs: Vec<Pair>,
    /// The owner's one AI for every agent. A review agreed to under another rule is a different one.
    #[serde(skip_serializing_if = "Option::is_none")]
    required: Option<Choice>,
    #[serde(skip)]
    eligible: usize,
}

fn cursor(db: &Connection, id: &str) -> Result<i64> {
    Ok(db.query_row("SELECT learned_upto FROM conversations WHERE id=?", [id], |r| r.get(0))?)
}

impl Batch {
    pub fn next(db: &Connection, c: &Conversation, through: i64) -> Result<Self> {
        let from = cursor(db, &c.id)?;
        let agent = c.agent_ids.first().cloned().unwrap_or_default();
        // Words that only another account has seen are not sent to the required one.
        let required = crate::agent::required_ai::read(db, &c.workspace_id)?;
        let account = required.as_ref().and_then(|r| r.provider_id.as_deref());
        // Use a single successful run as a turn, not every intermediate model
        // response or tool call. A fork's copied messages have no local run.
        // Forgetting increments the turn counter even on a finished run.
        // Match the final surviving reply, never a newer unconsumed input.
        let mut q = db.prepare_cached(
            "SELECT h.id,m.id,r.id,m.seq,m.provider,m.model
             FROM messages m JOIN runs r ON r.id=m.run_id
             JOIN messages h ON h.id=(SELECT i.ref FROM run_inputs i
               WHERE i.run_id=r.id AND i.kind='message' AND i.turn IS NOT NULL ORDER BY i.id LIMIT 1)
             WHERE m.conversation_id=?1 AND m.seq>?2 AND m.seq<=?3 AND m.workspace_id=?4
             AND r.workspace_id=?4 AND r.conversation_id=?1 AND r.agent_id=?5
             AND r.kind='chat' AND r.state='done' AND r.task_id IS NULL AND r.parent_run_id IS NULL
             AND json_extract(r.actor,'$.kind')='owner'
             AND h.workspace_id=?4 AND h.conversation_id=?1 AND h.sender='owner'
             AND h.seq>?2 AND h.seq<m.seq AND h.state='complete' AND h.edited_at IS NULL
             AND m.sender='agent' AND m.agent_id=?5 AND m.state='complete'
             AND coalesce(json_extract(r.choice,'$.provider_id'),m.provider)=m.provider
             AND m.edited_at IS NULL AND m.turn<=r.turn
             AND NOT EXISTS(SELECT 1 FROM run_inputs i WHERE i.run_id=r.id AND i.turn>m.turn)
             AND trim(m.text)!='' AND m.provider IS NOT NULL AND (?6 IS NULL OR m.provider=?6)
             AND m.seq=(SELECT max(seq) FROM messages WHERE run_id=r.id AND sender='agent')
             ORDER BY m.seq LIMIT 40",
        )?;
        let mut pairs: Vec<Pair> = Vec::new();
        let rows = q.query_map(params![c.id, from, through, c.workspace_id, agent, account], |r| {
            Ok(Pair {
                input: r.get(0)?,
                reply: r.get(1)?,
                run: r.get(2)?,
                seq: r.get(3)?,
                provider: r.get(4)?,
                model: r.get(5)?,
            })
        })?;
        let mut eligible = 0;
        for row in rows {
            let pair = row?;
            // Count toward the threshold across a model change, but keep
            // each review confined to a contiguous run of one account.
            if eligible == pairs.len()
                && pairs
                    .first()
                    .is_none_or(|first| first.provider == pair.provider && first.model == pair.model)
            {
                pairs.push(pair);
            }
            eligible += 1;
        }
        Ok(Self { from, agent, pairs, required, eligible })
    }
    pub fn reaches(&self, threshold: u8) -> bool {
        threshold > 0 && self.eligible >= usize::from(threshold)
    }
    pub fn count(&self) -> usize {
        self.pairs.len()
    }
    pub fn last(&self) -> i64 {
        self.pairs.last().map_or(self.from, |p| p.seq)
    }
    pub fn provider(&self) -> Option<String> {
        self.pairs.first().map(|p| p.provider.clone())
    }
    pub fn model(&self) -> Option<String> {
        let first = self.pairs.first()?;
        self.required.as_ref().map_or_else(|| first.model.clone(), |r| r.model.clone())
    }
    pub fn key(&self, revision: &serde_json::Value) -> Result<String> {
        Ok(hex::encode(Sha256::digest(serde_json::to_vec(&(self, revision))?)))
    }
    pub fn load(&self, db: &Connection, ws: &str) -> Result<(Vec<message::Message>, Vec<run::Run>)> {
        let mut words = vec![];
        let mut runs = vec![];
        for pair in &self.pairs {
            let a = message::get(db, &pair.input)?;
            let b = message::get(db, &pair.reply)?;
            if a.parts.iter().chain(&b.parts).any(|p| matches!(p, Part::ImportedTurn { .. })) {
                continue;
            }
            let r = run::in_workspace(db, ws, &pair.run)?;
            if r.choice.provider_id.as_ref().is_some_and(|id| id != &pair.provider) {
                continue;
            }
            words.extend([a, b]);
            runs.push(r);
        }
        Ok((words, runs))
    }
}
