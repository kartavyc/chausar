//! Only local, provider-verified arrivals can identify an audience. Message
//! bodies never cross this boundary. A saved selection is a hash of one
//! uninterrupted grant, account, sender, assignment and conversation.
mod help;
use super::*;
use crate::adapters::chat::discord::Scope;
use crate::connection;
use chausar_kernel::kernel::{MessagingScope, MessagingScopes};
use chausar_kernel::{Actor, Ctx};
pub(super) use help::{check_draft, guard, keyed, marked};
use rusqlite::Connection as Db;
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::Arc;

pub(super) fn register(s: &mut Setup) {
    s.provide(Arc::new(MessagingScopes(scopes)));
    help::register(s);
}

struct Review {
    message: String,
    grant: String,
    channel: &'static str,
}

// An ordinary workflow, retry under another actor, or a caller-chosen key
// alone cannot supply the identity of a review.
fn review(db: &Db, ws: &str, actor: &Actor, key: &str) -> Result<Option<Review>> {
    let Actor::Workflow { workflow_id, run_id, step: Some(step), .. } = actor else {
        return Ok(None);
    };
    let (channel, field) = match (workflow_id.as_str(), step.as_str()) {
        ("inbox.slack_route", "draft") => ("slack", "review"),
        ("inbox.discord_review", "review") => ("discord", "grant"),
        ("inbox.telegram_review", "review") => ("telegram", "recipient"),
        _ => return Ok(None),
    };
    let Some(job): Option<Value> = db
        .query_row(
            "SELECT payload FROM jobs WHERE workspace_id=? AND id=? AND kind=?
         AND state NOT IN ('failed','cancelled')",
            params![ws, run_id, workflow_id],
            |r| json_col(r, "payload"),
        )
        .optional()?
    else {
        return Ok(None);
    };
    let Some(grant) = job[field].as_str() else { return Ok(None) };
    let (message, suffix) = if channel == "telegram" {
        // A group can fan out to other agents. Only the sender's own review
        // can use business guidance linked to that membership.
        if job["sender"] != grant {
            return Ok(None);
        }
        (&job["message"], format!(":{grant}"))
    } else {
        (&job["message_id"], String::new())
    };
    let Some(message) = message.as_str() else { return Ok(None) };
    Ok((key == format!("{workflow_id}:{message}{suffix}")).then(|| Review {
        message: message.into(),
        grant: grant.into(),
        channel,
    }))
}

fn scopes(ctx: &Ctx, db: &Db, run: Option<(&Actor, &str)>) -> Result<Vec<MessagingScope>> {
    resolve(ctx, db, run, None)
}

/// Never list another connection's senders to check a draft suggestion.
pub(super) fn reviews_account(ctx: &Ctx, db: &Db, id: &str, agent: &str) -> Result<bool> {
    Ok(resolve(ctx, db, None, Some(id))?.iter().any(|s| s.agent_id == agent))
}

fn resolve(
    ctx: &Ctx,
    db: &Db,
    run: Option<(&Actor, &str)>,
    account: Option<&str>,
) -> Result<Vec<MessagingScope>> {
    let ws = ctx.workspace()?;
    if chausar_kernel::hold::is_held(db, ws)? {
        return Ok(vec![]);
    }
    let exact = if let Some((actor, key)) = run {
        let Some(r) = review(db, ws, actor, key)? else { return Ok(vec![]) };
        Some(r)
    } else {
        None
    };
    select(ctx, db, exact.as_ref(), None, account)
}

