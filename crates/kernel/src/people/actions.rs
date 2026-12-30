//! A workspace can share that an action was requested and what happened without sharing
//! a signed-in page, a call's parties and observations, or the owner's answer note.
use super::{Actor, Ctx, Kernel, Result, Theirs};
use crate::{Event, approval::Approval, external::Receipt};
use rusqlite::{Connection, OptionalExtension};
use serde_json::json;

fn private_tool(tool: &str) -> bool {
    tool.starts_with("browser.")
        || tool.starts_with("phone.")
        || matches!(
            tool,
            "briefings.private_follow_ups"
                | "briefings.change_follow_up"
                | "messages.request_side_work"
                | "agents.propose_profile"
                | crate::policy::PROPOSE_REPLY
                | crate::kernel::PROPOSE_BUSINESS_NOTE
        )
}

pub(crate) fn private(c: &Ctx, tool: &str) -> bool {
    private_tool(tool) && !matches!(c.actor, Actor::Owner | Actor::System { .. })
}

pub(crate) fn request(c: &Ctx, mut a: Approval) -> Approval {
    if crate::approval::private_reply(&a) {
        if a.state == crate::approval::ApprovalState::Pending
            && c.actor == Actor::Owner
            && let Ok(mut review) = crate::approval::reply::for_review(c, &a)
        {
            review.private_reply = true;
            return review;
        }
    } else if !private(c, &a.tool) {
        return a;
    }
    a.summary.clone_from(&a.title);
    a.input = json!({});
    a.facts = Default::default();
    a.because.clear();
    a.answer_note = None;
    a.result = None;
    a
}

impl Receipt {
    /// The same view in Activity and when embedded in other records.
    pub fn for_reader(mut self, c: &Ctx) -> Self {
        // An owner-composed Inbox copy list is not shared via Activity either.
        let owner_copies = self.tool == "mail.send"
            && self.key.starts_with("mail.send:inbox:")
            && self.request["cc"].is_string()
            && !c.is_host_owner();
        if owner_copies || private(c, &self.tool) {
            self.key.clear();
            self.summary =
                c.k.ops().get(&self.tool).map_or_else(|| self.tool.clone(), |o| o.spec.title.clone());
            self.request = json!({});
            self.response = None;
            self.error = None;
        }
        self
    }
}

/// State changes do not repeat the tool name. If the original record has gone, keep the
/// status but omit its free text as we cannot determine which action it referred to.
pub(crate) fn private_note(db: &Connection, kind: &str, id: &str) -> Result<bool> {
    let sql = match kind {
        "approval" | "approvals" => "SELECT tool FROM approvals WHERE id=?",
        "receipt" | "receipts" => "SELECT tool FROM receipts WHERE id=?",
        _ => return Ok(false),
    };
    Ok(db
        .prepare_cached(sql)?
        .query_row([id], |r| r.get::<_, String>(0))
        .optional()?
        .is_none_or(|name| private_tool(&name)))
}

pub(crate) fn has_note(e: &Event) -> bool {
    matches!(e.topic.as_str(), "approvals" | "receipts")
        && (e.data["summary"].is_string() || e.data["reason"].is_string())
}

pub(crate) fn redact(db: &Connection, e: &mut Event) -> Result<()> {
    let hide = match e.data["tool"].as_str() {
        Some(tool) => private_tool(tool),
        None => private_note(db, &e.topic, &e.entity_id)?,
    };
    if hide && let Some(object) = e.data.as_object_mut() {
        object.remove("summary");
        object.remove("reason");
    }
    Ok(())
}

impl Kernel {
    /// Workflows can copy a triggering event into shared job and run records.
    pub fn shared_event<'a>(&self, e: &'a Event) -> Result<std::borrow::Cow<'a, Event>> {
        let mut shared = std::borrow::Cow::Borrowed(e);
        if has_note(e) {
            self.db().read(|db| redact(db, shared.to_mut()))?;
        }
        Ok(shared)
    }

    /// Apply the same privacy rules to events following a subscription as to the activity list.
    pub fn event_for(&self, actor: &Actor, theirs: &Theirs, mut e: Event) -> Option<Event> {
        if !self.may_hear(actor, theirs, &e) {
            return None;
        }
        if !matches!(actor, Actor::Owner | Actor::System { .. }) && has_note(&e) {
            self.db().read(|db| redact(db, &mut e)).ok()?;
        }
        Some(e)
    }
}
