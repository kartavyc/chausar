//! A private view of updates Home already offered. A handle is valid for one
//! request and one live version only. It is never a record or Home update ID.
use super::{HomeUpdateEvent, HomeUpdateMachine, evidence, primary};
use crate::util;
use chausar_kernel::approval::{self, ApprovalState};
use chausar_kernel::shown::Shown;
use chausar_kernel::{
    Actor, Autonomy, Code, Ctx, Effect, Error, Facts, Ms, NewEvent, Op, Result, Secret, Setup, Tx, base,
    hold, policy,
};
use chrono::{NaiveDateTime, TimeZone};
use rusqlite::{OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;

const LIST: &str = "briefings.private_follow_ups";
const CHANGE: &str = "briefings.change_follow_up";
const PAGE: usize = 12;

struct HandleKey(Secret);

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PrivateFollowUps {
    #[serde(default)]
    offset: u32,
}

#[derive(Serialize, JsonSchema)]
struct FollowUpPage {
    timezone: String,
    items: Vec<PrivateFollowUp>,
    more: bool,
}

#[derive(Serialize, JsonSchema)]
struct PrivateFollowUp {
    id: String,
    agent_id: Option<String>,
    kind: evidence::Kind,
    title: String,
    on_date: Option<String>,
    received_at: Option<Ms>,
    #[serde(skip)]
    update: String,
    #[serde(skip)]
    source: String,
}

#[derive(Clone, Copy, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum FollowUpAction {
    Complete,
    Dismiss,
    Snooze,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ChangeFollowUp {
    /// The exact ID returned by briefings.private_follow_ups in this request.
    id: String,
    action: FollowUpAction,
    /// Only for snooze. Future workspace local time, YYYY-MM-DD HH:MM.
    until: Option<String>,
}

fn private() -> Error {
    Error::new(Code::Denied, "Ask in a private chat between the owner and one active agent.")
}

fn changed() -> Error {
    Error::conflict("This follow-up is no longer available. List the open follow-ups again.")
}

fn invalid_time() -> Error {
    Error::invalid("Choose a future local time that occurs once, in the format YYYY-MM-DD HH:MM.")
}

// Reconstruct the request from durable, matching records, including during
// approval preview and execution. A direct room alone is not proof of origin.
fn scope(c: &Ctx, tx: &Tx, tool: &str) -> Result<String> {
    let Actor::Agent { run_id, agent_id } = &c.actor else { return Err(private()) };
    let ws = c.workspace()?;
    let w = base::workspace(tx, ws)?;
    if w.state != base::WorkspaceState::Active
        || hold::is_held(tx, ws)?
        || w.timezone.parse::<chrono_tz::Tz>().is_err()
    {
        return Err(private());
    }
    let (chat, message, profile, choice): (String, String, String, String) = tx.query_row(
        "SELECT c.id,m.id,a.profile,r.choice FROM runs r
         JOIN agents a ON a.id=r.agent_id AND a.workspace_id=r.workspace_id AND a.state='active' AND a.hidden=0
         JOIN conversations c ON c.id=r.conversation_id AND c.workspace_id=r.workspace_id
           AND c.kind='direct' AND c.state='open' AND c.parent_id IS NULL AND c.about IS NULL AND c.origin='owner'
         JOIN conversation_agents seat ON seat.conversation_id=c.id AND seat.agent_id=a.id
         JOIN run_inputs i ON i.id=(SELECT max(id) FROM run_inputs WHERE run_id=r.id AND kind='message')
         JOIN messages m ON m.id=i.ref AND m.workspace_id=r.workspace_id AND m.conversation_id=c.id
           AND m.sender='owner' AND m.device_id IS NULL AND m.agent_id IS NULL AND m.state='complete'
           AND i.turn BETWEEN 1 AND r.turn AND m.text=i.text
         WHERE r.workspace_id=?1 AND r.id=?2 AND r.agent_id=?3 AND r.actor=?4
           AND r.kind='chat' AND r.parent_run_id IS NULL AND r.task_id IS NULL AND r.depth=0
           AND r.root_run_id=r.id AND r.computer_blocked=0 AND r.hands=json_array(a.id) AND r.tools IS NULL
           AND (r.state='working' AND r.turn_open=1 OR r.state='waiting' AND EXISTS(
             SELECT 1 FROM run_waits w JOIN approvals p ON w.key='approval:'||p.id
             WHERE w.run_id=r.id AND w.workspace_id=?1 AND p.workspace_id=?1 AND w.state='open'
               AND w.kind='approval' AND p.tool=?5 AND p.actor=?6 AND p.state IN ('pending','approved')
               AND (?7 IS NULL OR p.id=?7)))
           AND NOT EXISTS(SELECT 1 FROM conversation_agents s WHERE s.conversation_id=c.id AND s.agent_id<>a.id)
           AND NOT EXISTS(SELECT 1 FROM messages x WHERE x.conversation_id=c.id
              AND (x.workspace_id<>?1 OR x.device_id IS NOT NULL OR NOT (
                 (x.sender IN ('owner','chausar') AND x.agent_id IS NULL)
                 OR (x.sender='agent' AND x.agent_id IS a.id))))
           AND NOT EXISTS(SELECT 1 FROM run_inputs x WHERE x.run_id=r.id AND x.kind IN ('tool_choice','tool_blocked'))",
        params![ws, run_id, agent_id, serde_json::to_string(&Actor::Owner)?, tool,
                serde_json::to_string(&c.actor)?, c.approval()],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    ).optional()?.ok_or_else(private)?;
    let settings: Value = serde_json::from_str(&profile)?;
    let tools: Vec<String> = serde_json::from_value(settings.get("tools").cloned().unwrap_or(json!([])))?;
    for name in [LIST, tool] {
        if !tools.is_empty()
            && !tools.iter().any(|p| p.strip_suffix('*').map_or(p == name, |prefix| name.starts_with(prefix)))
        {
            return Err(private());
        }
    }
    // A hold can come and go while an approval is on screen. Restoring
    // the earlier time zone or lifting the hold does not restore an old ID.
    let revision: Option<i64> = tx.query_row(
        "SELECT max(seq) FROM events WHERE entity_id=?1 AND workspace_id=?1 AND topic IN ('holds','workspaces')",
        [ws], |r| r.get(0),
    )?;
    let denies: Vec<_> =
        policy::list(tx, ws)?.into_iter().filter(|p| p.enabled && p.rule == policy::Rule::Deny).collect();
    Ok(util::sha256_hex(&serde_json::to_vec(&(
        &c.actor, chat, message, profile, choice, w, revision, denies,
    ))?))
}

fn open(c: &Ctx, tx: &Tx, tool: &str) -> Result<FollowUpPage> {
    let scope = scope(c, tx, tool)?;
    let ws = c.workspace()?;
    let agent = c.actor.agent_id().ok_or_else(private)?;
    let p = util::place(tx, ws)?;
    let today = p.day(tx.now);
    let selected = primary(tx, ws, tx.now)?;
    let across = selected.available && selected.agent_id.as_deref() == Some(agent);
    let key = c.k.ext::<HandleKey>().ok_or_else(private)?;
    // A rule may narrow this read to specific records. A page-level yes
    // can cover a restricted item only when the page itself needs a yes.
    let read = |object_id| {
        let facts = Facts { object_id, ..Default::default() };
        policy::decide(
            tx,
            &policy::Question {
                workspace_id: ws,
                agent_id: Some(agent),
                workflow_id: None,
                authors: &[],
                tool: LIST,
                usual: Effect::Read,
                effect: Effect::Read,
                facts: &facts,
                autonomy: Autonomy::Suggest,
                timezone: p.tz.name(),
            },
        )
        .map(|d| d.rule)
    };
    let general = read(None)?;
    if general == policy::Rule::Deny {
        return Err(private());
    }
    let mut items = vec![];
    let mut shown = tx.prepare_cached(
        "SELECT id,agent_id,shown_at,snooze_until FROM briefing_updates
         WHERE workspace_id=? AND fingerprint=? AND state='shown' AND shown_at<=?
           AND (snooze_until IS NULL OR snooze_until<=?) AND (? OR agent_id=?)
           AND (agent_id IS NULL OR EXISTS(SELECT 1 FROM agents a WHERE a.id=briefing_updates.agent_id
              AND a.workspace_id=briefing_updates.workspace_id AND a.hidden=0 AND a.state='active'))",
    )?;
    // Home's evidence rules include the requesting agent's source grants,
    // current inbox assignment, opt-outs and resolution of the underlying work.
    for source in evidence::fresh(tx, ws, today, agent, evidence::View::FollowUps)? {
        let Some((update, owner, at, until)) = shown
            .query_row(params![ws, source.fingerprint(), tx.now, tx.now, across, agent], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, Ms>(2)?,
                    r.get::<_, Option<Ms>>(3)?,
                ))
            })
            .optional()?
        else {
            continue;
        };
        let rule = read(Some(source.source_id.clone()))?;
        if rule == policy::Rule::Deny || (rule == policy::Rule::Ask && general != policy::Rule::Ask) {
            continue;
        }
        let version: String = match source.kind {
            evidence::Kind::Reply => tx.query_row(
                "SELECT json_array(t.updated_at,t.assigned_agent,t.person_id,t.connection_id,
                   (SELECT id FROM inbox_messages WHERE workspace_id=t.workspace_id AND thread_id=t.id
                    AND direction='in' ORDER BY received_at DESC,rowid DESC LIMIT 1))
                 FROM inbox_threads t WHERE t.workspace_id=? AND t.id=?",
                [ws, &source.source_id],
                |r| r.get(0),
            )?,
            _ => tx.query_row(
                "SELECT CAST(version AS TEXT) FROM objects WHERE workspace_id=? AND id=?",
                [ws, &source.source_id],
                |r| r.get(0),
            )?,
        };
        let snapshot = serde_json::to_vec(&(
            &scope,
            &selected.agent_id,
            selected.revision,
            &update,
            &owner,
            at,
            until,
            &source,
            version,
        ))?;
        let id = util::hmac_hex(key.0.expose().as_bytes(), &snapshot);
        items.push(PrivateFollowUp {
            id,
            agent_id: owner,
            kind: source.kind,
            title: source.title,
            on_date: source.on_date,
            received_at: source.received_at,
            update,
            source: source.source_id,
        });
    }
    Ok(FollowUpPage { timezone: p.tz.name().into(), items, more: false })
}

