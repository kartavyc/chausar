//! The owner role is shared by the host and paired owners. Keep that distinction
//! with the instruction, separately from the sender shown in the transcript.
//! Direct chats need the same proof as groups for delayed agent email. Never
//! infer an origin for an older message from its displayed sender.

use chausar_kernel::{Actor, Ctx, Result, Role, Tx};
use rusqlite::{OptionalExtension, params};

pub(crate) const MIGRATION: &str = include_str!("owner_origin.sql");
pub(crate) const INSTRUCTIONS_MIGRATION: &str = include_str!("channel_instruction_origins.sql");

fn owner_is_authenticated(c: &Ctx) -> bool {
    c.actor == Actor::Owner && (c.is_host_owner() || c.authenticated_device().is_some())
}

pub(super) fn authenticated(c: &Ctx) -> Option<Vec<String>> {
    owner_is_authenticated(c).then(|| c.authenticated_device().into_iter().map(str::to_owned).collect())
}

pub(super) fn include(devices: &mut Option<Vec<String>>, c: &Ctx) {
    if c.actor == Actor::Owner {
        *devices = devices.take().zip(authenticated(c)).map(|(a, b)| crate::hand::both(a, &b));
    }
}

pub(super) fn save_message(tx: &Tx, id: &str, devices: Option<&[String]>) -> Result<()> {
    if let Some(devices) = devices {
        tx.execute(
            "INSERT INTO channel_owner_origins(message_id,devices) SELECT m.id, ?2 FROM messages m
             JOIN conversations c ON c.id=m.conversation_id AND c.kind IN ('group','direct') WHERE m.id=?1",
            params![id, serde_json::to_string(devices)?],
        )?;
    }
    Ok(())
}

pub(super) fn save_queue(tx: &Tx, id: &str, devices: Option<&[String]>) -> Result<()> {
    if let Some(devices) = devices {
        tx.execute(
            "INSERT INTO channel_owner_origins(queue_id,devices) SELECT q.id, ?2 FROM queued_messages q
             JOIN conversations c ON c.id=q.conversation_id AND c.kind IN ('group','direct') WHERE q.id=?1",
            params![id, serde_json::to_string(devices)?],
        )?;
    }
    Ok(())
}

pub(super) fn queue_changed(tx: &Tx, c: &Ctx, m: &mut super::QueuedMessage) -> Result<()> {
    if c.actor == Actor::Owner && m.owner_devices.is_some() {
        include(&mut m.owner_devices, c);
        tx.execute("DELETE FROM channel_owner_origins WHERE queue_id=?", [&m.id])?;
        save_queue(tx, &m.id, m.owner_devices.as_deref())?;
    }
    Ok(())
}

pub(crate) fn message_edited(tx: &Tx, c: &Ctx, id: &str) -> Result<()> {
    if c.actor != Actor::Owner {
        return Ok(());
    }
    let mut devices: Option<Vec<String>> = tx
        .prepare_cached("SELECT devices FROM channel_owner_origins WHERE message_id=?")?
        .query_row([id], |row| chausar_kernel::json_col(row, "devices"))
        .optional()?;
    if devices.is_none() {
        return Ok(());
    }
    include(&mut devices, c);
    tx.execute("DELETE FROM channel_owner_origins WHERE message_id=?", [id])?;
    save_message(tx, id, devices.as_deref())
}

pub(crate) fn device_is_current(tx: &Tx, id: &str) -> Result<bool> {
    Ok(tx
        .prepare_cached("SELECT 1 FROM devices WHERE id=? AND role='owner' AND revoked_at IS NULL")?
        .exists([id])?)
}

/// Save the authenticated origin with a non-message instruction in the same
/// transaction. Goal edits have no input row and stay with the run itself.
pub(crate) fn save_instruction(tx: &Tx, c: &Ctx, run: &str, input: Option<i64>) -> Result<()> {
    let (role, device) = match &c.actor {
        Actor::Owner if owner_is_authenticated(c) => ("owner", c.authenticated_device()),
        Actor::Person { device_id, role: Role::Member } => ("member", Some(device_id.as_str())),
        _ => ("unknown", None),
    };
    tx.execute(
        "INSERT INTO channel_instruction_origins(run_id,input_id,role,device_id)
         SELECT r.id,?2,?3,?4 FROM runs r JOIN conversations c ON c.id=r.conversation_id
         WHERE r.id=?1 AND r.kind='chat' AND c.kind IN ('group','direct')",
        params![run, input, role, device],
    )?;
    Ok(())
}

fn instruction_is_current(tx: &Tx, workspace: &str, role: &str, device: Option<&str>) -> Result<bool> {
    match (role, device) {
        ("owner", None) => Ok(true),
        ("owner", Some(device)) => device_is_current(tx, device),
        ("member", Some(device)) => tx.member_can_write(device, workspace),
        _ => Ok(false),
    }
}

