//! Teammate messages and replies use the same work thread and waiting run as text messages.

mod review;
mod transfer;

use crate::access;
use crate::agent::{self, Agent, AgentState};
use crate::conversation::{self, ConversationKind, ConversationState};
use crate::mark;
use crate::message::{self, Message, MessageState};
use crate::only;
use crate::run::flow::{self, NewRun};
use crate::run::waits::{self, WaitEvent, WaitKind, WaitMachine, kind};
use crate::run::{self, Run, RunKind, Wait};
use crate::types::{About, AttachmentRevision, Part, Sender, needed};
use chausar_kernel::op::Registry;
use chausar_kernel::people::agents::Tie;
use chausar_kernel::{Actor, Code, Ctx, Error, Facts, Op, Result, Tx};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

const TOOL: &str = "agents.message";
pub(crate) use transfer::{INPUT, deliver};

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AgentMessage {
    /// Teammate's name or id.
    to: String,
    #[serde(default)]
    text: String,
    /// You need their reply to go on.
    #[serde(default)]
    wait: bool,
    /// Id of the teammate message that started this work.
    reply_to: Option<String>,
    /// Add one emoji to reply_to. A reaction alone does not ask for another turn.
    reaction: Option<String>,
    /// Workspace file ids with the exact version and sha256 from Files.
    #[serde(default)]
    files: Vec<AttachmentRevision>,
    /// Exact workspace image revisions, shown inline when supported.
    #[serde(default)]
    images: Vec<AttachmentRevision>,
}

#[derive(Serialize, JsonSchema)]
struct TeammateReceipt {
    text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    message_id: Option<String>,
}

fn active(a: &Agent) -> bool {
    // Hiding a sidebar row does not revoke a teammate's seat or pause its work.
    // check_recipient still verifies both agents and the initiating readers.
    a.state == AgentState::Active
}

fn work_ended() -> Error {
    Error::new(Code::NotAllowedNow, "That work has already ended.")
}

fn unavailable() -> Error {
    Error::new(Code::Denied, "Those agents cannot share files in this conversation.")
}

fn caller(c: &Ctx, db: &Connection) -> Result<Run> {
    let Actor::Agent { agent_id, run_id } = &c.actor else {
        return Err(Error::invalid("This is how agents talk to each other.")
            .recovery("Use messages.send in a conversation with the agent."));
    };
    let run = run::in_workspace(db, c.workspace()?, run_id)?;
    if &run.agent_id != agent_id {
        return Err(Error::not_found("run", run_id));
    }
    if !run.state.is_open() {
        return Err(work_ended());
    }
    if !only::within(run.tools.as_deref(), TOOL) {
        return Err(Error::new(Code::Denied, "This work cannot message another agent."));
    }
    Ok(run)
}

/// The existing waiting chain owns completion, including after a wait has settled.
struct Ancestor {
    run: Run,
    reference: Option<String>,
    wait: Option<Wait>,
}

fn ancestor(tx: &Tx, run: &Run, to: &str) -> Result<Option<Ancestor>> {
    let mut child = run.clone();
    let mut relay = true;
    while let Some(id) = &child.parent_run_id {
        let parent = run::in_workspace(tx, &run.workspace_id, id)?;
        let key = format!("run:{}", child.id);
        let wait = parent.waiting.iter().find(|w| w.kind == WaitKind::Task && w.key == key).cloned();
        // A second reply must not turn into a new message once the wait is settled.
        relay = relay && child.kind == RunKind::Chat && (wait.is_some() || tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM run_waits WHERE workspace_id=? AND run_id=? AND kind='task' AND key=?)",
            params![run.workspace_id, parent.id, key], |r| r.get::<_, bool>(0),
        )?);
        if parent.agent_id == to {
            return Ok(Some(Ancestor { run: parent, reference: relay.then_some(key), wait }));
        }
        child = parent;
    }
    Ok(None)
}