fn select(c: &Ctx, tx: &Tx, i: &ChangeFollowUp) -> Result<(PrivateFollowUp, Option<Ms>)> {
    let page = open(c, tx, CHANGE)?;
    let item = page.items.into_iter().find(|x| x.id == i.id).ok_or_else(changed)?;
    let until = match (i.action, i.until.as_deref()) {
        (FollowUpAction::Snooze, Some(s)) => {
            let local = NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").map_err(|_| invalid_time())?;
            let tz = util::place(tx, c.workspace()?)?.tz;
            let at = tz.from_local_datetime(&local).single().ok_or_else(invalid_time)?.timestamp_millis();
            if local.format("%Y-%m-%d %H:%M").to_string() != s || at <= tx.now {
                return Err(invalid_time());
            }
            Some(at)
        }
        (FollowUpAction::Complete | FollowUpAction::Dismiss, None) => None,
        _ => return Err(Error::invalid("Give a local time only when snoozing a follow-up.")),
    };
    Ok((item, until))
}

fn review(c: &Ctx, i: ChangeFollowUp) -> Result<Vec<Shown>> {
    c.write(|tx| {
        let (item, _) = select(c, tx, &i)?;
        let action = match i.action {
            FollowUpAction::Complete => Shown::new("Mark follow-up complete", item.title),
            FollowUpAction::Dismiss => Shown::new("Dismiss follow-up", item.title),
            FollowUpAction::Snooze => Shown::new("Snooze follow-up", item.title),
        };
        let mut lines = vec![action, Shown::new("Source record", item.source)];
        if let Some(until) = i.until {
            let tz = util::place(tx, c.workspace()?)?.tz;
            lines.push(Shown::new("Snooze until", format!("{until} {tz}")));
        }
        Ok(lines)
    })
}

