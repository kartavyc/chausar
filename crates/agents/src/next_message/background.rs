//! Consent belongs to this engine, workspace and chat. A fresh revision on
//! every opt-in prevents an off/on cycle from reviving old work.
use super::{SuggestNext, current_in, owner, suggest};
use crate::{
    background_review,
    conversation::{self, ConversationKind, ConversationState},
    forget,
    message::{self, NewMessage},
    run::{Run, RunKind},
    types::{Part, Sender},
};
use chausar_kernel::{
    Actor, Ctx, DONE, Effect, Error, JobCtx, JobHandler, MINUTE, Ms, NewEvent, NewJob, Op, Outcome, Result,
    Setup, Tx, base, new_id,
};
use chausar_providers::Resolved;
use rusqlite::{Connection, OptionalExtension};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::Duration,
};

const JOB: &str = "agents.suggest";

fn key(ws: &str, chat: &str) -> String {
    // Settings events are engine-wide. Don't publish a chat or workspace id.
    format!("agents.suggestions.{}", hex::encode(Sha256::digest(format!("{ws}\0{chat}"))))
}

fn revision(db: &Connection, ws: &str, chat: &str) -> Result<Option<String>> {
    Ok(base::setting(db, &key(ws, chat))?.and_then(|v| v.as_str().map(str::to_owned)))
}

pub(crate) fn invalidate_chat(tx: &Tx, ws: &str, chat: &str) -> Result<()> {
    if revision(tx, ws, chat)?.is_some() {
        base::set_setting(tx, &key(ws, chat), &json!(new_id("suggest")))?;
        tx.emit(NewEvent::new(ws, "chat_suggestions", "changed", chat, json!({})))?;
    }
    Ok(())
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetSuggestions {
    conversation_id: String,
    enabled: bool,
}

#[derive(Serialize, JsonSchema)]
struct ChatSuggestion {
    enabled: bool,
    text: Option<String>,
}

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct Request {
    pub(super) input: SuggestNext,
    revision: Option<String>,
    mark: i64,
    #[serde(default)]
    pub(super) review: Option<String>,
    #[serde(default)]
    pub(super) client: Option<String>,
}

impl Request {
    pub(super) fn manual(c: &Ctx, input: SuggestNext) -> Result<Self> {
        Ok(Self { input, revision: None, mark: c.read(forget::mark)?, review: None, client: None })
    }

    pub(super) fn valid(&self, db: &Connection, ws: &str, posted: Option<&str>) -> Result<bool> {
        Ok((self.revision.is_none() || revision(db, ws, &self.input.conversation_id)? == self.revision)
            && !forget::since(db, ws, self.mark)?
            // Deleting an intervening message must not revive an earlier offer.
            && !db.prepare_cached(
                "SELECT 1 FROM events WHERE workspace_id=? AND seq>? AND topic='messages'
                 AND kind='created' AND json_extract(data,'$.conversation_id')=? AND entity_id IS NOT ?",
            )?.exists(rusqlite::params![ws, self.mark, self.input.conversation_id, posted])?)
    }
}

/// Runs inside the transaction that completes the reply. Never backfill a
/// turn when opening a chat, opting in or starting the engine.
pub(crate) fn consider(tx: &Tx, run: &Run, client: &Resolved) -> Result<()> {
    if run.kind != RunKind::Chat
        || run.actor != Actor::Owner
        || run.task_id.is_some()
        || run.parent_run_id.is_some()
        || !run.tried.is_empty()
    {
        return Ok(());
    }
    let (ws, chat) = (&run.workspace_id, &run.conversation_id);
    let Some(revision) = revision(tx, ws, chat)? else { return Ok(()) };
    let Some(review) = background_review::stamp(tx, ws, &run.agent_id, chat)? else { return Ok(()) };
    let caps = client.runtime.capabilities();
    if caps.sessions || caps.executes {
        return Ok(());
    }
    let ids = tx
        .query_row(
            "SELECT q.id, a.id FROM messages a JOIN messages q ON q.seq=(
            SELECT max(seq) FROM messages WHERE conversation_id=?1 AND seq<a.seq)
         WHERE a.conversation_id=?1 AND a.run_id=?2 AND a.turn=?3 AND a.sender='agent'
           AND q.sender='owner' AND a.seq=(SELECT max(seq) FROM messages WHERE conversation_id=?1)
           AND NOT EXISTS(SELECT 1 FROM run_inputs i WHERE i.run_id=a.run_id
             AND (i.kind<>'message' OR i.ref IS NOT q.id OR i.turn IS NOT a.turn))",
            rusqlite::params![chat, run.id, run.turn],
            |r| {
                Ok(SuggestNext { conversation_id: chat.clone(), question_id: r.get(0)?, reply_id: r.get(1)? })
            },
        )
        .optional()?;
    if let Some(input) = ids {
        let request = Request {
            input,
            revision: Some(revision),
            mark: forget::mark(tx)?,
            review: Some(review),
            client: Some(background_review::source_key(client, chat)),
        };
        tx.enqueue(
            NewJob::new(ws, JOB, json!(request))
                .lane(format!("{JOB}:{ws}"))
                .dedupe(format!("suggest:{}", run.id))
                .attempts(1)
                .priority(-5),
        )?;
    }
    Ok(())
}

