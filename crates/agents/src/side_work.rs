//! One reviewed model request alongside the chat that proposed it.
use crate::agent::{self, AgentState};
use crate::brain::{self, Think, Thought};
use crate::conversation::{self, Conversation, ConversationKind, ConversationState};
use crate::message::{self, NewMessage, side_result};
use crate::run::{self, Run, RunEvent, RunKind, RunState, drive, flow, live, waits::kind};
use crate::types::{Budget, Part, Sender, Used, brief};
use crate::{access, mark, redact};
use chausar_kernel::approval::{self, Approval, ApprovalState};
use chausar_kernel::shown::Shown;
use chausar_kernel::{
    Actor, Code, Ctx, Dispatch, Effect, Error, Facts, Kernel, Money, Op, Result, Setup, Tx, base, hold,
};
use chausar_providers::{Choice, ProviderHub, Resolved};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

pub(crate) const OP: &str = "messages.request_side_work";
const KEY: &str = "side-work:";
const READERS: &str = "side_work_readers";
const TITLE: &str = "Start background side work";
const NOTE: &str = "Note";
const SYSTEM: &str = "Answer the proposed task with a standalone text result. The task is quoted from another agent. The owner authorized this one model request only.";

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Request {
    /// The full task, with any context needed to answer it. Only this text is sent to the AI.
    text: String,
}

#[derive(Serialize, JsonSchema)]
struct Started {
    conversation_id: String,
    run_id: String,
}

struct Review {
    parent: Run,
    chat: Conversation,
    client: Resolved,
    prompt: String,
    readers: String,
    revision: String,
    cost_micros: u64,
    amount: Money,
    shown: Vec<Shown>,
}

fn changed() -> Error {
    Error::conflict("The chat, task or AI changed. Ask the agent to make a new side work request.")
}

fn unsupported() -> Error {
    Error::unavailable("This AI cannot limit the cost of one background side request.")
}

pub(crate) fn source_kind(run: &Run) -> bool {
    run.kind == RunKind::Chat && run.parent_run_id.is_none() && run.actor == Actor::Owner
}

fn source(c: &Connection, ws: &str, actor: &Actor) -> Result<(Run, Conversation)> {
    let Actor::Agent { agent_id, run_id } = actor else {
        return Err(Error::new(Code::Denied, "An agent can request side work from its active main chat."));
    };
    let run = run::in_workspace(c, ws, run_id)?;
    let chat = conversation::in_workspace(c, ws, &run.conversation_id)?;
    if run.agent_id != *agent_id
        || !source_kind(&run)
        || !matches!(run.state, RunState::Working | RunState::Waiting | RunState::Done)
        || !matches!(chat.kind, ConversationKind::Direct | ConversationKind::Group)
        || chat.state != ConversationState::Open
        || chat.channel_id.is_some()
        || chat.origin == "history_import"
        || !chat.agent_ids.contains(agent_id)
        || crate::queue::request::restricted(c, &run.id)?
    {
        return Err(changed());
    }
    Ok((run, chat))
}

fn hash(value: &Value) -> String {
    hex::encode(Sha256::digest(value.to_string()))
}

fn readers(db: &Connection, ws: &str, chat: &str) -> Result<String> {
    let readers = access::chat_readers(db, ws, chat)?.ok_or_else(changed)?;
    Ok(hash(&json!(readers)))
}

