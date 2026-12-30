//! The saved page, never a caller-supplied agent or chat, chooses the audience.
//! Ask in the existing thread so the agent runner records the reply there and
//! applies its normal chat access, history, tool and idempotency checks.
use crate::{discussion, hash};
use chausar_kernel::{
    Actor, Code, Ctx, Error, Op, Result, Role, base, op::Registry, people::agents::AgentLevel,
};
use chausar_server::devices::page_reader;
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PageQuestionTarget {
    id: String,
    page: String,
    version: u32,
}

#[derive(Serialize, JsonSchema)]
struct PageQuestionReview {
    binding: String,
    page_title: String,
    agent_id: String,
    agent: String,
    chat: Option<String>,
    conversation_id: Option<String>,
    group: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PageAsk {
    target: PageQuestionTarget,
    binding: String,
    key: String,
    question: String,
    /// Only the displayed, reviewed text. Never run a query or expand it to source rows.
    figures: Option<String>,
}

#[derive(Serialize, JsonSchema)]
struct PageAnswer {
    text: String,
}

fn unavailable() -> Error {
    Error::new(Code::NotAllowedNow, "This page’s original chat is unavailable.")
        .recovery("Check your access and reopen the page.")
}

#[derive(Serialize, PartialEq)]
pub(super) struct Source {
    run: String,
    agent_id: String,
    pub(super) agent: String,
    conversation_id: String,
    pub(super) chat: String,
    pub(super) group: bool,
    channel: Option<String>,
    revision: String,
}

/// An absent source is only valid for a page made by a person. In particular,
/// restoring a removed page ID must not revive the old chat or select the lead.
pub(super) fn source(
    db: &Connection,
    ws: &str,
    id: &str,
    page: &str,
    version: u32,
    viewer: &Actor,
) -> Result<Option<Source>> {
    // SQLite returns the actor from the unique minimum version. Missing versions
    // cannot prove continuity, even when a later edit was made by a person.
    let (first, author, count): (Option<u32>, Option<String>, u32) = db
        .query_row(
            "SELECT min(version),actor,count(*) FROM dashboard_versions v
         WHERE dashboard_id=? AND version<=? AND EXISTS (
           SELECT 1 FROM json_each(v.doc,'$.pages') WHERE value->>'$.id'=?)
         HAVING (SELECT count(*) FROM dashboard_versions WHERE dashboard_id=?1 AND version<=?2)=?2",
            params![id, version, page],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?
        .ok_or_else(unavailable)?;
    let first = first.ok_or_else(unavailable)?;
    if count != version - first + 1 {
        return Err(unavailable());
    }
    let origin: Option<(u32, String, String)> = db
        .query_row(
            "SELECT version,agent_id,run_id FROM dashboard_page_origins
         WHERE workspace_id=? AND dashboard_id=? AND page_id=?",
            [ws, id, page],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((made, agent, run)) = origin else {
        return match author.as_deref() {
            Some(by) if by == "owner" || by.starts_with("person:") => Ok(None),
            _ => Err(unavailable()),
        };
    };
    if first != made || author != Some(format!("agent:{agent}")) {
        return Err(unavailable());
    }
    // A discussion inherits the channel roster, but keeps its own timeline. Check
    // the run's creation event too: moving a direct chat into a group, even if the
    // agent still has a seat, cannot silently change the audience of an old page.
    let sql = "SELECT a.name,c.id,c.title,c.kind='group',c.channel_id,room.channel_revision
         FROM runs r JOIN agents a ON a.id=r.agent_id AND a.workspace_id=r.workspace_id
         JOIN conversations c ON c.id=r.conversation_id AND c.workspace_id=r.workspace_id
         JOIN conversations room ON room.id=coalesce(c.channel_id,c.id) AND room.workspace_id=c.workspace_id
         JOIN conversation_agents seat ON seat.conversation_id=room.id AND seat.agent_id=a.id
         JOIN events e ON e.entity_id=r.id AND e.workspace_id=r.workspace_id AND e.topic='runs'
           AND e.kind='created' AND e.data->>'$.conversation_id'=c.id AND e.data->>'$.agent_id'=a.id
         WHERE r.workspace_id=?1 AND r.id=?2 AND r.agent_id=?3 AND r.state!='stopped'
           AND a.state='active' AND a.hidden=0 AND c.state='open' AND room.state='open'
           AND c.about IS NULL AND c.routine_run_id IS NULL AND c.parent_id IS NULL
           AND room.channel_id IS NULL AND room.parent_id IS NULL AND room.kind=c.kind
           AND ((c.kind='group' AND c.origin!='history_import' AND room.origin!='history_import')
             OR (c.kind='direct' AND c.channel_id IS NULL AND c.origin=?4
               AND ((?4='owner' AND r.people='[]' AND r.actor->>'$.kind'='owner')
                 OR (r.actor->>'$.kind'='person' AND 'person:'||(r.actor->>'$.device_id')=?4))
               AND NOT EXISTS(SELECT 1 FROM conversation_agents WHERE conversation_id=c.id AND agent_id<>a.id)))
           AND NOT EXISTS(SELECT 1 FROM events x WHERE x.entity_id=c.id AND x.seq>e.seq
             AND x.topic='conversations' AND (x.kind IN ('cleared','deleted','context_reset')
               OR x.data->>'$.audience_changed'=1))";
    let from = db
        .query_row(sql, params![ws, run, agent, viewer.to_string()], |r| {
            Ok(Source {
                run: run.clone(),
                agent_id: agent.clone(),
                agent: r.get(0)?,
                conversation_id: r.get(1)?,
                chat: r.get(2)?,
                group: r.get(3)?,
                channel: r.get(4)?,
                revision: r.get(5)?,
            })
        })
        .optional()?
        .ok_or_else(unavailable)?;
    Ok(Some(from))
}

pub(super) fn address_launcher(input: &mut Value, id: &str, from: Option<&Source>) {
    if let Some(from) = from {
        input["agent_id"] = json!(from.agent_id);
        input["conversation_id"] = json!(from.conversation_id);
    } else {
        input["about"] = json!({"type":"dashboard","id":id});
    }
}

fn review(c: &Ctx, db: &Connection, target: &PageQuestionTarget) -> Result<PageQuestionReview> {
    let ws = c.workspace()?;
    let now = c.k.now();
    if !matches!(c.actor, Actor::Owner | Actor::Person { role: Role::Member, .. })
        || base::workspace(db, ws)?.state != base::WorkspaceState::Active
        || chausar_kernel::hold::is_held(db, ws)?
    {
        return Err(unavailable());
    }
    let reader = page_reader::identity(c, db, ws, now).map_err(|_| unavailable())?;
    let session = if let Some(device) = c.authenticated_device() {
        if !c.k.db().member_can_write_in(db, device, ws)? {
            return Err(unavailable());
        }
        let login: Option<i64> = db
            .query_row(
                "SELECT started_at FROM account_sessions WHERE device=? AND expires_at>?",
                params![device, now],
                |r| r.get(0),
            )
            .optional()?;
        json!([device, login])
    } else {
        json!(chausar_server::desktop_account_scope(db, now)?)
    };
    let d = crate::reviewers::read(c, db, &target.id)?;
    if d.version != target.version {
        return Err(discussion::outdated(d.version));
    }
    let page = d.pages.iter().find(|p| p.id == target.page).ok_or_else(unavailable)?;
    let from = source(db, ws, &d.id, &page.id, d.version, &c.actor)?;
    let (agent_id, agent) = if let Some(src) = &from {
        if !c.k.reader_can_see(db, &c.actor, &src.conversation_id)? {
            return Err(unavailable());
        }
        c.k.check_agent_access(db, &c.actor, ws, &src.conversation_id, AgentLevel::Chat)?;
        (src.agent_id.clone(), src.agent.clone())
    } else {
        db.query_row(
            "SELECT id,name FROM agents WHERE workspace_id=? AND lead=1 AND state='active' AND hidden=0",
            [ws],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?
        .ok_or_else(unavailable)?
    };
    c.k.check_agent_access(db, &c.actor, ws, &agent_id, AgentLevel::Chat)?;
    let binding = hash(
        &json!([ws, c.actor, reader, session, target, d.created_at, page, from, agent_id, agent]).to_string(),
    );
    Ok(PageQuestionReview {
        binding,
        page_title: page.title.clone(),
        agent_id,
        agent,
        chat: from.as_ref().map(|s| s.chat.clone()),
        group: from.as_ref().is_some_and(|s| s.group),
        conversation_id: from.map(|s| s.conversation_id),
    })
}

fn checked(
    c: &Ctx,
    db: &Connection,
    target: &PageQuestionTarget,
    binding: &str,
) -> Result<PageQuestionReview> {
    let current = review(c, db, target)?;
    if current.binding != binding {
        return Err(Error::conflict("What would be shared changed since you looked at it.")
            .recovery("Look at it again, then ask."));
    }
    Ok(current)
}

async fn ask(c: Ctx, i: PageAsk) -> Result<PageAnswer> {
    let prompt = i.question.trim();
    if prompt.is_empty() || prompt.chars().count() > 2000 || i.key.is_empty() || i.key.len() > 128 {
        return Err(Error::invalid("Write a request of up to 2,000 characters."));
    }
    if i.figures.as_ref().is_some_and(|s| s.len() > 32_000) {
        return Err(
            Error::invalid("This is too much text to share at once.").recovery("Ask without the figures.")
        );
    }
    let mut input = json!({"prompt":prompt,"key":format!("page-question:{}:{}",i.binding,i.key),"tools":[]});
    c.read(|db| {
        let db = db.unchecked_transaction()?;
        let shown = checked(&c, &db, &i.target, &i.binding)?;
        input["agent_id"] = json!(shown.agent_id);
        if let Some(chat) = shown.conversation_id {
            input["conversation_id"] = json!(chat);
        } else {
            input["about"] = json!({"type":"dashboard","id":i.target.id});
        }
        input["context"] = json!({"page":shown.page_title});
        if let Some(figures) = i.figures {
            input["context"]["figures"] = json!(figures);
        }
        Ok(())
    })?;
    let caller = c.clone();
    let target = i.target.clone();
    let binding = i.binding.clone();
    let result = c
        .clone()
        .with_write_check(move |db| checked(&caller, db, &target, &binding).map(drop))
        .call("agents.ask", input)
        .await;
    // Waiting can outlast this session or the right to read the chat.
    c.read(|db| {
        let snapshot = db.unchecked_transaction()?;
        checked(&c, &snapshot, &i.target, &i.binding).map(drop)
    })?;
    Ok(PageAnswer { text: result?["text"].as_str().unwrap_or_default().into() })
}

pub(super) fn register(o: &mut Registry) {
    o.add(
        Op::read("dashboards.page_question", "Review where a page question will go").ui_only(),
        |c: Ctx, i: PageQuestionTarget| async move {
            c.read(|db| {
                let snapshot = db.unchecked_transaction()?;
                review(&c, &snapshot, &i)
            })
        },
    );
    o.add(
        Op::write("dashboards.page_ask", "Ask about a dashboard page").ui_only().for_team().timeout(3600),
        ask,
    );
}
