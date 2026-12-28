//! One shared timeline per channel or discussion. Keep the provider's replay
//! separate from new input, but charge both to the same turn.
use super::{HISTORY_TOKENS, OMITTED, SINCE, Session, history_text, summary_text, tokens};
use crate::conversation::{self, Conversation};
use crate::mark::{name_of, untrusted, word};
use crate::message::{self, Message, MessageState};
use crate::run::Run;
use crate::types::Sender;
use chausar_kernel::{Actor, Error, Result, people::nothing_here};
use chausar_providers::runtime::Past;
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::HashSet;

const CHARACTERS: usize = 120_000;
const PAGE: usize = 20;
const MAX_MESSAGES: usize = 400;

#[derive(Clone, Copy)]
struct Room {
    chars: usize,
    tokens: usize,
}

impl Room {
    fn new(s: &Session) -> Self {
        let mut tokens = HISTORY_TOKENS;
        if s.window > 0 {
            let used = if s.id.is_some() { s.used } else { 0 };
            let available = s.window.saturating_sub(used);
            tokens = (tokens as u64).min(available).min(s.window / 5 * 4) as usize;
        }
        Self { chars: CHARACTERS, tokens }
    }

    // Include separators and a small allowance for the provider's role framing.
    fn take(&mut self, text: &str) -> bool {
        let chars = text.chars().count() + 2;
        let cost = tokens(text) + 4;
        if chars > self.chars || cost > self.tokens {
            return false;
        }
        self.chars -= chars;
        self.tokens -= cost;
        true
    }

    // Shorten only background data. Reapply its trust boundary after cutting,
    // including when the text itself looks like a closing tag.
    fn excerpt(self, text: &str, wrap: impl Fn(&str) -> String) -> Option<String> {
        let mut n = self.chars.min(self.tokens.saturating_mul(4));
        while n >= 64 {
            let prefix = text.chars().take(n).collect::<String>();
            let marked = wrap(&format!("{prefix}… [shortened]"));
            let mut available = self;
            if available.take(&marked) {
                return Some(marked);
            }
            n = n * 3 / 4;
        }
        None
    }
}

pub(super) struct Packet<'a> {
    run: &'a Run,
    floor: i64,
    last: i64,
    included: HashSet<String>,
    first_request: i64,
    pub(super) snapshot: String,
}

impl<'a> Packet<'a> {
    pub(super) fn new(
        db: &Connection,
        run: &'a Run,
        chat: &Conversation,
        floor: i64,
        last: i64,
    ) -> Result<Self> {
        // The turn opener rechecks the requesters' grants in this transaction.
        // Bind any task facts to this exact attempt, seat and room as well.
        conversation::channel::check_destination(db, &run.workspace_id, &chat.id, &run.agent_id)?;
        if !run.state.is_open()
            || !db
                .prepare_cached(
                    "SELECT 1 FROM runs r JOIN agents a ON a.id=r.agent_id AND a.workspace_id=r.workspace_id
                 WHERE r.id=? AND r.workspace_id=? AND r.conversation_id=? AND r.agent_id=?
                 AND r.task_id IS ? AND r.turn=? AND r.state=? AND a.state='active' AND NOT a.hidden",
                )?
                .exists(params![
                    run.id,
                    run.workspace_id,
                    chat.id,
                    run.agent_id,
                    run.task_id,
                    run.turn,
                    run.state.as_str()
                ])?
        {
            return Err(nothing_here());
        }
        let mut snapshot = format!(
            "[From Chausar] Current channel work in {}. Run {} is {}, turn {}.",
            word(&chat.id),
            word(&run.id),
            run.state.as_str(),
            run.turn
        );
        if let Some(id) = &run.task_id {
            let mut task = db.prepare_cached(
                "SELECT state,attempts FROM tasks WHERE id=?1 AND workspace_id=?2 AND run_id=?3 AND agent_id=?4
                 AND conversation_id=?5 AND about->>'$.type'='conversation' AND about->>'$.id'=?5
                 AND origin='channel-routing' AND parent_id IS NULL AND parent_run_id IS NULL
                 AND NOT EXISTS (SELECT 1 FROM task_set_aside WHERE id=?1 AND state<>'on_board')",
            )?;
            let (state, attempt): (crate::task::TaskState, u32) = task
                .query_row(params![id, run.workspace_id, run.id, run.agent_id, chat.id], |r| {
                    Ok((chausar_kernel::enum_col(r, "state")?, r.get("attempts")?))
                })
                .optional()?
                .ok_or_else(nothing_here)?;
            if state != crate::task::TaskState::Working {
                return Err(nothing_here());
            }
            snapshot += &format!(" Your task {} is {}. Attempt {attempt}.", word(id), state.as_str());
        }
        // Never include task titles (often the request itself), results, private
        // wait keys, other people's work, or instructions from another attempt.
        if !run.plan.is_empty() {
            let done = run.plan.iter().filter(|step| step.state == "done").count();
            snapshot += &format!(" {done} of {} plan steps done.", run.plan.len());
        }
        if !run.waiting.is_empty() {
            snapshot += &format!(" {} open waits.", run.waiting.len());
        }
        Ok(Self { run, floor, last, included: HashSet::new(), first_request: i64::MAX, snapshot })
    }