/// Approval payloads for a group chat can be resolved again after a restart. Check the
/// same instruction origin that is required when that run reads a shared folder.
/// `None` means the run is outside this group-chat authorship rule.
pub(crate) fn approval_input_is_current(tx: &Tx, run: &str, input: i64) -> Result<Option<bool>> {
    let origin: Option<(String, Option<String>, String)> = tx
        .prepare_cached(
            "SELECT coalesce(o.role,'unknown'),o.device_id,r.workspace_id FROM runs r
             JOIN conversations c ON c.id=r.conversation_id
             LEFT JOIN channel_instruction_origins o ON o.run_id=r.id AND o.input_id=?2
             WHERE r.id=?1 AND r.kind='chat' AND c.kind='group'
               AND r.parent_run_id IS NULL AND r.root_run_id=r.id",
        )?
        .query_row(params![run, input], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()?;
    origin
        .map(|(role, device, workspace)| instruction_is_current(tx, &workspace, &role, device.as_deref()))
        .transpose()
}

pub(crate) fn inputs_are_current(tx: &Tx, run: &crate::run::Run) -> Result<bool> {
    use crate::run::waits::kind;
    let mut q = tx.prepare_cached(
        "SELECT m.sender,m.device_id,o.devices FROM run_inputs i LEFT JOIN messages m
           ON m.id=i.ref AND m.conversation_id=?2 AND m.workspace_id=?3
         LEFT JOIN channel_owner_origins o ON o.message_id=m.id
         WHERE i.run_id=?1 AND i.kind=?4 AND i.ref IS NOT NULL",
    )?;
    // Steering is persisted before the push is acknowledged. Check those inputs
    // too, and fail closed if an input's message or authenticated origin is gone.
    let origins =
        q.query_map(params![run.id, run.conversation_id, run.workspace_id, kind::MESSAGE], |r| {
            Ok((
                r.get::<_, Option<String>>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, Option<String>>(2)?,
            ))
        })?;
    for origin in origins {
        let (sender, device, owners) = origin?;
        match (sender.as_deref(), device, owners) {
            (Some("owner"), None, Some(owners)) => {
                for device in serde_json::from_str::<Vec<String>>(&owners)? {
                    if !device_is_current(tx, &device)? {
                        return Ok(false);
                    }
                }
            }
            (Some("person"), Some(device), _) if tx.member_can_write(&device, &run.workspace_id)? => (),
            _ => return Ok(false),
        }
    }

    // Every input needs authenticated provenance except the messages checked above and
    // the engine's own status, recovery and self-check records. A generic news row can
    // hold an answer, an edited request, or a result shaped by a person. Its reference
    // and wording say nothing about who supplied it. Apply this to past and pending inputs.
    // Old answers may have gone straight to a waiting tool without a news row.
    // Only group approval origins count here. A direct wording review is
    // scoped to the reply library and cannot unlock delayed delivery.
    // A limited member also receives the engine's fixed tool restriction at
    // run creation. Only its exact, unreferenced text in a private member
    // chat is exempt. Never treat arbitrary news as an engine instruction.
    let mut q = tx.prepare_cached(
        "SELECT role,device_id FROM channel_instruction_origins WHERE run_id=?1
         UNION ALL
         SELECT 'unknown',NULL FROM run_inputs i WHERE i.run_id=?1
           AND NOT (i.kind=?2 AND i.ref IS NOT NULL OR i.kind IN (?3,?4,?5))
           AND NOT (i.kind='tool_blocked' AND i.ref IS NULL AND i.text=?7
                    AND EXISTS (SELECT 1 FROM conversations WHERE id=?8 AND origin GLOB ?9))
           AND NOT EXISTS (SELECT 1 FROM channel_instruction_origins o WHERE o.input_id=i.id AND o.run_id=i.run_id)
         UNION ALL
         SELECT 'unknown',NULL FROM approvals a WHERE a.workspace_id=?6
           AND a.state IN ('approved','done','failed','declined')
           AND a.actor->>'$.kind'='agent' AND a.actor->>'$.run_id'=?1
           AND NOT EXISTS (SELECT 1 FROM run_inputs i JOIN channel_instruction_origins o
             ON o.run_id=i.run_id AND o.input_id=i.id JOIN conversations c ON c.id=?8 AND c.kind='group'
             WHERE i.run_id=?1 AND i.ref='approval:'||a.id)
         UNION ALL
         SELECT 'unknown',NULL FROM runs r WHERE r.id=?1 AND r.goal IS NOT NULL
           AND coalesce(r.goal_by->>'$.by.kind','owner') IN ('owner','person')
           AND NOT EXISTS (SELECT 1 FROM channel_instruction_origins o WHERE o.run_id=r.id AND o.input_id IS NULL)",
    )?;
    let origins = q.query_map(
        params![
            run.id,
            kind::MESSAGE,
            kind::STATUS,
            kind::RESUME,
            kind::CHECK,
            run.workspace_id,
            super::request::BLOCK_NOTICE,
            run.conversation_id,
            format!("{}*", super::openai::member::PREFIX)
        ],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)),
    )?;
    for origin in origins {
        let (role, device) = origin?;
        if !instruction_is_current(tx, &run.workspace_id, &role, device.as_deref())? {
            return Ok(false);
        }
    }
    Ok(true)
}
