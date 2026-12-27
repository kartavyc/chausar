//! Keep explicit skill requests on exactly the reviewed agent and revision.
//! A saved draft or queued message can outlive an installation or a grant.
use super::{Conversation, QueuedMessage, check_recipient, speakers};
use crate::{agent, skill};
use chausar_kernel::tool_choice::RequestedTool;
use chausar_kernel::{Code, Error, Result, Tx};
use serde::{Deserialize, Serialize};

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

fn inspect(tx: &Tx, c: &Conversation, m: &QueuedMessage, who: &[String]) -> Result<Vec<(String, String)>> {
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
pub(super) fn verify(tx: &Tx, c: &Conversation, m: &QueuedMessage) -> Result<()> {
    if m.skills.is_empty() && m.expect_skills.is_none() {
        return Ok(());
    }
    let who = speakers(tx, c, &m.text, &m.to, m.reply_to.as_deref(), m.sender.agent_id())?;
    inspect(tx, c, m, &who).map(|_| ())
}

pub(super) fn unavailable(tx: &Tx, c: &Conversation, m: &QueuedMessage) -> Result<bool> {
    match verify(tx, c, m) {
        Ok(()) => Ok(false),
        Err(e) if matches!(e.code, Code::Conflict | Code::NotFound) => Ok(true),
        Err(e) => Err(e),
    }
}
