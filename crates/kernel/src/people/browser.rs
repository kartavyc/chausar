//! A workspace can share that an action was requested and what happened without sharing
//! the signed-in page, form contents, private picture reference, or the owner's answer note.
use super::{Actor, Ctx, Kernel, Result, Theirs};
use crate::{Event, approval::Approval, external::Receipt};
use rusqlite::{Connection, OptionalExtension};
use serde_json::json;

pub(crate) fn private(c: &Ctx, tool: &str) -> bool {
    tool.starts_with("browser.") && !matches!(c.actor, Actor::Owner | Actor::System { .. })
}

pub(crate) fn request(c: &Ctx, mut a: Approval) -> Approval {
    if private(c, &a.tool) {
        a.summary.clone_from(&a.title);
        a.input = json!({});
        a.facts = Default::default();
        a.because.clear();
        a.answer_note = None;
        a.result = None;
    }
    a
}

pub(crate) fn receipt(c: &Ctx, mut r: Receipt) -> Receipt {
    if private(c, &r.tool) {
        r.key.clear();
        r.summary = c.k.ops().get(&r.tool).map_or_else(|| r.tool.clone(), |o| o.spec.title.clone());
        r.request = json!({});
        r.response = None;
        r.error = None;
    }
    r
}

/// State changes do not repeat the tool name. If the original record has gone, keep the
/// status but omit its free text as we cannot determine whose page it referred to.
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
        .is_none_or(|name| name.starts_with("browser.")))
}

pub(crate) fn has_note(e: &Event) -> bool {
    matches!(e.topic.as_str(), "approvals" | "receipts")
        && (e.data["summary"].is_string() || e.data["reason"].is_string())
}

pub(crate) fn redact(db: &Connection, e: &mut Event) -> Result<()> {
    let hide = match e.data["tool"].as_str() {
        Some(tool) => tool.starts_with("browser."),
        None => private_note(db, &e.topic, &e.entity_id)?,
    };
    if hide && let Some(object) = e.data.as_object_mut() {
        object.remove("summary");
        object.remove("reason");
    }
    Ok(())
}

impl Kernel {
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
