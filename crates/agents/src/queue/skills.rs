//! Keep explicit skill requests on exactly the reviewed agent and revision.
//! A saved draft or queued message can outlive an installation or a grant.
use super::{Conversation, MessageSend, QueuedMessage, check_recipient, speakers};
use crate::{agent, chat_ai, conversation, run::flow, skill, types::AttachmentRevision};
use chausar_kernel::tool_choice::RequestedTool;
use chausar_kernel::{Actor, Code, Ctx, Error, Op, Result, Setup, Tx};
use chausar_providers::Choice;
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SkillChat {
    agent_id: String,
    text: String,
    skills: Vec<String>,
    /// Exact revision IDs in the same order as the reviewed skills.
    expect_skills: Vec<String>,
    #[serde(default)]
    files: Vec<AttachmentRevision>,
    choice: Option<Choice>,
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::write("messages.start_with_skills", "Start a chat with selected skills").ui_only().for_team(),
        start,
    );
}

// The marketplace review can go stale while the first request is in flight.
// Create the direct chat, bind every skill and start work in one transaction.
// A rejection leaves nothing to clean up or rediscover after a reload.
async fn start(c: Ctx, i: SkillChat) -> Result<Conversation> {
    let ws = c.workspace()?;
    let mut message = super::prepare(
        &c,
        MessageSend {
            text: i.text,
            files: i.files.iter().map(|f| f.id.clone()).collect(),
            expect_files: Some(i.files),
            skills: i.skills,
            expect_skills: Some(i.expect_skills),
            to: vec![i.agent_id.clone()],
            ..Default::default()
        },
    )
    .await?;
    c.write(|tx| {
        let allowed = match &c.actor {
            Actor::Owner => true,
            Actor::Person { device_id, .. } => i.choice.is_none() && tx.member_can_write(device_id, ws)?,
            _ => false,
        };
        if !allowed {
            return Err(Error::new(Code::Denied, "Check your access to this chat and the selected AI."));
        }
        if agent::in_workspace(tx, ws, &i.agent_id)?.hidden {
            return Err(changed());
        }
        let chat = conversation::create(
            tx,
            ws,
            conversation::ConversationCreate { agent_ids: vec![i.agent_id], ..Default::default() },
        )?;
        message.conversation_id = chat.id.clone();
        bind(tx, &chat, &mut message, &chat.agent_ids)?;
        if let Some(choice) = &i.choice {
            chat_ai::choose_now(&c, tx, &chat, Some(choice))?;
        }
        super::deliver(tx, &chat, &message, Some(vec![crate::skill::READ.into()]))?;
        flow::next(tx, &chat.id)?;
        conversation::get_for(tx, &chat.id, conversation::reader(&c, tx)?.as_ref())
    })
}

/// Existing queue rows contain only a list. Preserve that shape when no
/// skill was requested; new selections also retain immutable revision IDs.
#[derive(Deserialize, Serialize)]
#[serde(untagged)]
pub(super) enum Saved {
    Earlier(Vec<String>),
    Bound {
        ids: Vec<String>,
        revisions: Option<Vec<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        requested_tool: Option<RequestedTool>,
    },
}
impl Saved {
    pub(super) fn for_queue(m: &QueuedMessage) -> Self {
        if m.expect_skills.is_none() && m.requested_tool.is_none() {
            Self::Earlier(m.skills.clone())
        } else {
            Self::Bound {
                ids: m.skills.clone(),
                revisions: m.expect_skills.clone(),
                requested_tool: m.requested_tool.clone(),
            }
        }
    }
    pub(super) fn parts(self) -> (Vec<String>, Option<Vec<String>>, Option<RequestedTool>) {
        match self {
            Self::Earlier(ids) => (ids, None, None),
            Self::Bound { ids, revisions, requested_tool } => (ids, revisions, requested_tool),
        }
    }
}
fn changed() -> Error {
    Error::conflict("This skill or the agent’s access changed. Choose the skill again before sending.")
}

fn inspect(
    tx: &Connection,
    c: &Conversation,
    m: &QueuedMessage,
    who: &[String],
) -> Result<Vec<(String, String)>> {
    let expected = m.expect_skills.as_deref();
    if expected.is_some_and(|v| v.len() != m.skills.len() || v.is_empty()) || m.skills.len() > 32 {
        return Err(changed());
    }
    if m.skills.is_empty() {
        return Ok(vec![]);
    }
    if who.is_empty() {
        return Err(changed());
    }
    check_recipient(tx, c, who, m.sender.agent_id())?;
    let agents =
        who.iter().map(|id| agent::in_workspace(tx, &c.workspace_id, id)).collect::<Result<Vec<_>>>()?;
    let mut pins = vec![];
    for (n, id) in m.skills.iter().enumerate() {
        // The regular catalogue reader accepts either a name or an id. An
        // ambiguous name must not silently choose one of the matching rows.
        let count: i64 = tx.query_row(
            "SELECT count(*) FROM skills WHERE workspace_id=?1 AND (id=?2 OR name=lower(?2))",
            [&c.workspace_id, id],
            |r| r.get(0),
        )?;
        if count != 1 {
            return Err(changed());
        }
        let s = skill::get(tx, &c.workspace_id, id)?;
        let current = s.current.as_ref().ok_or_else(changed)?;
        if s.state != skill::SkillState::Active
            || expected.is_some_and(|v| id != &s.id || v[n] != current.id)
            || pins.iter().any(|(sid, _)| sid == &s.id)
            || agents.iter().any(|a| !skill::given(a, &s))
        {
            return Err(changed());
        }
        pins.push((s.id, current.id.clone()));
    }
    Ok(pins)
}

pub(super) fn bind(tx: &Tx, c: &Conversation, m: &mut QueuedMessage, who: &[String]) -> Result<()> {
    let pins = inspect(tx, c, m, who)?;
    if !pins.is_empty() {
        let (ids, revisions) = pins.into_iter().unzip();
        m.to = who.to_vec();
        m.skills = ids;
        m.expect_skills = Some(revisions);
    }
    Ok(())
}
pub(super) fn verify(tx: &Connection, c: &Conversation, m: &QueuedMessage) -> Result<()> {
    if m.skills.is_empty() && m.expect_skills.is_none() {
        return Ok(());
    }
    let who = speakers(tx, c, &m.text, &m.to, m.reply_to.as_deref(), m.sender.agent_id())?;
    inspect(tx, c, m, &who).map(|_| ())
}

pub(super) fn unavailable(tx: &Connection, c: &Conversation, m: &QueuedMessage) -> Result<bool> {
    match verify(tx, c, m) {
        Ok(()) => Ok(false),
        Err(e) if matches!(e.code, Code::Conflict | Code::NotFound) => Ok(true),
        Err(e) => Err(e),
    }
}
