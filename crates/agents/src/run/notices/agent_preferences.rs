//! Notification choices belong to the host owner or one continuous member grant in one workspace.
use crate::agent::Notify;
use chausar_kernel::kernel::ChatReaders;
use chausar_kernel::people::{agents::AgentLevel, nothing_here};
use chausar_kernel::{Actor, ById, Ctx, Error, Op, Result, Role, Setup};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum AgentNotificationMode {
    Inherit,
    Everything,
    NeedsYou,
    Nothing,
}

#[derive(Serialize, JsonSchema)]
struct AgentNotificationPreference {
    mode: AgentNotificationMode,
    default_notify: Notify,
    effective_notify: Notify,
    revision: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AgentNotificationChange {
    id: String,
    mode: AgentNotificationMode,
    revision: String,
}

pub(super) fn reader_key<'a>(c: &Ctx, cursor: Option<&'a str>) -> Option<&'a str> {
    if c.is_host_owner() && c.approval().is_none() {
        return Some("owner");
    }
    if !matches!(c.actor, Actor::Person { role: Role::Member, .. }) || c.k.ext::<ChatReaders>().is_none() {
        return None;
    }
    // The server's ChatReaders resolver returns this stand-in when the pairing
    // is no longer an active member in the workspace.
    cursor.filter(|key| !key.starts_with("unlinked:"))
}

/// Keep personal levels out of the shared profile, copy review and change events.
pub(crate) fn apply_reader_levels(
    c: &Ctx,
    db: &Connection,
    cursor: Option<&str>,
    agents: &mut [crate::agent::Agent],
) -> Result<()> {
    let Some(reader) = reader_key(c, cursor) else { return Ok(()) };
    let mut q = db.prepare_cached(
        "SELECT a.id,p.mode FROM agents a JOIN agent_notification_preferences p
         ON p.agent_id=a.id AND p.reader=?2
         WHERE a.workspace_id=?1 AND a.hidden=0 AND a.state<>'archived' AND p.mode<>'inherit'",
    )?;
    let levels = q
        .query_map(params![c.workspace()?, reader], |r| {
            Ok((r.get::<_, String>(0)?, chausar_kernel::enum_col::<Notify>(r, "mode")?))
        })?
        .collect::<rusqlite::Result<std::collections::HashMap<_, _>>>()?;
    for agent in agents {
        agent.reader_notify = levels.get(&agent.id).copied();
    }
    Ok(())
}

fn current(c: &Ctx, db: &Connection, id: &str, reader: &str) -> Result<AgentNotificationPreference> {
    let ws = c.workspace()?;
    c.k.check_agent_access(db, &c.actor, ws, id, AgentLevel::View)?;
    let (mode, default_notify, saved): (AgentNotificationMode, Notify, String) = db
        .prepare_cached(
            "SELECT coalesce(p.mode,'inherit') AS mode,
                    coalesce(json_extract(a.profile,'$.notify'),'needs_you') AS default_notify,
                    coalesce(p.revision,'')
             FROM agents a LEFT JOIN agent_notification_preferences p ON p.agent_id=a.id AND p.reader=?3
             WHERE a.workspace_id=?1 AND a.id=?2 AND a.hidden=0 AND a.state<>'archived'",
        )?
        .query_row(params![ws, id, reader], |r| {
            Ok((
                chausar_kernel::enum_col(r, "mode")?,
                chausar_kernel::enum_col(r, "default_notify")?,
                r.get(2)?,
            ))
        })
        .optional()?
        .ok_or_else(nothing_here)?;
    let default = chausar_kernel::enum_str(&default_notify)?;
    let revision = hex::encode(Sha256::digest(format!("{ws}\0{id}\0{reader}\0{default}\0{saved}")));
    let effective_notify = match mode {
        AgentNotificationMode::Inherit => default_notify,
        AgentNotificationMode::Everything => Notify::Everything,
        AgentNotificationMode::NeedsYou => Notify::NeedsYou,
        AgentNotificationMode::Nothing => Notify::Nothing,
    };
    Ok(AgentNotificationPreference { mode, default_notify, effective_notify, revision })
}

fn save(c: &Ctx, change: AgentNotificationChange) -> Result<AgentNotificationPreference> {
    c.write(|tx| {
        let cursor = crate::conversation::read_key(c, tx)?;
        let reader = reader_key(c, cursor.as_deref()).ok_or_else(nothing_here)?;
        let previous = current(c, tx, &change.id, reader)?;
        if previous.revision != change.revision {
            return Err(Error::conflict(
                "This setting changed elsewhere. Check the latest text before saving.",
            ));
        }
        if previous.mode == change.mode {
            return Ok(previous);
        }
        // Keep a revision even when returning to inherit so an earlier edit cannot be replayed.
        tx.execute(
            "INSERT INTO agent_notification_preferences (agent_id,reader,mode,revision) VALUES (?1,?2,?3,?4)
             ON CONFLICT(agent_id,reader) DO UPDATE SET mode=excluded.mode,revision=excluded.revision",
            params![
                change.id,
                reader,
                chausar_kernel::enum_str(&change.mode)?,
                uuid::Uuid::new_v4().simple().to_string()
            ],
        )?;
        // This row is private. The reply updates this reader's view without a shared event.
        current(c, tx, &change.id, reader)
    })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("agents.notification_preference", "See your agent notification preference").ui_only(),
        |c: Ctx, i: ById| async move {
            c.read(|db| {
                let snapshot = db.unchecked_transaction()?;
                let cursor = crate::conversation::read_key(&c, &snapshot)?;
                let reader = reader_key(&c, cursor.as_deref()).ok_or_else(nothing_here)?;
                current(&c, &snapshot, &i.id, reader)
            })
        },
    );
    s.ops.add(
        Op::write("agents.set_notification_preference", "Save your agent notification preference")
            .ui_only()
            .for_team(),
        |c: Ctx, i: AgentNotificationChange| async move { save(&c, i) },
    );
}
