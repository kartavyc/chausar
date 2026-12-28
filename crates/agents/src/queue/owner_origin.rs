//! The owner role is shared by the host and paired owners. Keep that distinction
//! with the instruction, separately from the sender shown in the transcript.

use chausar_kernel::{Actor, Ctx, Result, Role, Tx};
use rusqlite::{OptionalExtension, params};

pub(crate) const MIGRATION: &str = include_str!("owner_origin.sql");
pub(crate) const INSTRUCTIONS_MIGRATION: &str = include_str!("channel_instruction_origins.sql");

fn owner_is_authenticated(c: &Ctx) -> bool {
    c.actor == Actor::Owner && (!c.is_paired() || c.authenticated_device().is_some())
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
             JOIN conversations c ON c.id=m.conversation_id AND c.kind='group' WHERE m.id=?1",
            params![id, serde_json::to_string(devices)?],
        )?;
    }
    Ok(())
}

pub(super) fn save_queue(tx: &Tx, id: &str, devices: Option<&[String]>) -> Result<()> {
    if let Some(devices) = devices {
        tx.execute(
            "INSERT INTO channel_owner_origins(queue_id,devices) SELECT q.id, ?2 FROM queued_messages q
             JOIN conversations c ON c.id=q.conversation_id AND c.kind='group' WHERE q.id=?1",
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
         WHERE r.id=?1 AND r.kind='chat' AND c.kind='group'",
        params![run, input, role, device],
    )?;
    Ok(())
}

pub(crate) fn inputs_are_current(tx: &Tx, run: &crate::run::Run) -> Result<bool> {
    let mut q = tx.prepare_cached(
        "SELECT o.devices FROM run_inputs i LEFT JOIN messages m
           ON m.id=i.ref AND m.conversation_id=?2 AND m.workspace_id=?3
         LEFT JOIN channel_owner_origins o ON o.message_id=m.id
         WHERE i.run_id=?1 AND i.kind='message' AND i.ref IS NOT NULL
           AND (m.sender='owner' OR m.id IS NULL)",
    )?;
    // Steering is persisted before the push is acknowledged. Check those inputs
    // too, and fail closed if an input's message or authenticated origin is gone.
    let origins = q.query_map(params![run.id, run.conversation_id, run.workspace_id], |row| {
        row.get::<_, Option<String>>(0)
    })?;
    for origin in origins {
        let Some(origin) = origin? else { return Ok(false) };
        for device in serde_json::from_str::<Vec<String>>(&origin)? {
            if !device_is_current(tx, &device)? {
                return Ok(false);
            }
        }
    }

    // A resume without a message reference and a question answer in news
    // both used to lose their origin. An empty result for those rows is not
    // evidence that the host was the author.
    let mut q = tx.prepare_cached(
        "SELECT role,device_id FROM channel_instruction_origins WHERE run_id=?1
         UNION ALL
         SELECT 'unknown',NULL FROM run_inputs i WHERE i.run_id=?1
           AND ((i.kind='message' AND i.ref IS NULL) OR (i.kind='news' AND i.ref GLOB 'question:*'))
           AND NOT EXISTS (SELECT 1 FROM channel_instruction_origins o WHERE o.input_id=i.id AND o.run_id=i.run_id)
         UNION ALL
         SELECT 'unknown',NULL FROM runs r WHERE r.id=?1 AND r.goal IS NOT NULL
           AND coalesce(r.goal_by->>'$.by.kind','owner') IN ('owner','person')
           AND NOT EXISTS (SELECT 1 FROM channel_instruction_origins o WHERE o.run_id=r.id AND o.input_id IS NULL)",
    )?;
    let origins =
        q.query_map([&run.id], |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?)))?;
    for origin in origins {
        let current = match origin? {
            (role, None) if role == "owner" => true,
            (role, Some(device)) if role == "owner" => device_is_current(tx, &device)?,
            (role, Some(device)) if role == "member" => tx.member_can_write(&device, &run.workspace_id)?,
            _ => false,
        };
        if !current {
            return Ok(false);
        }
    }
    Ok(true)
}
