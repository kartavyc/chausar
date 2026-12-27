//! Once a day: what has expired goes, and what says the same is kept once.

use super::{Memory, SMALL, erase, load, replace, words};
use chausar_kernel::{DAY, JobCtx, JobHandler, NewJob, Outcome, Result, Tx};
use rusqlite::params;
use serde_json::json;
use std::collections::HashSet;

/// Daily: drop what has expired and fold near-identical memories into the strongest.
pub fn tidy(tx: &Tx, ws: &str) -> Result<usize> {
    let expired: Vec<String> = {
        let mut q = tx.prepare_cached("SELECT id FROM memories WHERE workspace_id=? AND expires_at<=?")?;
        q.query_map(params![ws, tx.now], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
    };
    for id in &expired {
        erase(tx, id)?;
    }
    let all: Vec<Memory> = {
        let mut q = tx.prepare_cached(
            "SELECT * FROM memories WHERE workspace_id=? AND state='active' ORDER BY created_at LIMIT 5000",
        )?;
        q.query_map([ws], load)?.collect::<rusqlite::Result<_>>()?
    };
    let sets: Vec<HashSet<String>> = all.iter().map(|m| words(&m.text).into_iter().collect()).collect();
    let mut gone = vec![false; all.len()];
    for a in 0..all.len() {
        for b in a + 1..all.len() {
            let alike = all[a].about == all[b].about
                && all[a].agent_id == all[b].agent_id
                && all[a].kind == all[b].kind;
            if gone[a] || gone[b] || !alike || sets[a].len() < 4 {
                continue;
            }
            let both = sets[a].intersection(&sets[b]).count();
            let numbers = |s: &HashSet<String>| -> HashSet<String> {
                s.iter()
                    .filter(|w| w.chars().any(|c| c.is_numeric()) || SMALL.contains(&w.as_str()))
                    .cloned()
                    .collect()
            };
            // Differing in a number or a small word such as "not" can mean the opposite.
            if both * 100 < sets[a].union(&sets[b]).count() * 88 || numbers(&sets[a]) != numbers(&sets[b]) {
                continue;
            }
            let (keep, drop) = if (all[b].source, all[b].confidence) > (all[a].source, all[a].confidence) {
                (b, a)
            } else {
                (a, b)
            };
            replace(tx, &all[drop].id, &all[keep].id)?;
            gone[drop] = true;
        }
    }
    Ok(expired.len() + gone.iter().filter(|g| **g).count())
}
pub(super) struct Tidy;
#[async_trait::async_trait]
impl JobHandler for Tidy {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let ws = job.workspace()?.to_string();
        job.write(|tx| tidy(tx, &ws))?;
        Ok(Outcome::Again { at: job.k.now() + DAY })
    }
}
pub fn schedule(tx: &Tx, ws: &str) -> Result<()> {
    tx.enqueue(
        NewJob::new(ws, "agents.memory_tidy", json!({})).at(tx.now + DAY).dedupe(format!("memory_tidy:{ws}")),
    )?;
    Ok(())
}