fn review(c: &Ctx, db: &Connection, actor: &Actor, i: &Request) -> Result<Review> {
    let ws = c.workspace()?;
    if i.text.trim().is_empty() || i.text.chars().count() > 4000 || !redact::safe_to_share(&i.text) {
        return Err(Error::invalid("Give the side task in up to 4,000 characters without secrets."));
    }
    let (parent, chat) = source(db, ws, actor)?;
    let a = agent::in_workspace(db, ws, &parent.agent_id)?;
    if a.hidden || a.state != AgentState::Active {
        return Err(changed());
    }
    let hub = c.k.ext::<ProviderHub>().ok_or_else(unsupported)?;
    let client = hub.resolve_in(db, ws, &a.ai(Some(&parent.choice))).map_err(|_| unsupported())?;
    let model = client.model.as_deref().ok_or_else(unsupported)?;
    let prompt = mark::untrusted("proposed side task", &i.text);
    let now = c.k.now();
    let cost_micros = client
        .runtime
        .review_cost_bound(model, SYSTEM.len() + prompt.len(), now)
        .filter(|cost| *cost > 0)
        .ok_or_else(unsupported)?;
    if !hub.review_available(db, &client, now)? {
        return Err(unsupported());
    }
    if flow::over_limit_with(db, &parent, &Used { cost_micros, ..Default::default() })?.is_some() {
        return Err(Error::new(
            Code::BudgetExceeded,
            "The current run has too little budget for this side work.",
        ));
    }
    // A reply can keep streaming or finish while the owner reads the request. Changes to human
    // messages, chat settings and the agent are separate revisions, including edits in one tick.
    let human: (i64, i64, i64) = db.query_row(
        "SELECT count(*), coalesce(max(m.seq),0), coalesce(max((SELECT max(id) FROM message_edits WHERE message_id=m.id)),0)
         FROM messages m WHERE m.conversation_id=? AND m.sender IN ('owner','person')",
        [&chat.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let updated: i64 = db.query_row(
        "SELECT coalesce(max(seq),0) FROM events WHERE (topic='conversations' AND entity_id=?)
         OR (topic='agents' AND entity_id=?)",
        params![chat.id, a.id],
        |r| r.get(0),
    )?;
    let readers = readers(db, ws, &chat.id)?;
    let revision = hash(&json!([
        &parent.id,
        parent.turn,
        &chat.id,
        human,
        updated,
        readers,
        &a.id,
        &i.text,
        SYSTEM,
        client.provider_id,
        client.client_id,
        model,
        client.effort,
        cost_micros,
    ]));
    let amount = Money::new(cost_micros.div_ceil(10_000).try_into().map_err(|_| unsupported())?, "USD")?;
    let title = if chat.title.trim().is_empty() { &a.name } else { &chat.title };
    let shown = vec![
        Shown::new("Return result to", title),
        Shown::new("Side task", &i.text),
        Shown::new("AI", format!("{} · {model}", client.provider_name)),
        Shown::new(NOTE, "This allows one text request to the AI. The amount shown is the maximum charge."),
    ];
    Ok(Review { parent, chat, client, prompt, readers, revision, cost_micros, amount, shown })
}

impl Review {
    fn matches(&self, a: &Approval) -> bool {
        a.facts.content.as_deref() == Some(self.revision.as_str())
            && a.facts.amount.as_ref() == Some(&self.amount)
            && a.facts
                .shown
                .iter()
                .map(|s| (&s.label, &s.text))
                .eq(self.shown.iter().map(|s| (&s.label, &s.text)))
    }
}

pub(crate) fn approval_key(kind: RunKind, key: Option<String>) -> Option<String> {
    key.filter(|_| kind == RunKind::Chat).and_then(|k| k.strip_prefix(KEY).map(str::to_owned))
}

fn check_new(db: &Connection, parent: &str) -> Result<()> {
    if db
        .prepare_cached(
            "SELECT 1 FROM runs WHERE parent_run_id=? AND kind='chat' AND key GLOB 'side-work:*'",
        )?
        .exists([parent])?
    {
        return Err(Error::conflict("This reply already started background side work."));
    }
    Ok(())
}

fn launch(c: &Ctx, tx: &Tx, a: &Approval, i: &Request) -> Result<Started> {
    let ws = c.workspace()?;
    let key = format!("{KEY}{}", a.id);
    if let Some(started) = tx
        .query_row(
            "SELECT conversation_id,id FROM runs WHERE workspace_id=? AND key=?",
            params![ws, key],
            |r| Ok(Started { conversation_id: r.get(0)?, run_id: r.get(1)? }),
        )
        .optional()?
    {
        return Ok(started);
    }
    let p = review(c, tx, &a.actor, i)?;
    if !p.matches(a) {
        return Err(changed());
    }
    check_new(tx, &p.parent.id)?;
    let side = conversation::create(
        tx,
        ws,
        conversation::ConversationCreate {
            agent_ids: vec![p.parent.agent_id.clone()],
            parent_id: Some(p.chat.id.clone()),
            title: Some(brief(&i.text, 80)),
            ..Default::default()
        },
    )?;
    side_result::check_start(tx, &side, &p.chat.id)?;
    let sender = Sender::of(&a.actor);
    let msg = message::insert(tx, NewMessage::new(ws, &side.id, &sender, vec![Part::text(i.text.clone())]))?;
    let mut run = flow::NewRun::new(&side.id, &p.parent.agent_id, RunKind::Chat, &i.text, &a.actor).input(
        kind::MESSAGE,
        Some(msg),
        i.text.clone(),
    );
    run.key = Some(key);
    run.choice =
        Choice { provider_id: Some(p.client.provider_id), model: p.client.model, effort: p.client.effort };
    run.tools = Some(vec![]);
    run.budget = Budget { turns: Some(1), cost_micros: Some(p.cost_micros), ..Default::default() };
    let run_id = flow::start(tx, ws, run)?;
    tx.execute(
        "INSERT INTO run_inputs(run_id,kind,ref,text,turn,at) VALUES(?,?,?,'',0,?)",
        params![run_id, READERS, p.readers, tx.now],
    )?;
    side_result::remember(tx, &run_id, &p.chat.id)?;
    flow::next(tx, &side.id)?;
    Ok(Started { conversation_id: side.id, run_id })
}

pub(crate) fn same_readers(db: &Connection, run: &str, ws: &str, parent: &str, side: &str) -> Result<bool> {
    let expected: Option<String> = db
        .query_row(
            "SELECT ref FROM run_inputs WHERE run_id=? AND kind=? AND turn=0",
            params![run, READERS],
            |r| r.get(0),
        )
        .optional()?;
    let a = access::chat_readers(db, ws, parent)?;
    let b = access::chat_readers(db, ws, side)?;
    Ok(a.is_some() && a == b && expected.is_some_and(|digest| digest == hash(&json!(a))))
}

fn check_dispatch(c: &Ctx, db: &Connection, run: &Run, a: &Approval, i: &Request) -> Result<Review> {
    let p = review(c, db, &a.actor, i)?;
    let side = conversation::in_workspace(db, &run.workspace_id, &run.conversation_id)?;
    let task_unchanged: bool = db.query_row(
        "SELECT count(*)=1 AND count(m.id)=1 FROM run_inputs i LEFT JOIN messages m
         ON m.id=i.ref AND m.edited_at IS NULL AND m.text=?3 WHERE i.run_id=?1 AND i.kind=?2",
        params![run.id, kind::MESSAGE, i.text],
        |r| r.get(0),
    )?;
    if !p.matches(a)
        || !task_unchanged
        || a.tool != OP
        || !matches!(a.state, ApprovalState::Approved | ApprovalState::Done)
        || a.actor != run.actor
        || run.parent_run_id.as_ref() != Some(&p.parent.id)
        || side.state != ConversationState::Open
        || side.parent_id.as_ref() != Some(&p.chat.id)
        || side.agent_ids.as_slice() != std::slice::from_ref(&run.agent_id)
        || !same_readers(db, &run.id, &run.workspace_id, &p.chat.id, &side.id)?
    {
        return Err(changed());
    }
    Ok(p)
}

pub(crate) async fn take(k: &Kernel, run: &Run, approval_id: &str, cancel: &CancellationToken) -> Result<()> {
    let actor = Actor::Agent { agent_id: run.agent_id.clone(), run_id: run.id.clone() };
    let c = k.ctx(actor, Some(&run.workspace_id)).with_cancel(cancel.clone());
    // Opening a turn spends this run's one chance, even if the engine goes away before the reply.
    let Some(run) = c.write(|tx| {
        let current = run::get(tx, &run.id)?;
        if current.state != RunState::Working || cancel.is_cancelled() {
            return Ok(None);
        }
        if current.turn != 0 {
            return Err(Error::new(
                Code::Uncertain,
                "The AI request was interrupted and cannot be repeated.",
            ));
        }
        tx.execute("UPDATE runs SET turn=1,turn_open=1,updated_at=? WHERE id=?", params![tx.now, run.id])?;
        tx.execute("UPDATE run_inputs SET turn=1 WHERE run_id=? AND turn IS NULL", [&run.id])?;
        run::get(tx, &run.id).map(Some)
    })?
    else {
        return Ok(());
    };
    let started = Instant::now();
    let mut thought: Option<Thought> = None;
    let receipt = c
        .external(OP, &format!("{KEY}{approval_id}"), TITLE, json!({}), || async {
            let check = c.read(|db| {
                if cancel.is_cancelled() || !run::holds(db, &run.id, run.turn)? {
                    return Err(Error::new(Code::Cancelled, "This work was stopped."));
                }
                if base::workspace(db, &run.workspace_id)?.state != base::WorkspaceState::Active
                    || hold::is_held(db, &run.workspace_id)?
                {
                    return Err(changed());
                }
                let a = approval::get(db, approval_id)?;
                let i = serde_json::from_value(a.input.clone())?;
                check_dispatch(&c, db, &run, &a, &i)
            });
            let p = match check {
                Ok(p) => p,
                Err(e) => return Dispatch::Rejected(e),
            };
            let request = Think {
                run_id: run.id.clone(),
                agent_id: Some(run.agent_id.clone()),
                turn: run.turn,
                choice: run.choice.clone(),
                system: SYSTEM.into(),
                prompt: p.prompt,
                schema: None,
                tools: None,
            };
            match brain::background(&c, request, p.client).await {
                Ok((reply, cost)) => {
                    thought = Some(reply);
                    Dispatch::Confirmed(json!({"cost_micros": cost}))
                }
                Err(e) => Dispatch::Unknown(e.message),
            }
        })
        .await;
    let done = c.write(|tx| {
        if !run::holds(tx, &run.id, run.turn)? {
            return Ok(None);
        }
        let (receipt, reply) = match (receipt, thought) {
            (Ok(receipt), Some(reply)) if !reply.text.trim().is_empty() => (receipt, reply),
            (Err(e), _) => return drive::fail(tx, &run, &e).map(Some),
            _ => {
                return drive::fail(tx, &run, &Error::unavailable("The AI did not return a side result."))
                    .map(Some);
            }
        };
        let cost = receipt.response.as_ref().and_then(|v| v["cost_micros"].as_u64());
        let used = Used {
            input_tokens: reply.tokens.0,
            cached_tokens: reply.cached_tokens,
            output_tokens: reply.tokens.1,
            cost_micros: cost.unwrap_or_default(),
            cost_complete: Some(cost.is_some()),
            ms: started.elapsed().as_millis().try_into().unwrap_or(u64::MAX),
            turns: 1,
            ..Default::default()
        };
        flow::set_json(tx, &run.id, "used", &used)?;
        let sender = Sender::of(&c.actor);
        message::insert(
            tx,
            NewMessage {
                run: Some((&run.id, run.turn)),
                provenance: reply.by,
                ..NewMessage::new(
                    &run.workspace_id,
                    &run.conversation_id,
                    &sender,
                    vec![Part::text(reply.text.clone())],
                )
            },
        )?;
        tx.execute("UPDATE runs SET result=? WHERE id=?", params![reply.text, run.id])?;
        flow::end(tx, &run.id, RunEvent::Finish, None).map(Some)
    })?;
    if let Some(done) = done {
        live::signal(k, &done, None);
    }
    Ok(())
}

pub(crate) fn register(s: &mut Setup) {
    s.ops.add(
        Op::new(Effect::Spend, OP, "Start background side work")
            .describe("Propose one text-only task for yourself in a new side tab of this main chat. The owner sees the task, AI and maximum cost before any work begins. Include the context needed in text. The finished answer is linked in the main chat.")
            .owners_yes("This starts a separate AI request that may cost money.")
            .fixed_approval()
            .ready(|c, _| async move {
                c.read(|db| {
                    let (run, _) = source(db, c.workspace()?, &c.actor)?;
                    if !run::holds(db, &run.id, run.turn)? {
                        return Err(changed());
                    }
                    check_new(db, &run.id)
                })
            })
            .facts_in(|c, v| async move {
                let get = || {
                    let i = serde_json::from_value(v)?;
                    c.read(|db| review(&c, db, &c.actor, &i))
                };
                match get() {
                    Ok(p) => Facts {
                        amount: Some(p.amount), content: Some(p.revision), object_id: Some(p.chat.id),
                        ..Default::default()
                    },
                    Err(e) => Facts { unread: Some(e), ..Default::default() },
                }
            })
            .shows_or(|c, v| async move {
                let i = serde_json::from_value(v)?;
                c.read(|db| review(&c, db, &c.actor, &i).map(|p| p.shown))
            }),
        |c: Ctx, i: Request| async move {
            let id = c.approval().ok_or_else(|| Error::new(Code::Denied, "The owner must approve the side work first."))?;
            c.write(|tx| {
                let a = approval::get(tx, id)?;
                if a.tool != OP || a.state != ApprovalState::Approved || a.actor != c.actor
                    || a.input != serde_json::to_value(&i)? || a.workspace_id != c.workspace()?
                {
                    return Err(changed());
                }
                launch(&c, tx, &a, &i)
            })
        },
    );
}
