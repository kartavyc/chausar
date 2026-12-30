//! One serialized stream per chat. Refresh the timer on new activity, never
//! replace a running job's input, and never defer a review requested by hand.
use super::batch::Batch;
use crate::{
    agent, background_review,
    conversation::{self, Conversation, ConversationKind, ConversationState},
    run::{Run, RunKind},
    skill::teach::{LearningLevel, level},
};
use chausar_kernel::{
    Actor, ById, Code, Ctx, DONE, Effect, Error, MINUTE, Ms, NewEvent, NewJob, Op, Result, Setup, Tx, base,
    new_id,
};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct ReviewTiming {
    /// 0 means off.
    turns: u8,
    /// 0 means off.
    idle_minutes: u8,
    archive: bool,
}
impl ReviewTiming {
    fn valid(&self) -> bool {
        matches!(self.turns, 0 | 10 | 20 | 40) && matches!(self.idle_minutes, 0 | 10 | 15 | 30 | 60)
    }
    fn of(settings: &Value) -> Self {
        // Owners who haven't changed anything keep the ten minute idle rule.
        if settings["review_timing"].is_null() {
            return Self { turns: 0, idle_minutes: 10, archive: false };
        }
        serde_json::from_value(settings["review_timing"].clone()).ok().filter(Self::valid).unwrap_or(Self {
            turns: 0,
            idle_minutes: 0,
            archive: false,
        })
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetReviewTiming {
    expected: ReviewTiming,
    timing: ReviewTiming,
}

#[derive(Deserialize, Serialize, Default)]
pub(super) struct Request {
    pub conversation_id: String,
    #[serde(default)]
    pub through: Option<i64>,
    #[serde(default)]
    pub revision: Value,
    #[serde(default)]
    pub archive: bool,
    #[serde(default)]
    pub exact: Option<String>,
    #[serde(default)]
    pub review: Option<String>,
    /// Exact batch requested before clearing, under the saved review budget.
    #[serde(default)]
    pub lower_cost: bool,
}

fn lane(id: &str) -> String {
    format!("learn:{id}")
}

fn schedule(
    tx: &Tx,
    c: &Conversation,
    w: &base::Workspace,
    at: Ms,
    exact: Option<String>,
    lower_cost: bool,
) -> Result<()> {
    let lane = lane(&c.id);
    let review = background_review::stamp(tx, &c.workspace_id, &c.agent_ids[0], &c.id)?;
    if exact.is_none() && review.is_none() {
        return Ok(());
    }
    let request = Request {
        conversation_id: c.id.clone(),
        through: Some(conversation::last_seq(tx, &c.id)?),
        revision: w.settings["learning_revision"].clone(),
        archive: c.state == ConversationState::Archived,
        exact,
        review,
        lower_cost,
    };
    let payload = serde_json::to_value(&request)?;
    // A previous release used only dedupe, with no lane. Adopt its pending
    // timer rather than leaving it at the first reply's deadline.
    let renewed = tx.execute(
        "UPDATE jobs SET run_at=?1,payload=?2,lane=?3,updated_at=?4
          WHERE (lane=?3 OR dedupe=?3) AND workspace_id=?5 AND kind='agents.learn' AND state='queued'
          AND json_extract(payload,'$.exact') IS NULL",
        params![at, payload.to_string(), lane, tx.now, c.workspace_id],
    )?;
    if renewed == 0 {
        tx.enqueue(
            NewJob::new(&c.workspace_id, "agents.learn", payload).at(at).lane(lane).attempts(1).priority(-5),
        )?;
    }
    Ok(())
}

fn direct(c: &Conversation) -> bool {
    c.kind == ConversationKind::Direct
        && c.origin != "history_import"
        && !crate::queue::openai::private(&c.origin)
        && c.agent_ids.len() == 1
}
pub(super) fn enabled(w: &base::Workspace) -> bool {
    w.state == base::WorkspaceState::Active && level(&w.settings) == LearningLevel::Suggest
}
pub(super) fn available(db: &Connection, c: &Conversation, archive: bool) -> Result<bool> {
    Ok(c.active.is_empty() && c.queued == 0 && valid_scope(db, c, archive)?)
}

pub(super) fn valid_scope(db: &Connection, c: &Conversation, archive: bool) -> Result<bool> {
    let state = if archive { ConversationState::Archived } else { ConversationState::Open };
    if !direct(c) || c.state != state || crate::queue::openai::private_chat(db, &c.id)? {
        return Ok(false);
    }
    Ok(agent::in_workspace(db, &c.workspace_id, &c.agent_ids[0])
        .is_ok_and(|a| a.state == agent::AgentState::Active))
}

pub fn consider(tx: &Tx, run: &Run) -> Result<()> {
    let w = base::workspace(tx, &run.workspace_id)?;
    if !enabled(&w) || run.actor != Actor::Owner {
        tx.execute(
            "UPDATE conversations SET learned_upto=max(learned_upto,?) WHERE id=?",
            params![conversation::last_seq(tx, &run.conversation_id)?, run.conversation_id],
        )?;
        return Ok(());
    }
    if run.kind != RunKind::Chat || run.task_id.is_some() || run.parent_run_id.is_some() {
        return Ok(());
    }
    let timing = ReviewTiming::of(&w.settings);
    if timing.turns == 0 && timing.idle_minutes == 0 {
        return Ok(());
    }
    let c = conversation::in_workspace(tx, &w.id, &run.conversation_id)?;
    if !direct(&c) || c.state != ConversationState::Open || crate::queue::openai::private_chat(tx, &c.id)? {
        return Ok(());
    }
    let reached = timing.turns > 0 && Batch::next(tx, &c, i64::MAX)?.reaches(timing.turns);
    if reached || timing.idle_minutes > 0 {
        let at = if reached { tx.now } else { tx.now + i64::from(timing.idle_minutes) * MINUTE };
        schedule(tx, &c, &w, at, None, false)?;
    }
    Ok(())
}

pub fn archived(tx: &Tx, ws: &str, id: &str) -> Result<()> {
    let w = base::workspace(tx, ws)?;
    if enabled(&w) && ReviewTiming::of(&w.settings).archive {
        let c = conversation::in_workspace(tx, ws, id)?;
        if available(tx, &c, true)? {
            schedule(tx, &c, &w, tx.now, None, false)?;
        }
    }
    Ok(())
}

pub(super) fn due(w: &base::Workspace, c: &Conversation, r: &Request, b: &Batch, now: Ms) -> Option<Ms> {
    let t = ReviewTiming::of(&w.settings);
    if r.archive {
        return t.archive.then_some(now);
    }
    if r.exact.is_some() || b.reaches(t.turns) {
        return Some(now);
    }
    (t.idle_minutes > 0).then_some(c.last_at + i64::from(t.idle_minutes) * MINUTE)
}

fn owner(c: &Ctx) -> Result<&str> {
    if c.actor != Actor::Owner {
        return Err(Error::new(Code::Denied, "Only the owner can review learning."));
    }
    c.workspace()
}
fn settings(c: &Ctx, i: SetReviewTiming) -> Result<base::Workspace> {
    let ws = owner(c)?;
    if !i.timing.valid() {
        return Err(Error::invalid("Choose a listed review interval."));
    }
    c.write(|tx| {
        let mut w = base::workspace(tx, ws)?;
        if !enabled(&w) || ReviewTiming::of(&w.settings) != i.expected {
            return Err(Error::conflict("Learning changed. Check the current setting and try again."));
        }
        if i.expected == i.timing {
            return Ok(w);
        }
        w.settings["review_timing"] = json!(i.timing);
        w.settings["learning_revision"] = json!(new_id("learn"));
        tx.execute(
            "UPDATE workspaces SET settings=?,updated_at=? WHERE id=?",
            params![w.settings.to_string(), tx.now, ws],
        )?;
        tx.emit(NewEvent::new(ws, "workspaces", "updated", ws, json!({})))?;
        base::workspace(tx, ws)
    })
}

#[derive(Serialize, JsonSchema)]
struct LearningReview {
    #[serde(skip_serializing_if = "Option::is_none")]
    before_clear: Option<background_review::ClearReview>,
    replies: usize,
    key: Option<String>,
    provider_id: Option<String>,
    model: Option<String>,
    busy: bool,
    pending: bool,
    reviewed_at: Option<Ms>,
}

fn status(db: &Connection, ctx: &Ctx, w: &base::Workspace, c: &Conversation) -> Result<LearningReview> {
    if !enabled(w) || !direct(c) || c.state != ConversationState::Open {
        return Err(Error::new(Code::NotAllowedNow, "Choose an open one-to-one chat with learning enabled."));
    }
    let busy = !available(db, c, false)?;
    let pending: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM jobs WHERE workspace_id=?1 AND kind='agents.learn'
          AND (lane=?2 OR dedupe=?2)
          AND (state='running' OR (state='queued' AND json_extract(payload,'$.exact') IS NOT NULL)))",
        params![w.id, lane(&c.id)],
        |r| r.get(0),
    )?;
    let reviewed_at = db.query_row(
        "SELECT max(updated_at) FROM jobs WHERE workspace_id=? AND kind='agents.learn'
          AND lane=? AND state='done' AND json_extract(result,'$.reviewed')=1",
        params![w.id, lane(&c.id)],
        |r| r.get(0),
    )?;
    let b = Batch::next(db, c, i64::MAX)?;
    let key = if !busy && !pending && b.count() > 0 {
        Some(b.key(&w.settings["learning_revision"])?)
    } else {
        None
    };
    let before_clear = match &key {
        Some(key) => {
            let source =
                chausar_providers::Choice { provider_id: b.provider(), model: b.model(), effort: None };
            background_review::before_clear(db, ctx, &c.agent_ids[0], &c.id, &source, key)?
        }
        None => None,
    };
    Ok(LearningReview {
        before_clear,
        replies: b.count(),
        key,
        provider_id: b.provider(),
        model: b.model(),
        busy,
        pending,
        reviewed_at,
    })
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReviewChat {
    /// Use the separately confirmed, budgeted choice with its own preview key.
    #[serde(default)]
    lower_cost: bool,
    id: String,
    key: String,
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::new(Effect::Admin, "skills.set_review_timing", "Choose when to review chats for learning")
            .ui_only(),
        |c: Ctx, i: SetReviewTiming| async move { settings(&c, i) },
    );
    s.ops.add(
        Op::read("skills.review_status", "See which replies are ready for learning").ui_only(),
        |c: Ctx, i: ById| async move {
            let ws = owner(&c)?;
            c.read(|db| {
                status(db, &c, &base::workspace(db, ws)?, &conversation::in_workspace(db, ws, &i.id)?)
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "skills.review_chat", "Review completed replies for learning").ui_only(),
        |c: Ctx, i: ReviewChat| async move {
            let ws = owner(&c)?;
            c.write(|tx| {
                let w = base::workspace(tx, ws)?;
                let conv = conversation::in_workspace(tx, ws, &i.id)?;
                let preview = status(tx, &c, &w, &conv)?;
                let expected = if i.lower_cost {
                    preview.before_clear.and_then(|pick| pick.key)
                } else {
                    preview.key.clone()
                };
                if expected.as_ref() != Some(&i.key) {
                    return Err(Error::conflict(
                        "These replies changed or a review has started. Check the chat again.",
                    ));
                }
                schedule(tx, &conv, &w, tx.now, preview.key, i.lower_cost)?;
                Ok(DONE)
            })
        },
    );
}