/// A receipt can quote or react only to the actual request from this teammate, in
/// this work thread. A guessed message id elsewhere conveys no permission.
fn request(db: &Connection, run: &Run, to: &Agent) -> Result<Option<Message>> {
    let Some(parent) = &run.parent_run_id else { return Ok(None) };
    let id: Option<String> = db
        .query_row(
            "SELECT m.id FROM run_inputs i JOIN messages m ON m.id=i.ref
          JOIN runs p ON p.id=?1 AND p.workspace_id=?2 AND p.agent_id=?3
          JOIN conversations c ON c.id=m.conversation_id AND c.workspace_id=?2
          WHERE i.run_id=?4 AND i.kind='message' AND i.turn IS NOT NULL AND m.workspace_id=?2
            AND m.conversation_id=?5 AND m.sender='agent' AND m.agent_id=?3 AND m.state='complete'
            AND c.kind='work' AND c.origin='agents'
            AND c.parent_id IS NULL AND c.channel_id IS NULL AND c.state='open'
          ORDER BY i.id LIMIT 1",
            params![parent, run.workspace_id, to.id, run.id, run.conversation_id],
            |r| r.get(0),
        )
        .optional()?;
    id.map(|id| message::get(db, &id)).transpose()
}

fn pair(db: &Connection, ws: &str, chat: &str, a: &str, b: &str) -> Result<bool> {
    let chat = conversation::in_workspace(db, ws, chat)?;
    if chat.state != ConversationState::Open
        || chat.kind != ConversationKind::Work
        || chat.origin != "agents"
        || chat.parent_id.is_some()
        || chat.channel_id.is_some()
    {
        return Ok(false);
    }
    Ok(matches!(access::conversation(db, &chat.id)?, Some(Tie::Agents(ids))
        if ids.len() == 2 && ids.contains(a) && ids.contains(b)))
}

fn thread(tx: &Tx, ws: &str, me: &Agent, to: &Agent) -> Result<String> {
    let thread: Option<String> = tx.query_row(
        "SELECT c.id FROM conversations c JOIN conversation_agents x ON x.conversation_id=c.id WHERE c.workspace_id=?1 AND c.kind='work' AND c.state='open' AND c.origin='agents' AND x.agent_id=?2
         AND c.parent_id IS NULL AND c.channel_id IS NULL
         AND json_extract(c.about,'$.type')='teammate' AND json_extract(c.about,'$.id')=?3",
        params![ws, to.id, me.id],
        |r| r.get(0),
    ).optional()?;
    match thread {
        Some(t) => Ok(t),
        None => conversation::insert(
            tx,
            ws,
            conversation::New {
                title: format!("{} and {}", me.name, to.name),
                kind: ConversationKind::Work,
                agent_ids: std::slice::from_ref(&to.id),
                about: Some(About { kind: "teammate".into(), id: me.id.clone() }),
                parent: None,
                origin: "agents".into(),
            },
        ),
    }
}

fn react(tx: &Tx, m: &Message, who: &str, emoji: &str) -> Result<()> {
    if tx.execute(
        "INSERT OR IGNORE INTO message_reactions(message_id,actor,emoji,at) VALUES(?,?,?,?)",
        params![m.id, who, emoji, tx.now],
    )? != 0
    {
        tx.emit(chausar_kernel::NewEvent::new(
            &m.workspace_id,
            "messages",
            "updated",
            &m.id,
            serde_json::json!({"conversation_id":m.conversation_id}),
        ))?;
    }
    Ok(())
}

fn words(i: &AgentMessage) -> Result<(&str, Option<&str>, bool)> {
    let text = i.text.trim();
    let reaction = i.reaction.as_deref().map(str::trim);
    let attached = !i.files.is_empty() || !i.images.is_empty();
    if text.is_empty() && reaction.is_none() && !attached {
        needed(text, "Write something.")?;
    }
    if let Some(emoji) = reaction {
        message::check_emoji(emoji)?;
        if i.reply_to.is_none() {
            return Err(Error::invalid("Choose the teammate message to react to."));
        }
    }
    Ok((text, reaction, attached))
}

fn check_recipient(tx: &Tx, run: &Run, target: &Agent) -> Result<Agent> {
    let ws = &run.workspace_id;
    let me = agent::in_workspace(tx, ws, &run.agent_id)?;
    if target.id == me.id {
        return Err(Error::invalid("That is you."));
    }
    if !active(target) || !active(&me) {
        return Err(Error::new(Code::NotAllowedNow, format!("{} is not taking messages now.", target.name)));
    }
    let people = access::of_run(tx, &run.id)?;
    access::check(tx, ws, &people, &target.id)?;
    access::check_chat(tx, ws, &people, &run.conversation_id)?;
    if !access::run_is_allowed(tx, run)? {
        return Err(work_ended());
    }
    Ok(me)
}