    pub(super) fn request(&mut self, db: &Connection, id: &str) -> Result<Message> {
        // A correction may join an independent turn after the original
        // request. Its own input is live, but the transcript still ends at
        // that request, before the other specialists' replies.
        let m = self.read(db, id, i64::MAX)?.ok_or_else(nothing_here)?;
        if m.seq > self.last
            && !db
                .prepare_cached(
                    "SELECT 1 FROM run_inputs WHERE run_id=? AND kind='message' AND ref=? AND turn IS NULL",
                )?
                .exists(params![self.run.id, id])?
        {
            return Err(nothing_here());
        }
        if matches!(self.run.actor, Actor::Owner | Actor::Person { .. })
            && m.sender != Sender::of(&self.run.actor)
        {
            return Err(nothing_here());
        }
        self.included.insert(id.to_owned());
        // Explicit passages are resolved at their checked revision by for_model.
        // Don't also replay the source message as a separate instruction.
        self.included.extend(message::quotes::references(&m.parts).map(|q| q.message_id.clone()));
        self.first_request = self.first_request.min(m.seq);
        Ok(m)
    }

    pub(super) fn source(&mut self, db: &Connection, id: &str) -> Result<Option<Message>> {
        if !self.included.insert(id.to_owned()) {
            return Ok(None);
        }
        self.read(db, id, self.last)
    }

    fn read(&self, db: &Connection, id: &str, through: i64) -> Result<Option<Message>> {
        let visible = db
            .prepare_cached(&format!(
                "SELECT 1 FROM messages WHERE id=? AND workspace_id=? AND conversation_id=?
             AND seq>? AND seq<=? AND state='complete' AND {}",
                message::AGENT_HISTORY
            ))?
            .exists(params![id, self.run.workspace_id, self.run.conversation_id, self.floor, through])?;
        if !visible {
            return Ok(None);
        }
        let m = message::get(db, id)?;
        if m.is_team_post() {
            return Ok(None);
        }
        Ok(Some(m.for_model(db)?))
    }