fn change(c: &Ctx, i: ChangeFollowUp) -> Result<()> {
    let ws = c.workspace()?;
    let approval = c.approval().ok_or_else(private)?;
    c.write(|tx| {
        let request = approval::get(tx, approval)?;
        if request.actor != c.actor
            || request.workspace_id != ws
            || request.tool != CHANGE
            || request.state != ApprovalState::Approved
        {
            return Err(private());
        }
        let (item, until) = select(c, tx, &i)?;
        if let Some(until) = until {
            tx.execute(
                "UPDATE briefing_updates SET snooze_until=?, updated_at=? WHERE id=? AND workspace_id=?",
                params![until, tx.now, item.update, ws],
            )?;
            tx.emit(NewEvent::new(ws, "briefing_updates", "snoozed", &item.update, json!({})))?;
        } else {
            let resolution =
                if matches!(i.action, FollowUpAction::Complete) { "completed" } else { "dismissed" };
            tx.execute(
                "UPDATE briefing_updates SET resolution=? WHERE id=? AND workspace_id=?",
                params![resolution, item.update, ws],
            )?;
            tx.advance::<HomeUpdateMachine>(&item.update, HomeUpdateEvent::Dismiss, Some(resolution))?;
        }
        Ok(())
    })
}

fn page(c: &Ctx, tx: &Tx, i: PrivateFollowUps) -> Result<FollowUpPage> {
    let mut page = open(c, tx, LIST)?;
    page.items = page.items.into_iter().skip(i.offset as usize).collect();
    page.more = page.items.len() > PAGE;
    page.items.truncate(PAGE);
    Ok(page)
}

