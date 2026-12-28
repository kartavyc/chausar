//! Short-lived permission to submit a local event to one reviewed webhook routine.

use super::{START, WebRoutineDraft};
use crate::def::TriggerConfig;
use crate::hands::{self, Hand, Hands, Part};
use crate::hooks::{self, Delivery};
use crate::machines::WorkflowState;
use crate::trigger::{self, Trigger};
use crate::{library, library::Workflow};
use chausar_kernel::base::{self, WorkspaceState};
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::shown::Shown;
use chausar_kernel::{Actor, Autonomy, Code, Ctx, DONE, Effect, Empty, Error, Facts, MINUTE, Ms};
use chausar_kernel::{NewEvent, Op, Result, Secret, Setup, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use std::time::Instant;

const MINUTES: Ms = 15;
const DELIVER: &str = "routines.webhook_deliver";
const LIST: &str = "routines.webhook_capabilities";

/// Capabilities cannot survive a restart or reappear on a restored engine.
struct Boot(String, Instant);

#[derive(Serialize, Deserialize)]
struct Grant {
    id: String,
    sender: String,
    scope: String,
    issued_at: Ms,
    expires_at: Ms,
    expires_tick: u128,
    revoked: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AccessQuery {
    id: String,
    agent_id: Option<String>,
}

#[derive(Serialize, JsonSchema)]
struct WebhookAccess {
    grant: Option<WebhookGrant>,
    review: Option<WebhookAccessReview>,
}

#[derive(Serialize, JsonSchema)]
struct WebhookGrant {
    id: String,
    agent_id: String,
    expires_at: Ms,
    active: bool,
}

#[derive(Serialize, JsonSchema)]
struct WebhookAccessReview {
    token: String,
    routine: String,
    sender: String,
    receiver: String,
    minutes: Ms,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReviewedGrant {
    id: String,
    agent_id: String,
    token: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RevokeGrant {
    id: String,
    grant_id: String,
}

#[derive(Serialize, JsonSchema)]
struct WebhookCapability {
    routine_id: String,
    routine: String,
    capability: String,
    expires_at: Ms,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ScopedEvent {
    routine_id: String,
    capability: String,
    /// Reuse the same ID when retrying the same event.
    delivery_id: String,
    body: Value,
}

struct Scope {
    trigger: Trigger,
    stamp: String,
    sender: String,
    receiver: String,
}

fn denied() -> Error {
    Error::new(Code::Denied, "This agent does not have current access to start this routine.")
}

fn changed() -> Error {
    Error::conflict("Review the routine and agent again before allowing access.")
}

fn owner(ctx: &Ctx) -> Result<&str> {
    if !hands::is_owner(&ctx.actor) || ctx.approval().is_some() {
        return Err(Error::new(Code::Denied, "Only the owner can manage agent access to a routine."));
    }
    ctx.workspace()
}

fn boot(ctx: &Ctx) -> Result<Arc<Boot>> {
    ctx.k.ext::<Boot>().ok_or_else(|| Error::internal("missing routine access boot marker"))
}

fn vault_name(w: &Workflow) -> String {
    format!("routine-agent-access:{}:{}", w.workspace_id, w.id)
}

fn load(ctx: &Ctx, db: &Connection, w: &Workflow) -> Result<Option<Grant>> {
    ctx.k
        .vault()
        .versioned_in(db, &vault_name(w))?
        .map(|(s, _)| Ok(serde_json::from_str(s.expose())?))
        .transpose()
}

fn save(ctx: &Ctx, tx: &chausar_kernel::Tx, w: &Workflow, grant: &Grant) -> Result<()> {
    ctx.k.vault().put(tx, &vault_name(w), &Secret::new(serde_json::to_string(grant)?))?;
    tx.emit(NewEvent::new(&w.workspace_id, "workflows", "webhook_access_changed", &w.id, json!({})))?;
    Ok(())
}

fn digest(v: impl Serialize) -> Result<String> {
    Ok(hex::encode(Sha256::digest(serde_json::to_vec(&v)?)))
}

#[derive(Serialize)]
struct AgentRevision {
    name: String,
    updated_at: Ms,
    event_seq: i64,
    profile: String,
}

fn agent(db: &Connection, ws: &str, id: &str) -> Result<Option<AgentRevision>> {
    Ok(db
        .query_row(
            "SELECT name,updated_at,(SELECT coalesce(max(seq),0) FROM events
            WHERE entity_id=agents.id AND workspace_id=?1 AND topic='agents'),profile
         FROM agents WHERE workspace_id=?1 AND id=?2 AND state='active' AND hidden=0",
            params![ws, id],
            |r| {
                Ok(AgentRevision {
                    name: r.get(0)?,
                    updated_at: r.get(1)?,
                    event_seq: r.get(2)?,
                    profile: r.get(3)?,
                })
            },
        )
        .optional()?)
}

fn scope(ctx: &Ctx, db: &Connection, w: &Workflow, sender: &str, now: Ms) -> Result<Option<Scope>> {
    if w.state != WorkflowState::Live || w.live_version != Some(w.version) {
        return Ok(None);
    }
    let ws = base::workspace(db, &w.workspace_id)?;
    if ws.state != WorkspaceState::Active {
        return Ok(None);
    }
    let Some(draft) = WebRoutineDraft::read(db, w)? else { return Ok(None) };
    let Some(t) = trigger::of_workflow(db, &w.id)?
        .into_iter()
        .find(|t| t.enabled && t.node_id == START && t.workspace_id == ws.id)
    else {
        return Ok(None);
    };
    if t.config != (TriggerConfig::Webhook { check: draft.check, only: draft.only, dedupe: None }) {
        return Ok(None);
    }
    let Some((_, key_revision)) = ctx.k.vault().versioned_in(db, &hooks::vault_name(&t.id))? else {
        return Ok(None);
    };
    let Some(from) = agent(db, &ws.id, sender)? else { return Ok(None) };
    let Some(to) = agent(db, &ws.id, &draft.agent_id)? else { return Ok(None) };
    // Device membership events are engine-wide. Using their sequence also catches removal followed
    // by an identical regrant. Workspace rows and both agent records have their own revisions.
    let revision: i64 = db.query_row(
        "SELECT coalesce(max(seq),0) FROM events WHERE topic='devices' OR
         (workspace_id=? AND topic IN ('workspaces','holds'))",
        [&ws.id],
        |r| r.get(0),
    )?;
    let audience = chausar_server::devices::team_access(db, &ws.id, &Actor::Owner, now)?;
    let stamp = digest((
        &boot(ctx)?.0,
        &ws.id,
        ws.updated_at,
        revision,
        audience.revision,
        &w.id,
        w.revision,
        &t.id,
        &t.config,
        key_revision,
        sender,
        &from,
        &draft.agent_id,
        &to,
    ))?;
    Ok(Some(Scope { trigger: t, stamp, sender: from.name, receiver: to.name }))
}

fn active(ctx: &Ctx, grant: &Grant, scope: &Scope, now: Ms) -> Result<bool> {
    Ok(!grant.revoked
        && grant.issued_at <= now
        && now < grant.expires_at
        && boot(ctx)?.1.elapsed().as_millis() < grant.expires_tick
        && grant.scope == scope.stamp)
}

fn review_token(scope: &Scope, previous: Option<&Grant>) -> Result<String> {
    digest((&scope.stamp, previous.map(|g| (&g.id, g.revoked))))
}

fn access(ctx: &Ctx, i: AccessQuery) -> Result<WebhookAccess> {
    let ws = owner(ctx)?;
    ctx.read(|db| {
        let db = db.unchecked_transaction()?;
        let now = ctx.k.now();
        let w = library::get(&db, ws, &i.id)?;
        let old = load(ctx, &db, &w)?;
        let grant = old
            .as_ref()
            .filter(|g| !g.revoked)
            .map(|g| {
                let current = scope(ctx, &db, &w, &g.sender, now)?;
                let active = match current {
                    Some(ref s) => active(ctx, g, s, now)?,
                    None => false,
                };
                Ok::<_, Error>(WebhookGrant {
                    id: g.id.clone(),
                    agent_id: g.sender.clone(),
                    expires_at: g.expires_at,
                    active,
                })
            })
            .transpose()?;
        let mut review = None;
        if !grant.as_ref().is_some_and(|g| g.active)
            && let Some(sender) = i.agent_id
            && let Some(s) = scope(ctx, &db, &w, &sender, now)?
        {
            review = Some(WebhookAccessReview {
                token: review_token(&s, old.as_ref())?,
                routine: w.title,
                sender: s.sender,
                receiver: s.receiver,
                minutes: MINUTES,
            });
        }
        Ok(WebhookAccess { grant, review })
    })
}

fn grant(ctx: &Ctx, i: ReviewedGrant) -> Result<WebhookGrant> {
    let ws = owner(ctx)?;
    ctx.write(|tx| {
        let w = library::get(tx, ws, &i.id)?;
        let s = scope(ctx, tx, &w, &i.agent_id, tx.now)?.ok_or_else(changed)?;
        let old = load(ctx, tx, &w)?;
        if i.token != review_token(&s, old.as_ref())? {
            return Err(changed());
        }
        if let Some(g) = old.as_ref()
            && let Some(current) = scope(ctx, tx, &w, &g.sender, tx.now)?
            && active(ctx, g, &current, tx.now)?
        {
            return Err(changed());
        }
        let g = Grant {
            id: new_id("cap"),
            sender: i.agent_id,
            scope: s.stamp,
            issued_at: tx.now,
            expires_at: tx.now + MINUTES * MINUTE,
            expires_tick: boot(ctx)?.1.elapsed().as_millis() + (MINUTES * MINUTE) as u128,
            revoked: false,
        };
        save(ctx, tx, &w, &g)?;
        Ok(WebhookGrant { id: g.id, agent_id: g.sender, expires_at: g.expires_at, active: true })
    })
}

fn revoke(ctx: &Ctx, i: RevokeGrant) -> Result<()> {
    let ws = owner(ctx)?;
    ctx.write(|tx| {
        let w = library::get(tx, ws, &i.id)?;
        let Some(mut g) = load(ctx, tx, &w)?.filter(|g| g.id == i.grant_id) else { return Err(changed()) };
        if !g.revoked {
            // Keep the last ID as a tombstone so a pre-grant confirmation cannot be reused.
            g.revoked = true;
            save(ctx, tx, &w, &g)?;
        }
        Ok(())
    })
}

/// A member, a teammate, or a routine must not be able to borrow the chosen agent's permission.
/// Check the stored run itself, also when an approved call resumes or a live tool is retried.
fn caller(ctx: &Ctx, db: &Connection, tool: &str) -> Result<Hands> {
    let Actor::Agent { agent_id, run_id } = &ctx.actor else { return Err(denied()) };
    let ws = ctx.workspace()?;
    let Some((level, own_level, own, run)): Option<(Autonomy, Option<String>, String, Option<String>)> = db.query_row(
        "SELECT r.autonomy,json_extract(a.profile,'$.autonomy'),coalesce(json_extract(a.profile,'$.tools'),'[]'),r.tools
         FROM runs r JOIN conversations c ON c.id=r.conversation_id AND c.workspace_id=r.workspace_id
         JOIN agents a ON a.id=r.agent_id AND a.workspace_id=r.workspace_id
         WHERE r.id=?1 AND r.agent_id=?2 AND r.workspace_id=?3 AND r.root_run_id=r.id
           AND r.parent_run_id IS NULL AND r.depth=0 AND r.kind='chat' AND r.state IN ('working','waiting')
           AND json_extract(r.actor,'$.kind')='owner' AND r.people='[]'
           AND c.kind='direct' AND c.state='open' AND a.state='active' AND a.hidden=0
           AND EXISTS(SELECT 1 FROM conversation_agents WHERE conversation_id=c.id AND agent_id=a.id)",
        params![run_id, agent_id, ws],
        |r| Ok((chausar_kernel::enum_col(r, "autonomy")?, r.get(1)?, r.get(2)?, r.get(3)?)),
    ).optional()? else { return Err(denied()) };
    if ctx.hands(db)?.iter().any(|a| a != agent_id) {
        return Err(denied());
    }
    let own_level: Autonomy =
        own_level.and_then(|s| serde_json::from_value(Value::String(s)).ok()).unwrap_or(Autonomy::Suggest);
    let own: Vec<String> = serde_json::from_str(&own)?;
    let run = run.as_deref().map(serde_json::from_str).transpose()?;
    // Carry the starter's lowest authority and tool limits into the work this event starts.
    let hand = Hand::new(ctx.actor.to_string(), Part::Wrote, level.min(own_level));
    let mut starters = vec![Hand { tools: (!own.is_empty()).then_some(own), ..hand.clone() }];
    hands::join(&mut starters, [Hand { tools: run, ..hand }]);
    if starters[0].tools.as_ref().is_some_and(|list| {
        !list.iter().any(|p| {
            p == "*"
                || p == tool
                || p.strip_suffix('*').is_some_and(|s| s.ends_with('.') && tool.starts_with(s))
        })
    }) {
        return Err(denied());
    }
    Ok(starters)
}

fn capabilities(ctx: &Ctx) -> Result<Vec<WebhookCapability>> {
    let ws = ctx.workspace()?;
    ctx.read(|db| {
        let db = db.unchecked_transaction()?;
        let now = ctx.k.now();
        caller(ctx, &db, LIST)?;
        let mut out = Vec::new();
        for w in library::list(&db, ws, false)? {
            let Some(g) = load(ctx, &db, &w)?.filter(|g| Some(g.sender.as_str()) == ctx.actor.agent_id())
            else {
                continue;
            };
            if let Some(s) = scope(ctx, &db, &w, &g.sender, now)?
                && active(ctx, &g, &s, now)?
            {
                out.push(WebhookCapability {
                    routine_id: w.id,
                    routine: w.title,
                    capability: g.id,
                    expires_at: g.expires_at,
                });
            }
        }
        Ok(out)
    })
}

fn resolve(ctx: &Ctx, db: &Connection, i: &ScopedEvent, now: Ms) -> Result<(Workflow, Scope, Hands)> {
    let starter = caller(ctx, db, DELIVER)?;
    let w = library::get(db, ctx.workspace()?, &i.routine_id)
        .map_err(|e| if e.code == Code::NotFound { denied() } else { e })?;
    let Some(g) = load(ctx, db, &w)?
        .filter(|g| g.id == i.capability && Some(g.sender.as_str()) == ctx.actor.agent_id())
    else {
        return Err(denied());
    };
    let Some(s) = scope(ctx, db, &w, &g.sender, now)? else { return Err(denied()) };
    if !active(ctx, &g, &s, now)? {
        return Err(denied());
    }
    if i.delivery_id.is_empty()
        || i.delivery_id.len() > 128
        || !i.delivery_id.bytes().all(|b| b.is_ascii_alphanumeric() || b"._:-".contains(&b))
    {
        return Err(Error::invalid(
            "Choose a short delivery ID using letters, digits, dots, underscores, colons or dashes.",
        ));
    }
    Ok((w, s, starter))
}

fn deliver(ctx: &Ctx, i: ScopedEvent) -> Result<Delivery> {
    ctx.write_with_approval_result(DELIVER, |tx| {
        let (_, scope, starter) = resolve(ctx, tx, &i, tx.now)?;
        let key = format!("agent-call:{}:{}", ctx.actor.agent_id().ok_or_else(denied)?, i.delivery_id);
        hooks::local(tx, &scope.trigger, &key, i.body, starter)
    })
}

pub(super) fn register(s: &mut Setup) {
    s.provide(Arc::new(Boot(new_id("boot"), Instant::now())));
    let o = &mut s.ops;
    o.add(
        Op::read("routines.webhook_access", "Review agent access to a routine").ui_only().owner_only(),
        |ctx: Ctx, i: AccessQuery| async move { access(&ctx, i) },
    );
    o.add(
        Op::new(Effect::Admin, "routines.webhook_grant", "Allow an agent to start this routine").ui_only(),
        |ctx: Ctx, i: ReviewedGrant| async move { grant(&ctx, i) },
    );
    o.add(
        Op::new(Effect::Admin, "routines.webhook_revoke", "Revoke agent access to a routine").ui_only(),
        |ctx: Ctx, i: RevokeGrant| async move {
            revoke(&ctx, i)?;
            Ok(DONE)
        },
    );
    o.add(Op::read(LIST, "List routines you may start with an event"), |ctx: Ctx, _: Empty| async move {
        capabilities(&ctx)
    });
    o.add(Op::write(DELIVER, "Start a routine with an event")
        .describe("Submit JSON to one routine on this engine using a current capability from routines.webhook_capabilities. Routine filters still apply. Use the same delivery ID for a retry. Only the chosen agent can use it in its direct chat with the owner.")
        .facts_in(|ctx, v| async move {
            let Ok(i) = serde_json::from_value::<ScopedEvent>(v) else { return Facts::default() };
            ctx.read(|db| {
                let db = db.unchecked_transaction()?;
                let (w, scope, _) = resolve(&ctx, &db, &i, ctx.k.now())?;
                Ok(Facts { object_id: Some(w.id), content: Some(scope.stamp), ..Facts::default() })
            }).unwrap_or_default()
        })
        .shows_or(|ctx, v| async move {
            let i: ScopedEvent = serde_json::from_value(v)?;
            ctx.read(|db| {
                let db = db.unchecked_transaction()?;
                let (w, s, _) = resolve(&ctx, &db, &i, ctx.k.now())?;
                Ok(vec![Shown::new("Routine", w.title), Shown::new("Agent", s.receiver), Shown::new("Event", i.body.to_string()),
                    Shown::new("AI use", "Starting this routine can use your AI plan.")])
            })
        })
        .ready(|ctx, v| async move {
            let i: ScopedEvent = serde_json::from_value(v)?;
            ctx.read(|db| {
                let db = db.unchecked_transaction()?;
                resolve(&ctx, &db, &i, ctx.k.now()).map(drop)
            })
        }),
        |ctx: Ctx, i: ScopedEvent| async move { deliver(&ctx, i) });
}