// Only the latest offer per chat, bounded across the engine. Only separately
// authorized chat messages survive a restart.
#[derive(Default, Clone)]
struct Offers(Arc<Mutex<VecDeque<Offer>>>);

#[derive(Clone)]
struct Offer {
    request: Request,
    text: Option<String>,
    posted: Option<String>,
    at: Ms,
    notified: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ClaimNotice {
    conversation_id: String,
}

impl Offers {
    fn read(&self, c: &Ctx, i: SuggestNext) -> Result<ChatSuggestion> {
        let ws = owner(c)?;
        let enabled = c.read(|db| {
            conversation::in_workspace(db, ws, &i.conversation_id)?;
            Ok(revision(db, ws, &i.conversation_id)?.is_some())
        })?;
        let mut result = ChatSuggestion { enabled, text: None };
        if enabled {
            let offer = self
                .0
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .find(|o| o.request.input == i)
                .cloned();
            if let Some(Offer { request, text: Some(text), .. }) = offer
                && let Some(review) = &request.review
                && c.read(|db| {
                    let Some(pair) = current_in(db, c, &request, None)? else { return Ok(false) };
                    background_review::allowed(db, c, ws, &pair.agent, &i.conversation_id, review, false)
                })?
            {
                result.text = Some(text);
            }
        }
        Ok(result)
    }

    fn claim_notice(&self, c: &Ctx, i: ClaimNotice) -> Result<bool> {
        let ws = owner(c)?;
        let offer = self
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|o| {
                o.request.input.conversation_id == i.conversation_id
                    && !o.notified
                    && (0..2 * MINUTE).contains(&(c.k.now() - o.at))
            })
            .cloned();
        let Some(offer) = offer else { return Ok(false) };
        let request = &offer.request;
        let Some(review) = &request.review else { return Ok(false) };
        c.write(|tx| {
            if conversation::alert_pause::paused(tx, &i.conversation_id, "owner", tx.now)? {
                return Ok(false);
            }
            if let Some(id) = &offer.posted
                && !tx.prepare_cached("SELECT 1 FROM messages WHERE id=?")?.exists([id])?
            {
                return Ok(false);
            }
            let Some(pair) = current_in(tx, c, request, offer.posted.as_deref())? else { return Ok(false) };
            if !background_review::allowed(tx, c, ws, &pair.agent, &i.conversation_id, review, true)? {
                return Ok(false);
            }
            let mut offers = self.0.lock().unwrap_or_else(|e| e.into_inner());
            let Some(found) = offers.iter_mut().find(|o| !o.notified && o.request.input == request.input)
            else {
                return Ok(false);
            };
            found.notified = true;
            Ok(true)
        })
    }
}

