//! Bound stalled public research in an interactive reply. Count evidence, not
//! model rounds or elapsed time. No language-specific intent classification.
//! A provider can issue many calls in parallel, or resume with a fresh host.
use super::{Toolbox, call_digest};
use crate::types::Part;
use chausar_kernel::{Code, Effect, Error, Result};
use rusqlite::{Connection, params};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{HashSet, VecDeque};
use std::sync::Mutex;
use tokio::sync::{Semaphore, SemaphorePermit};

const WINDOW: usize = 8;
const PARALLEL: usize = 3;

pub(super) struct Research {
    slots: Semaphore,
    // Keep only fingerprints. Reuse the run journal on the next turn.
    recent: Mutex<Option<Recent>>,
}

impl Default for Research {
    fn default() -> Self {
        Self { slots: Semaphore::new(PARALLEL), recent: Mutex::default() }
    }
}

struct Observation {
    request: String,
    evidence: Option<[u8; 32]>,
    unfiltered_board: bool,
}

#[derive(Default)]
struct Recent {
    calls: VecDeque<Observation>,
    announced: bool,
}

// Use the useful part of each connector's result. Echoed URLs, cost,
// timestamps and counts of discarded postings do not constitute progress.
fn evidence(value: &Value) -> Option<[u8; 32]> {
    let content = ["postings", "results", "text"].iter().find_map(|key| value.get(key)).unwrap_or(value);
    match content {
        Value::Null => None,
        Value::String(text) if text.trim().is_empty() => None,
        Value::String(text) => Some(Sha256::digest(text.trim()).into()),
        Value::Array(items) if items.is_empty() => None,
        Value::Object(fields) if fields.is_empty() => None,
        other => Some(Sha256::digest(other.to_string()).into()),
    }
}

impl Recent {
    fn record(&mut self, obs: Observation) {
        if self.calls.len() == WINDOW {
            self.calls.pop_front();
        }
        self.calls.push_back(obs);
    }

    fn load(db: &Connection, run: &str) -> Result<Self> {
        // A real follow-up or an answered question can change the search.
        // A timer, automatic retry, plan update or approval does not. The
        // initial message can be redelivered after a crash, so skip it.
        let mut q = db.prepare_cached(
            "SELECT name,digest,state,output,
                    name='jobboards.list' AND coalesce(trim(input->>'$.search'),'')=''
                FROM run_calls WHERE run_id=?1
             AND name IN ('web.fetch','web.search','exa.search','exa.read',
                          'firecrawl.search','firecrawl.read','jobboards.list')
             AND effect IN ('fetch','read') AND approval_id IS NULL AND state IN ('failed','done')
             AND turn >= coalesce((
                SELECT max(turn) FROM run_inputs WHERE run_id=?1 AND
                ((kind='message' AND id>(SELECT min(id) FROM run_inputs WHERE run_id=?1 AND kind='message'))
                 OR (kind='news' AND ref GLOB 'question:*'))
             ),0)
             ORDER BY created_at DESC,rowid DESC LIMIT ?2",
        )?;
        let mut rows = q.query(params![run, WINDOW as i64])?;
        let mut recent = Self::default();
        while let Some(row) = rows.next()? {
            let output = if row.get::<_, String>(2)? == "done" {
                row.get::<_, Option<String>>(3)?.and_then(|s| serde_json::from_str(&s).ok())
            } else {
                None
            };
            recent.calls.push_front(Observation {
                request: row.get(1)?,
                evidence: output.as_ref().and_then(evidence),
                unfiltered_board: row.get(4)?,
            });
        }
        Ok(recent)
    }

    fn stalled(&self) -> bool {
        let mut seen = HashSet::new();
        let mut misses = 0;
        for call in &self.calls {
            if call.evidence.is_some_and(|hash| seen.insert(hash)) {
                misses = 0;
            } else {
                misses += 1;
            }
        }
        misses >= 4 || (misses >= 2 && self.calls.len() == WINDOW && seen.len() <= 2)
    }

