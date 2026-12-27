//! Confirm the exact chat, mail or meeting read by Today, through the same
//! operations as the screen. The caller supplies identifiers, never source data.
use super::{Decide, Topic, conflict, day, hash};
use chausar_kernel::base::Workspace;
use chausar_kernel::{Ctx, DAY, Ms, Result};
use serde_json::{Value, json};

pub(super) struct Evidence {
    pub reference: String,
    pub revision: String,
    pub source: String,
    pub at: Ms,
    ends: Option<Ms>,
}

impl Evidence {
    fn new(source: Value, reference: Value, review: Value, at: &Value, ends: Option<Ms>) -> Result<Self> {
        Ok(Self {
            source: hash(&source.to_string()),
            reference: hash(&reference.to_string()),
            revision: hash(&review.to_string()),
            at: at.as_i64().ok_or_else(conflict)?,
            ends,
        })
    }

    pub fn is_today(&self, w: &Workspace, now: Ms) -> Result<bool> {
        match self.ends {
            Some(ends) => Ok(ends > now && day(w, self.at)? <= day(w, now)?),
            None => Ok(self.at <= now),
        }
    }
}

async fn rows(c: &Ctx, op: &str, input: Value) -> Result<Vec<Value>> {
    match c.call(op, input).await? {
        Value::Array(rows) => Ok(rows),
        _ => Err(conflict()),
    }
}

fn find<'a>(rows: &'a [Value], id: &str) -> Result<&'a Value> {
    rows.iter().find(|row| row["id"] == id).ok_or_else(conflict)
}

fn ready(row: &Value, ws: &str) -> bool {
    row["workspace_id"] == ws && row["state"] == "ready" && row["orphaned"] != true
}

async fn chat(c: &Ctx, w: &Workspace, i: &Decide) -> Result<Evidence> {
    let chats = rows(c, "conversations.list", json!({"limit":100})).await?;
    let chat = find(&chats, &i.id)?;
    if chat["workspace_id"] != w.id || chat["state"] != "open" {
        return Err(conflict());
    }
    let eligible = match i.topic {
        Topic::Pinned => chat["pinned"] == true,
        Topic::Unread => chat["unread"].as_u64().is_some_and(|n| n > 0),
        _ => false,
    };
    if !eligible {
        return Err(conflict());
    }
    let ids = chat["agent_ids"].as_array().filter(|ids| !ids.is_empty()).ok_or_else(conflict)?;
    let agents = rows(c, "agents.list", json!({})).await?;
    for id in ids {
        let agent = find(&agents, id.as_str().ok_or_else(conflict)?)?;
        if agent["workspace_id"] != w.id || agent["state"] != "active" || agent["hidden"] == true {
            return Err(conflict());
        }
    }
    let source = json!(["chat", i.id, chat["created_at"]]);
    let reference = json!(["chat", i.id, chat["created_at"], chat["last_at"], ids]);
    Evidence::new(
        source,
        reference.clone(),
        json!([reference, chat["title"], chat["updated_at"], chat["pinned"]]),
        &chat["last_at"],
        None,
    )
}

async fn mail(c: &Ctx, w: &Workspace, i: &Decide) -> Result<Evidence> {
    let accounts = rows(c, "connections.list", json!({})).await?;
    let a = find(&accounts, i.connection.as_deref().ok_or_else(conflict)?)?;
    if !ready(a, &w.id) || !matches!(a["connector"].as_str(), Some("gmail" | "outlook" | "mail")) {
        return Err(conflict());
    }
    let threads =
        rows(c, "inbox.threads", json!({"connection_id":a["id"], "state":"open", "limit":100})).await?;
    let row = find(&threads, &i.id)?;
    if row["workspace_id"] != w.id
        || row["connection_id"] != a["id"]
        || row["state"] != "open"
        || row["opted_out"] == true
        || row["group_chat"] == true
        || row["preview_direction"] != "in"
        || row["channel"] != a["connector"]
    {
        return Err(conflict());
    }
    let source = json!(["mail", a["id"], a["created_at"], a["account"]["id"], i.id, row["created_at"]]);
    let reference =
        json!(["mail", a["id"], a["created_at"], a["account"]["id"], i.id, row["last_message_at"]]);
    Evidence::new(
        source,
        reference.clone(),
        json!([reference, row["subject"], row["person_name"], row["updated_at"]]),
        &row["last_message_at"],
        None,
    )
}

async fn meeting(c: &Ctx, i: &Decide, now: Ms) -> Result<Evidence> {
    let calendars = rows(c, "calendar.calendars", json!({})).await?;
    let events = rows(c, "calendar.events", json!({"from":now - 30 * DAY,"to":now + 2 * DAY})).await?;
    let row = find(&events, &i.id)?;
    let calendar = find(&calendars, row["calendar_id"].as_str().ok_or_else(conflict)?)?;
    if row["state"] != "scheduled" {
        return Err(conflict());
    }
    if let Some(id) = calendar["connection_id"].as_str() {
        let ws = c.workspace()?;
        let accounts = rows(c, "connections.list", json!({})).await?;
        if !ready(find(&accounts, id)?, ws) {
            return Err(conflict());
        }
    }
    let source = json!(["calendar", calendar["id"], i.id]);
    let reference = json!(["calendar", calendar["id"], i.id, row["start_at"], row["end_at"]]);
    Evidence::new(
        source,
        reference.clone(),
        json!([reference, row["title"], calendar["connection_id"], row["external_id"], row["origin"]]),
        &row["start_at"],
        Some(row["end_at"].as_i64().ok_or_else(conflict)?),
    )
}

pub(super) async fn read(c: &Ctx, w: &Workspace, i: &Decide, now: Ms) -> Result<Evidence> {
    match i.topic {
        Topic::Pinned | Topic::Unread => chat(c, w, i).await,
        Topic::Reply => mail(c, w, i).await,
        Topic::Meeting => meeting(c, i, now).await,
    }
}