#[async_trait::async_trait]
impl JobHandler for Offers {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let request = job.payload::<Request>()?;
        let Some(review) = &request.review else { return Outcome::done() };
        if request.client.is_none() || request.revision.is_none() || job.job.attempts > 1 {
            return Outcome::done();
        }
        let ws = job.workspace()?;
        let chat = &request.input.conversation_id;
        job.step("sample", || async {
            if let Ok(Ok(Some(suggestion))) =
                tokio::time::timeout(Duration::from_secs(60), suggest(&job, &request)).await
            {
                let offer = job.write(|tx| {
                    if job.cancel.is_cancelled() {
                        return Ok(None);
                    }
                    let Some(pair) = current_in(tx, &job, &request, None)? else { return Ok(None) };
                    let Some(post) =
                        background_review::suggestion_delivery(tx, &job, ws, &pair.agent, chat, review)?
                    else {
                        return Ok(None);
                    };
                    let (posted, text) = if post {
                        // The reader-only part carries no tool, action or approval, and
                        // its created event cannot trigger a workflow.
                        let sender = Sender::Agent { agent_id: pair.agent };
                        let mut message = NewMessage::new(
                            ws,
                            chat,
                            &sender,
                            vec![Part::AutomatedUpdate {
                                attention: None,
                                sender_name: "Follow-up suggestion".into(),
                                text: suggestion.text,
                            }],
                        );
                        message.provenance = suggestion.by;
                        (Some(message::insert(tx, message)?), None)
                    } else {
                        (None, Some(suggestion.text))
                    };
                    Ok(Some(Offer { request: request.clone(), text, posted, at: tx.now, notified: false }))
                })?;
                if let Some(offer) = offer {
                    {
                        let mut offers = self.0.lock().unwrap_or_else(|e| e.into_inner());
                        offers.retain(|o| o.request.input.conversation_id != *chat);
                        offers.push_front(offer);
                        offers.truncate(128);
                    }
                    job.write(|tx| {
                        tx.emit(NewEvent::new(ws, "chat_suggestions", "ready", chat, json!({})))?;
                        Ok(())
                    })?;
                }
            }
            Ok(())
        })
        .await?;
        Outcome::done()
    }
}

pub(super) fn register(s: &mut Setup) {
    let offers = Offers::default();
    s.job(JOB, offers.clone());
    let notices = offers.clone();
    s.ops.add(
        Op::write("agents.background_review_notice", "Show a private review notice").ui_only(),
        move |c: Ctx, i: ClaimNotice| {
            let notices = notices.clone();
            async move { notices.claim_notice(&c, i) }
        },
    );
    s.ops.add(
        Op::read("conversations.suggestion", "See a suggested follow-up question").ui_only(),
        move |c: Ctx, i: SuggestNext| {
            let offers = offers.clone();
            async move { offers.read(&c, i) }
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "conversations.set_suggestions", "Change automatic follow-up suggestions")
            .ui_only(),
        |c: Ctx, i: SetSuggestions| async move {
            let ws = owner(&c)?;
            let chat = &i.conversation_id;
            c.write(|tx| {
                let c = conversation::in_workspace(tx, ws, chat)?;
                if i.enabled
                    && (c.kind != ConversationKind::Direct
                        || c.state != ConversationState::Open
                        || c.agent_ids.len() != 1
                        || c.origin == "history_import")
                {
                    return Err(Error::invalid("Choose an open one-to-one chat."));
                }
                if revision(tx, ws, chat)?.is_some() == i.enabled {
                    return Ok(DONE);
                }
                let value = i.enabled.then(|| new_id("suggest"));
                base::set_setting(tx, &key(ws, chat), &json!(value))?;
                tx.emit(NewEvent::new(ws, "chat_suggestions", "changed", chat, json!({})))?;
                Ok(DONE)
            })
        },
    );
}