struct Delivery {
    parent: Option<Ancestor>,
    request: Option<Message>,
    record_reply: bool,
}

fn delivery(tx: &Tx, run: &Run, target: &Agent, i: &AgentMessage) -> Result<Delivery> {
    let (text, reaction, attached) = words(i)?;
    let parent = ancestor(tx, run, &target.id)?;
    let request = request(tx, run, target)?;
    if let Some(id) = &i.reply_to
        && request.as_ref().is_none_or(|m| &m.id != id)
    {
        return Err(Error::not_found("message", id));
    }
    let record_reply =
        i.reply_to.is_some() || attached || parent.as_ref().is_some_and(|p| p.reference.is_none());
    if let Some(m) = &request
        && record_reply
        && !pair(tx, &run.workspace_id, &m.conversation_id, &run.agent_id, &target.id)?
    {
        return Err(chausar_kernel::people::nothing_here());
    }
    if !(reaction.is_some() && text.is_empty() && !attached)
        && let Some(p) = &parent
    {
        if p.reference.is_some() && p.wait.is_none() {
            return Err(Error::conflict("That message is no longer waiting."));
        }
        if attached && (request.is_none() || p.reference.is_none()) {
            return Err(unavailable());
        }
    }
    Ok(Delivery { parent, request, record_reply })
}

async fn pass_on(c: Ctx, i: AgentMessage) -> Result<TeammateReceipt> {
    let (text, reaction, attached) = words(&i)?;
    let (run, to) = c.read(|db| {
        let run = caller(&c, db)?;
        let to = agent::find(db, &run.workspace_id, &i.to)?;
        Ok((run, to))
    })?;
    let agreed = c.agreed()?;
    let files = transfer::prepare(&c, &run, &to, &i.files, &i.images).await?;
    c.write(|tx| {
        let run = caller(&c, tx)?;
        let ws = &run.workspace_id;
        // An approval or a pending file lookup cannot switch to a new agent with the same name.
        let target = agent::find(tx, ws, &i.to)?;
        if target.id != to.id || agreed.as_ref().is_some_and(|f| f.recipient.as_deref() != Some(&target.id)) {
            return Err(Error::not_found("agent", &i.to));
        }
        let me = check_recipient(tx, &run, &target)?;
        let delivery = delivery(tx, &run, &target, &i)?;
        if let Some(agreed) = &agreed {
            review::hold(agreed, &target, &i, &delivery, &files)?;
        }
        let Delivery { parent, request, record_reply } = delivery;
        if let (Some(m), Some(emoji)) = (&request, reaction) {
            react(tx, m, &me.id, emoji)?;
            if text.is_empty() && !attached {
                return Ok(TeammateReceipt {
                    text: "Reaction added.".into(),
                    message_id: Some(m.id.clone()),
                });
            }
        }

        let sender = Sender::Agent { agent_id: me.id.clone() };
        let mut parts = Vec::new();
        if !text.is_empty() {
            parts.push(Part::text(text));
        }
        if attached {
            transfer::check_parties(&c, tx, &run, &target, parent.as_ref().map(|p| &p.run))?;
            parts.extend(transfer::parts(tx, ws, &files)?);
        }
        if let Some(parent) = parent {
            let message_id = if let Some(m) = &request
                && record_reply
            {
                let mut message = message::NewMessage::new(ws, &m.conversation_id, &sender, parts);
                message.reply_to = Some(m.id.clone());
                Some(message::insert(tx, message)?)
            } else {
                None
            };
            if let Some(wait) = parent.wait.filter(|_| parent.reference.is_some()) {
                tx.advance::<WaitMachine>(&wait.id, WaitEvent::Meet, None)?;
            }
            // A receipt for an informational message belongs in the thread, with no
            // return turn. Unrelated legacy notes keep their existing delivery path.
            if request.is_some() && parent.reference.is_none() {
                return Ok(TeammateReceipt { text: "Reply recorded.".into(), message_id });
            }
            if attached {
                let id = message_id.as_deref().ok_or_else(unavailable)?;
                transfer::queue(tx, &run, &parent.run.id, id)?;
            }
            let heard = mark::said(tx, &sender, text);
            let heard = if attached && text.is_empty() { "Your teammate sent files.".into() } else { heard };
            if !waits::tell(tx, &parent.run.id, kind::NEWS, parent.reference.as_deref(), &heard)? {
                return Err(work_ended());
            }
            return Ok(TeammateReceipt {
                text: format!("{} asked for this work and will see it. Carry on.", target.name),
                message_id,
            });
        }
        let thread = thread(tx, ws, &me, &target)?;
        let m = message::insert(tx, message::NewMessage::new(ws, &thread, &sender, parts))?;
        if attached && !pair(tx, ws, &thread, &me.id, &target.id)? {
            return Err(unavailable());
        }
        let n = NewRun::new(&thread, &target.id, RunKind::Chat, text, &c.actor).input(
            kind::MESSAGE,
            Some(m.clone()),
            text,
        );
        let id = flow::start(tx, ws, n)?;
        if attached {
            let receiving = run::in_workspace(tx, ws, &id)?;
            transfer::check_parties(&c, tx, &run, &target, Some(&receiving))?;
            transfer::queue(tx, &run, &id, &m)?;
        }
        if i.wait {
            waits::on(
                tx,
                &run,
                WaitKind::Task,
                &format!("run:{id}"),
                &format!("{} to reply", target.name),
                None,
            )?;
        }
        flow::next(tx, &thread)?;
        Ok(TeammateReceipt {
            text: if i.wait {
                format!(
                    "Sent. You will be told what {} says. Carry on with anything else, then end your turn.",
                    target.name
                )
            } else {
                format!("Sent to {}.", target.name)
            },
            message_id: Some(m),
        })
    })
}