    fn pause(&self, request: &str, unfiltered_board: bool, supplied: bool) -> Option<Error> {
        let repeats = self.calls.iter().rev().filter(|o| o.request == request).take(3);
        let repeated =
            repeats.clone().count() == 3 && repeats.map(|o| o.evidence).collect::<HashSet<_>>().len() == 1;
        // A list supplied by the person may legitimately include many empty
        // boards or missing pages. Do not abandon untried entries in it.
        if repeated || (!supplied && self.stalled()) {
            return Some(Error::new(Code::NotAllowedNow,
                "Research paused because repeated checks found no new information.")
                .recovery("Stop searching. Share what you verified and what is missing. Ask one focused question if it would help."));
        }
        // Large, undirected sweeps can return hundreds of unrelated postings
        // even from real boards. Switch to verified targets or summarize.
        if unfiltered_board
            && !supplied
            && self.calls.iter().rev().take_while(|o| o.unfiltered_board).count() >= 6
        {
            return Some(Error::new(Code::NotAllowedNow,
                "Job searches paused after several unfiltered checks. You can narrow the search to a role or company.")
                .recovery("Summarize useful matches. Use a requested role or company, or ask which direction to pursue."));
        }
        None
    }
}

pub(super) struct Check<'a> {
    _slot: SemaphorePermit<'a>,
    research: &'a Research,
    request: String,
    unfiltered_board: bool,
}

impl Check<'_> {
    pub(super) fn record(self, result: &Result<Value>) {
        if result.as_ref().is_err_and(|e| e.code == Code::ApprovalRequired) {
            return;
        }
        let mut guard = self.research.recent.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(recent) = guard.as_mut() {
            recent.record(Observation {
                request: self.request,
                evidence: result.as_ref().ok().and_then(evidence),
                unfiltered_board: self.unfiltered_board,
            });
        }
    }
}

fn supplied(db: &Connection, run: &str, target: &str) -> Result<bool> {
    let target = target.to_lowercase();
    let mut q =
        db.prepare_cached("SELECT text FROM run_inputs WHERE run_id=? AND kind='message' ORDER BY id DESC")?;
    let mut rows = q.query([run])?;
    // A partial company slug (e.g. "art" in "part") is not a supplied board.
    let boundary = |ch: char| ch.is_alphanumeric() || matches!(ch, '-' | '_');
    while let Some(row) = rows.next()? {
        let text = row.get::<_, String>(0)?.to_lowercase();
        if text.match_indices(&target).any(|(at, _)| {
            !text[..at].ends_with(boundary) && !text[at + target.len()..].starts_with(boundary)
        }) {
            return Ok(true);
        }
    }
    Ok(false)
}

impl Toolbox {
    pub(super) async fn research_check(
        &self,
        name: &str,
        effect: Effect,
        input: &Value,
    ) -> Result<Option<Check<'_>>> {
        let Some(research) = &self.research else { return Ok(None) };
        if effect > Effect::Fetch
            || !matches!(
                name,
                "web.fetch"
                    | "web.search"
                    | "exa.search"
                    | "exa.read"
                    | "firecrawl.search"
                    | "firecrawl.read"
                    | "jobboards.list"
            )
        {
            return Ok(None);
        }
        let slot = tokio::select! {
            _ = self.ctx.cancel.cancelled() => return Err(Error::new(Code::Cancelled, "This work was stopped.")),
            permit = research.slots.acquire() => permit.expect("the host never closes research slots"),
        };
        self.check_tool(name)?;
        let request = call_digest(name, input);
        let board = name == "jobboards.list";
        let unfiltered_board = board && input["search"].as_str().is_none_or(|s| s.trim().is_empty());
        let mut guard = research.recent.lock().unwrap_or_else(|p| p.into_inner());
        if guard.is_none() {
            *guard = Some(if self.turn <= 1 {
                Recent::default()
            } else {
                self.ctx.read(|db| Recent::load(db, &self.run_id))?
            });
        }
        let recent = guard.as_mut().expect("initialized");
        let target =
            input["url"].as_str().or_else(|| input[if board { "company" } else { "query" }].as_str());
        // Only consult request text when a stall could otherwise stop this
        // lookup. Matching an explicit target never changes its permission.
        let mut pause = recent.pause(&request, unfiltered_board, false);
        if pause.is_some()
            && let Some(target) = target.filter(|s| !s.trim().is_empty())
            && self.ctx.read(|db| supplied(db, &self.run_id, target))?
        {
            pause = recent.pause(&request, unfiltered_board, true);
        }
        if let Some(error) = pause {
            let announce = !std::mem::replace(&mut recent.announced, true);
            drop(guard);
            if announce && let Some(writer) = &self.writer {
                writer.add(None, Part::note(error.message.clone()))?;
            }
            return Err(error);
        }
        Ok(Some(Check { _slot: slot, research, request, unfiltered_board }))
    }
}