    pub(super) fn fill(
        self,
        db: &Connection,
        session: &Session,
        cut: i64,
        blocks: &mut Vec<String>,
        before_inputs: usize,
        facts: &[String],
    ) -> Result<Vec<Past>> {
        let mut room = Room::new(session);
        // A partial request could lose a correction, refusal or other condition.
        if !blocks.iter().all(|block| room.take(block)) {
            return Err(
                Error::invalid("That is too long for one message.").recovery("Attach it as a file instead.")
            );
        }
        // The live request has priority. Only include whole, marked facts,
        // leaving most of the remaining window for the transcript.
        let mut share = Room { chars: (room.chars / 4).min(4096), tokens: room.tokens / 4 };
        let mut at = before_inputs;
        for fact in facts {
            let marked = untrusted("shared memory for this chat only", fact);
            if share.take(&marked) && room.take(&marked) {
                blocks.insert(at, marked);
                at += 1;
            }
        }
        let chat = &self.run.conversation_id;
        let (summary, upto): (Option<String>, i64) = db.query_row(
            "SELECT summary,summary_upto FROM conversations WHERE id=? AND workspace_id=?",
            params![chat, self.run.workspace_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let mut history = Vec::new();
        let mut after = self.floor;
        if let Some(summary) =
            summary.filter(|s| !s.is_empty() && upto > self.floor && upto <= cut && upto < self.first_request)
        {
            // Reserve a quarter for recent messages, letting them use spare
            // summary space when compaction is behind or unavailable.
            let mut share = Room { chars: room.chars * 3 / 4, tokens: room.tokens * 3 / 4 };
            let marked = summary_text(&summary);
            let shown =
                if share.take(&marked) { Some(marked) } else { share.excerpt(&summary, summary_text) };
            if let Some(text) = shown {
                room.take(&text);
                history.push(Past { from_agent: false, text });
                after = upto;
            }
        }
        let mut recent = Vec::new();
        let mut meanwhile = Vec::new();
        let mut end = self.last;
        let mut dropped = false;
        // Read in small pages so one oversized exchange doesn't require
        // loading hundreds more just to find out that they won't fit.
        'pages: for _ in 0..MAX_MESSAGES / PAGE {
            let page = message::range(db, chat, after, end, PAGE + 1)?;
            dropped = page.len() > PAGE;
            for m in page.into_iter().rev().take(PAGE) {
                end = m.seq - 1;
                let new = m.seq > cut;
                if self.included.contains(&m.id)
                    || m.workspace_id != self.run.workspace_id
                    || m.state == MessageState::Writing
                    || m.is_team_post()
                    || new
                        && (m.run_id.as_deref() == Some(&self.run.id)
                            || m.sender == Sender::Chausar && !crate::heard::is_note(&m))
                {
                    continue;
                }
                let mine = m.sender.agent_id() == Some(&self.run.agent_id);
                let mut text = history_text(db, &m, mine && !new, false, false);
                if text.is_empty() {
                    continue;
                }
                if new && m.sender == Sender::Owner {
                    text = format!("The owner: {text}");
                }
                if new && meanwhile.is_empty() && !room.take(SINCE) {
                    dropped = true;
                    break 'pages;
                }
                let mut from_agent = mine && !new;
                let shortened = !room.take(&text);
                if shortened {
                    dropped = true;
                    if !recent.is_empty() || !meanwhile.is_empty() {
                        break 'pages;
                    }
                    let source = format!("partial channel message from {}", name_of(db, &m.sender));
                    let Some(short) = room.excerpt(&text, |s| untrusted(&source, s)) else {
                        break 'pages;
                    };
                    text = short;
                    room.take(&text);
                    from_agent = false;
                }
                if new {
                    meanwhile.push(text);
                } else {
                    recent.push(Past { from_agent, text });
                }
                if shortened {
                    break 'pages;
                }
            }
            if !dropped {
                break;
            }
        }
        if dropped && room.take(OMITTED) {
            if end > cut && !meanwhile.is_empty() {
                meanwhile.push(OMITTED.into());
            } else {
                history.push(Past { from_agent: false, text: OMITTED.into() });
            }
        }
        if !meanwhile.is_empty() {
            meanwhile.reverse();
            blocks.insert(before_inputs, format!("{SINCE}\n{}", meanwhile.join("\n\n")));
        }
        history.extend(recent.into_iter().rev());
        Ok(history)
    }
}
