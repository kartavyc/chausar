//! Task ownership follows a continuous member grant. A team invitation
//! explicitly links a second device to the member in the shared workspace.
//! Equal names, other rooms and replacement pairings do not do that.
use crate::teammates::seen;
use chausar_kernel::kernel::TaskPerson;
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{Actor, Result, Tx, new_id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct Keys {
    base: Option<String>,
    rooms: BTreeMap<String, String>,
}

impl Keys {
    fn seed<'a>(&'a self, ws: &str, device: &'a str) -> &'a str {
        self.rooms.get(ws).map(String::as_str).or(self.base.as_deref()).unwrap_or(device)
    }

    fn keep(&self, tx: &Tx, id: &str) -> Result<()> {
        tx.execute("UPDATE devices SET task_keys=? WHERE id=?", params![serde_json::to_string(self)?, id])?;
        Ok(())
    }
}

pub(super) fn reset(tx: &Tx, id: &str) -> Result<()> {
    Keys { base: Some(new_id("grant")), rooms: BTreeMap::new() }.keep(tx, id)
}

/// A narrower grant retains existing assignments for the rooms it keeps.
/// A future change cannot revive work in a room that was taken away.
pub(super) fn restrict(tx: &Tx, id: &str, raw: &str) -> Result<()> {
    let Some(next) = seen(Some(raw)).workspaces else { return Ok(()) };
    let (current, keys): (Option<String>, String) =
        tx.query_row("SELECT workspaces,task_keys FROM devices WHERE id=?", [id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    let old = seen(current.as_deref()).workspaces;
    if old.as_ref().is_some_and(|ids| ids.iter().all(|ws| next.contains(ws))) {
        return Ok(());
    }
    let before: Keys = serde_json::from_str(&keys)?;
    let mut after = Keys { base: Some(new_id("grant")), ..Default::default() };
    for ws in next {
        if old.as_ref().is_none_or(|ids| ids.contains(&ws)) {
            after.rooms.insert(ws.clone(), before.seed(&ws, id).into());
        }
    }
    after.keep(tx, id)
}

/// Called inside pairing, after the original device and both grants were
/// checked. The shared task identity travels to the additional device, and so does the owner's choice
/// of agents: a second device is no way around it.
pub(super) fn additional(tx: &Tx, invite: &str, id: &str) -> Result<()> {
    let source: Option<(String, String, String)> = tx
        .query_row(
            "SELECT d.id,d.task_keys,t.shared_id FROM pairings p
         JOIN devices d ON d.id=p.team_source AND d.team_room=p.team_room
         JOIN device_teams t ON d.team_room IN (t.first_id,t.second_id)
         WHERE p.id=? AND p.device_id=? AND d.role='member' AND d.revoked_at IS NULL",
            [invite, id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    if let Some((device, keys, ws)) = source {
        let before: Keys = serde_json::from_str(&keys)?;
        let mut after = Keys::default();
        after.rooms.insert(ws.clone(), before.seed(&ws, &device).into());
        after.keep(tx, id)?;
        tx.execute(
            "UPDATE devices SET agent_access=(SELECT agent_access FROM devices WHERE id=?) WHERE id=?",
            [device.as_str(), id],
        )?;
    }
    Ok(())
}

pub(super) fn key(ws: &str, seed: &str) -> String {
    super::hash(&format!("task-person\0{ws}\0{seed}"))
}

pub(crate) fn list(db: &Connection, ws: &str, actor: &Actor) -> Result<Vec<TaskPerson>> {
    let mut people = vec![TaskPerson {
        key: key(ws, "owner"),
        name: String::new(),
        mine: matches!(actor, Actor::Owner),
        owner: true,
    }];
    let mut q=db.prepare_cached(
        "SELECT d.id,d.name,d.task_keys,
            CASE WHEN d.team_room=t.first_id THEN t.first_name ELSE t.second_name END
         FROM devices d
         LEFT JOIN device_teams t ON t.shared_id=?1 AND d.team_room IN (t.first_id,t.second_id)
         WHERE d.role='member' AND d.revoked_at IS NULL AND
            (d.workspaces IS NULL OR d.workspaces='*' OR EXISTS(
              SELECT 1 FROM json_each(CASE WHEN json_valid(d.workspaces) THEN d.workspaces ELSE '[]' END) WHERE value=?1))
         ORDER BY d.name,d.id")?;
    let mut rows = q.query([ws])?;
    while let Some(row) = rows.next()? {
        let device: String = row.get(0)?;
        let name: String = row.get(1)?;
        let keys: Keys = serde_json::from_str(&row.get::<_, String>(2)?)?;
        let id = key(ws, keys.seed(ws, &device));
        let mine = matches!(actor,Actor::Person{device_id,..} if *device_id==device);
        if let Some(current) = people.iter_mut().find(|p| p.key == id) {
            current.mine |= mine;
        } else {
            people.push(TaskPerson {
                key: id,
                name: row.get::<_, Option<String>>(3)?.unwrap_or(name),
                mine,
                owner: false,
            });
        }
    }
    Ok(people)
}

/// The selected member's continuous reader grant, without a paired bearer.
pub(super) fn active_member_grant(db: &Connection, device: &str, ws: &str) -> Result<Option<String>> {
    let raw: Option<String> = db
        .prepare_cached(
            "SELECT task_keys FROM devices WHERE id=?1 AND role='member' AND revoked_at IS NULL
             AND platform IS NOT ?2 AND
             (workspaces IS NULL OR workspaces='*' OR EXISTS(
              SELECT 1 FROM json_each(CASE WHEN json_valid(workspaces) THEN workspaces ELSE '[]' END)
              WHERE value=?3))
             AND (scim_user IS NULL OR EXISTS(
              SELECT 1 FROM scim_users u JOIN scim_directories d ON d.id=u.directory
              WHERE u.id=devices.scim_user AND u.state='active' AND devices.workspaces=json_array(d.room)))",
        )?
        .query_row(params![device, super::chrome::PLATFORM, ws], |row| row.get(0))
        .optional()?;
    let Some(raw) = raw else { return Ok(None) };
    let keys: Keys = serde_json::from_str(&raw)?;
    Ok(Some(keys.seed(ws, device).to_owned()))
}

/// Share a read position only inside one uninterrupted grant. The original
/// device id remains the key for old positions until the grant changes.
pub(crate) fn reader(db: &Connection, ws: &str, device: &str) -> Result<chausar_kernel::kernel::ChatReader> {
    let mut seats = Vec::new();
    let mut q = db.prepare_cached(
        "SELECT id,task_keys FROM devices WHERE role='member' AND revoked_at IS NULL AND
         (workspaces IS NULL OR workspaces='*' OR EXISTS(
          SELECT 1 FROM json_each(CASE WHEN json_valid(workspaces) THEN workspaces ELSE '[]' END) WHERE value=?1))")?;
    let mut rows = q.query([ws])?;
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let keys: Keys = serde_json::from_str(&row.get::<_, String>(1)?)?;
        seats.push((keys.seed(ws, &id).to_owned(), id));
    }
    let Some((key, _)) = seats.iter().find(|(_, id)| id == device) else {
        // An unverified client must never receive another device's marker.
        return Ok(chausar_kernel::kernel::ChatReader {
            cursor: format!("unlinked:{device}"),
            devices: vec![device.to_owned()],
        });
    };
    Ok(chausar_kernel::kernel::ChatReader {
        cursor: key.clone(),
        devices: seats.iter().filter(|(seed, _)| seed == key).map(|(_, id)| id.clone()).collect(),
    })
}