// A rule can require a yes even for reading. Bind that yes to the exact
// page so a promotion or a newly offered item cannot widen it while waiting.
fn page_digest(page: &FollowUpPage) -> Result<String> {
    Ok(util::sha256_hex(&serde_json::to_vec(page)?))
}

fn list(c: &Ctx, i: PrivateFollowUps) -> Result<FollowUpPage> {
    c.write(|tx| {
        let page = page(c, tx, i)?;
        if let Some(id) = c.approval() {
            let a = approval::get(tx, id)?;
            if a.actor != c.actor
                || a.workspace_id != c.workspace()?
                || a.tool != LIST
                || a.state != ApprovalState::Approved
                || a.facts.shown.first().and_then(|line| line.digest.as_ref()) != Some(&page_digest(&page)?)
            {
                return Err(changed());
            }
        } else if !tx
            .prepare_cached("SELECT 1 FROM runs WHERE id=? AND state='working' AND turn_open=1")?
            .exists([c.actor.run_id().ok_or_else(private)?])?
        {
            return Err(private());
        }
        Ok(page)
    })
}

// The owner may have changed the room, the source or the agent while the
// provider was finishing its last turn. Rebuild with today's permissions and
// require the very same page the owner saw, including its request-bound IDs.
fn for_delivery(c: &Ctx, tx: &Tx, a: &approval::Approval) -> Result<Value> {
    if a.actor != c.actor
        || a.workspace_id != c.workspace()?
        || a.tool != LIST
        || a.state != ApprovalState::Done
    {
        return Err(private());
    }
    let current = page(c, tx, chausar_kernel::op::parse(a.input.clone())?)?;
    if a.facts.shown.first().and_then(|line| line.digest.as_ref()) != Some(&page_digest(&current)?) {
        return Err(changed());
    }
    let value = serde_json::to_value(current)?;
    if a.result.as_ref() != Some(&value) {
        return Err(changed());
    }
    Ok(value)
}

pub(super) fn register(s: &mut Setup) {
    s.provide(Arc::new(approval::RecheckFollowUps(for_delivery)));
    // A restarted engine requires a fresh list, including for an old pending request.
    s.provide(Arc::new(HandleKey(Secret::new(uuid::Uuid::new_v4().to_string()))));
    s.ops.add(
        Op::read(LIST, "List private follow-ups")
            .facts_in(crate::says::of(LIST))
            .describe("In the owner's direct chat, list open Home follow-ups. The primary agent sees permitted items across agents. Others see their own. Use the returned id with briefings.change_follow_up. For more, increase offset by 12.")
            .shows_or(|c, v| async move {
                let i: PrivateFollowUps = chausar_kernel::op::parse(v)?;
                let mut line = Shown::new("List private follow-ups starting at", i.offset.saturating_add(1).to_string());
                line.digest = Some(c.write(|tx| page_digest(&page(&c, tx, i)?))?);
                Ok(vec![line])
            }),
        |c: Ctx, i: PrivateFollowUps| async move { list(&c, i) },
    );
    s.ops.add(
        Op::write(CHANGE, "Change a private follow-up")
            .describe("Complete, dismiss or snooze one open follow-up. List first with briefings.private_follow_ups in this request. Snooze until YYYY-MM-DD HH:MM in the returned time zone. Only the reminder changes. Never sends a message or settles the source.")
            .owners_yes("Only the owner can confirm a change to a private follow-up.")
            .facts_in(|c, v| async move {
                // The opaque ID commits to the live item. Object-specific
                // rules still need the actual source, even before asking.
                let summary = crate::says::facts(&c, CHANGE, &v).summary;
                let content = Some(util::sha256_hex(v.to_string().as_bytes()));
                let object_id = chausar_kernel::op::parse(v)
                    .and_then(|i| c.write(|tx| select(&c, tx, &i)))
                    .ok().map(|(item, _)| item.source);
                Facts { object_id, content, summary, ..Facts::default() }
            })
            .shows_or(|c, v| async move { review(&c, chausar_kernel::op::parse(v)?) }),
        |c: Ctx, i: ChangeFollowUp| async move { change(&c, i) },
    );
}