fn select(
    ctx: &Ctx,
    db: &Db,
    exact: Option<&Review>,
    source: Option<(&str, &str)>,
    account: Option<&str>,
) -> Result<Vec<MessagingScope>> {
    let ws = ctx.workspace()?;
    // Use the provider-verified event, not the current thread's last sender,
    // a display name, or an import. Recheck the identity and contact as well.
    // A dispatch guard can run more than once per request. Never scan
    // the workspace event history to recheck a single recipient.
    let (index, filter) = if exact.is_some() || source.is_some() {
        ("INDEXED BY events_entity", "AND m.id=?2 AND t.state='open' AND e.entity_id=?3")
    } else if account.is_some() {
        ("", "AND t.connection_id=?2 AND t.state='open'")
    } else {
        ("", "")
    };
    let mut q = db.prepare_cached(&format!(
        "SELECT t.*, i.id AS identity, i.address AS sender, i.person_id AS contact,
           m.meta->>'$.discord_scope' AS discord_scope, m.meta->>'$.telegram_topic' AS group_topic,
           e.entity_id AS recipient, max(e.seq) AS arrived
         FROM inbox_threads t JOIN connections c ON c.id=t.connection_id AND c.workspace_id=t.workspace_id
           AND c.connector=t.channel AND c.state='ready' AND c.orphaned=0
         JOIN inbox_messages m ON m.thread_id=t.id AND m.workspace_id=t.workspace_id
         JOIN inbox_identities i ON i.id=m.identity_id AND i.channel=t.channel AND i.workspace_id=t.workspace_id
         JOIN inbox_people p ON p.id=i.person_id AND p.workspace_id=t.workspace_id
         JOIN events e {index} ON e.workspace_id=t.workspace_id AND e.topic='inbox'
           AND e.actor='system:connect.poll' AND e.data->>'$.message_id'=m.id
         WHERE t.workspace_id=?1 AND t.channel IN ('slack','discord','telegram')
           AND m.direction='in' AND m.author=i.id AND p.opted_out_at IS NULL
           AND (p.forgotten_at IS NULL OR p.lifted_at IS NOT NULL)
           AND (t.group_chat OR (t.reply_identity=i.id AND t.person_id=p.id)) {filter}
           AND ((t.channel='slack' AND e.kind='received' AND e.entity_id=t.id
                 AND e.data->>'$.connection_id'=t.connection_id AND e.data->>'$.from'=i.address
                 AND e.data->>'$.person_id'=p.id AND e.data->>'$.automatic'=0)
             OR (t.channel='discord' AND e.kind='discord_message' AND e.entity_id=t.id)
             OR (t.channel='telegram' AND e.kind='telegram_routed' AND e.data->>'$.thread_id'=t.id
                 AND e.data->>'$.sender_id'=e.entity_id))
         GROUP BY t.id,i.id,e.entity_id,discord_scope,group_topic"
    ))?;
    let mut rows = match exact {
        Some(r) => {
            let entity: Option<String> = if r.channel == "telegram" {
                Some(r.grant.clone())
            } else {
                db.query_row(
                    "SELECT thread_id FROM inbox_messages WHERE workspace_id=? AND id=?",
                    params![ws, r.message],
                    |row| row.get(0),
                )
                .optional()?
            };
            q.query(params![ws, r.message, entity])?
        }
        None => match source {
            Some((id, entity)) => q.query(params![ws, id, entity])?,
            None if account.is_some() => q.query(params![ws, account])?,
            None => q.query([ws])?,
        },
    };
    let mut out = BTreeMap::new();
    while let Some(row) = rows.next()? {
        let t = load_thread(row)?;
        let Some(cid) = &t.connection_id else { continue };
        let c = connection::get(db, ws, cid)?;
        let Some(account) = &c.account else { continue };
        if account.id.trim().is_empty() {
            continue;
        }
        let sender: String = row.get("sender")?;
        let mut place = t.external_thread.clone();
        let (grant, agent) = match t.channel.as_str() {
            "slack" => {
                let Some(g) = slack::grant(db, &t)? else { continue };
                if slack::channel::guidance(db, &t)?.is_none() {
                    continue;
                }
                (g, t.assigned_agent.clone().ok_or_else(assist::changed)?)
            }
            "discord" => {
                let Some(scope) = row
                    .get::<_, Option<String>>("discord_scope")?
                    .and_then(|v| serde_json::from_str::<Scope>(&v).ok())
                else {
                    continue;
                };
                if scope.channel_id != place
                    || scope.sender_id != sender
                    || scope.guild_id.is_some() != t.group_chat
                {
                    continue;
                }
                let Some(access) = discord::memory_grant(ctx, db, &c, &scope)? else { continue };
                if let Some(guild) = scope.guild_id {
                    place = format!("{guild}/{place}");
                }
                access
            }
            "telegram" => {
                let g: String = row.get("recipient")?;
                if let Some(topic) = row.get::<_, Option<String>>("group_topic")?.filter(|s| !s.is_empty()) {
                    place = format!("{place}:{topic}");
                }
                let Some(agent) = pairing::telegram::memory_agent(ctx, db, &g, &t.id, &sender, &place)?
                else {
                    continue;
                };
                (g, agent)
            }
            _ => continue,
        };
        if exact.is_some_and(|r| r.channel != t.channel || r.grant != grant)
            || t.assigned_agent.as_ref().is_some_and(|a| *a != agent)
            || !db
                .prepare_cached(
                    "SELECT 1 FROM agents WHERE workspace_id=? AND id=? AND state='active' AND hidden=0",
                )?
                .exists(params![ws, agent])?
        {
            continue;
        }
        let epoch: i64 = db.query_row(
            "SELECT coalesce(max(seq),0) FROM events INDEXED BY events_entity
             WHERE workspace_id=?1 AND entity_id IN (?2,?3,?4) AND
             ((entity_id=?2 AND topic='inbox' AND kind='assigned') OR
              (entity_id=?3 AND topic='connections' AND kind='state') OR
              (entity_id=?4 AND topic='inbox' AND kind='opted_out'))",
            params![ws, t.id, cid, row.get::<_, String>("contact")?],
            |r| r.get(0),
        )?;
        let id = crate::content_hash(&json!([
            ws,
            t.channel,
            cid,
            account,
            c.belongs_to,
            c.config,
            t.id,
            place,
            t.group_chat,
            row.get::<_, String>("identity")?,
            row.get::<_, String>("contact")?,
            sender,
            grant,
            agent,
            t.assigned_agent,
            epoch
        ]));
        let seq = row.get("arrived")?;
        let business_notes = if exact.is_some() && seq > epoch {
            business_notes::recall(ctx, db, &c, seq)?
        } else {
            Vec::new()
        };
        out.insert(
            id.clone(),
            MessagingScope {
                id,
                channel: t.channel,
                connection_id: cid.clone(),
                account: format!("{} ({})", c.label, account.id),
                business: c.belongs_to.map(|b| format!("{} ({}/{})", b.title, b.type_, b.id)),
                thread: place,
                sender,
                agent_id: agent,
                seq,
                business_notes,
            },
        );
    }
    Ok(out.into_values().collect())
}