/// Give the intended recipient the real request id, and say whether the sender
/// is waiting. This guidance stays outside the sender's quoted words.
pub(crate) fn reply_guidance(db: &Connection, run: &Run, m: &Message) -> Result<Option<String>> {
    let Some(sender) = m.sender.agent_id() else { return Ok(None) };
    let Some(parent) = &run.parent_run_id else { return Ok(None) };
    if m.state != MessageState::Complete
        || m.workspace_id != run.workspace_id
        || m.conversation_id != run.conversation_id
        || !pair(db, &run.workspace_id, &m.conversation_id, &run.agent_id, sender)?
    {
        return Ok(None);
    }
    let waiting: Option<bool> = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM run_waits w WHERE w.run_id=p.id AND w.kind='task' AND w.key=?4 AND w.state='open')
         FROM runs p WHERE p.id=?1 AND p.workspace_id=?2 AND p.agent_id=?3",
        params![parent, run.workspace_id, sender, format!("run:{}",run.id)],
        |r| r.get(0),
    ).optional()?;
    Ok(waiting.map(|waiting| if waiting {
        format!("Send the completed work back once with agents.message, using reply_to {}. A reaction alone leaves the request open.", m.id)
    } else {
        "This teammate message needs no reply or acknowledgement. Continue your work.".into()
    }))
}

async fn facts(c: Ctx, v: Value) -> Facts {
    let recipient = c
        .read(|db| {
            let a = agent::find(db, c.workspace()?, v["to"].as_str().unwrap_or_default())?;
            Ok(active(&a).then_some(a.id))
        })
        .ok()
        .flatten();
    Facts { recipient, content: Some(hex::encode(Sha256::digest(v.to_string()))), ..Default::default() }
}

pub(super) fn register(o: &mut Registry) {
    o.add(
        Op::write(TOOL, "Message a teammate")
            .describe("Tell or ask a teammate something. Set wait when you need a result. Reply once using reply_to from the request; do not send an acknowledgement. To react without waking the teammate, give reply_to and reaction. To share files or inline images, choose exact workspace file ids, versions and sha256 hashes. For a tracked task use tasks.delegate.")
            .facts_in(facts)
            .shows_or(review::show),
        pass_on,
    );
}
