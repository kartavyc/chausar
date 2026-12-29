//! A workspace grant is the access boundary. A team room is an additional
//! restriction on issuing grants, not a new right to read a workspace.
use super::{owner_only, teams};
use crate::teammates;
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{Actor, Ctx, DONE, Done, Effect, Empty, Error, Op, Result, Role, Setup, Tx};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

fn reserved(db: &Connection, room: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM device_teams WHERE ? IN (first_id,second_id))",
        [room],
        |r| r.get(0),
    )?)
}

/// Returns false when an unrelated workspace, blanket access, or an old code
/// would add a reader to someone's team room. Owner devices are never private.
pub(crate) fn permitted(db: &Connection, raw: &str, confirmed: Option<&str>) -> Result<bool> {
    let Some(ids) = teammates::seen(Some(raw)).workspaces else {
        return Ok(!db.query_row("SELECT EXISTS(SELECT 1 FROM device_teams)", [], |r| r.get::<_, bool>(0))?);
    };
    if ids.is_empty() {
        return Ok(false);
    }
    for id in &ids {
        if Some(id.as_str()) != confirmed && reserved(db, id)? {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(crate) fn protect(db: &Connection, raw: &str, confirmed: Option<&str>) -> Result<()> {
    if !permitted(db, raw, confirmed)? {
        return Err(Error::invalid(
            "Choose specific workspaces. For a team member’s personal space, use their saved team in Phones and computers.",
        ));
    }
    Ok(())
}

/// If access to a personal room is removed, ticking the room again later must
/// not silently reconnect the device. It needs a new team invitation.
pub(crate) fn change(tx: &Tx, id: &str, role: Role, raw: &str) -> Result<()> {
    let old: Option<String> =
        tx.query_row("SELECT team_room FROM devices WHERE id=? AND revoked_at IS NULL", [id], |r| r.get(0))?;
    if role != Role::Owner {
        protect(tx, raw, old.as_deref())?;
    }
    if old.is_some() {
        super::invites::cancel_sponsored(tx, id)?;
    }
    super::task_people::restrict(tx, id, raw)?;
    if let Some(room) = old
        && (role == Role::Owner || !teammates::seen(Some(raw)).workspaces.is_some_and(|w| w.contains(&room)))
    {
        tx.execute("UPDATE devices SET team_room=NULL WHERE id=?", [id])?;
    }
    Ok(())
}

/// The original phone must still have the same member access when a second
/// device joins. A revoked or downgraded phone can't sponsor an unused code.
pub(super) fn source_valid(db: &Connection, device: &str, room: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM devices d JOIN device_teams t ON d.team_room IN (t.first_id,t.second_id)
       WHERE d.id=?1 AND d.team_room=?2 AND d.revoked_at IS NULL AND d.role='member'
       AND json_valid(d.workspaces)
       AND EXISTS(SELECT 1 FROM json_each(d.workspaces) WHERE value=t.shared_id)
       AND EXISTS(SELECT 1 FROM json_each(d.workspaces) WHERE value=?2))",
        params![device, room],
        |r| r.get(0),
    )?)
}

#[derive(Deserialize, JsonSchema)]
struct ConfirmTeamDevice {
    id: String,
    name: String,
    role: Role,
    shared_id: String,
    personal_id: String,
    member: String,
}

/// No membership is inferred from a display name. This can only attest an
/// existing exact two-room grant after the host reviews the device.
fn confirm(tx: &Tx, i: &ConfirmTeamDevice) -> Result<Done> {
    let invalid = || Error::invalid("Check the device and both workspaces before confirming this person.");
    let role = super::role_str(i.role);
    if i.role == Role::Owner {
        return Err(invalid());
    }
    let current:Option<String>=tx.query_row(
       "SELECT workspaces FROM devices WHERE id=? AND name=? AND role=? AND revoked_at IS NULL AND team_room IS NULL",
       params![i.id,i.name,role],|r|r.get(0)).optional()?.flatten();
    let Some(ids) = teammates::seen(current.as_deref()).workspaces else {
        return Err(invalid());
    };
    if ids.len() != 2 || !ids.contains(&i.personal_id) || !ids.contains(&i.shared_id) {
        return Err(invalid());
    }
    let ok = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM device_teams WHERE shared_id=?1 AND
         ((first_id=?2 AND first_name=?3) OR (second_id=?2 AND second_name=?3)))",
        params![i.shared_id, i.personal_id, i.member],
        |r| r.get::<_, bool>(0),
    )?;
    if !ok {
        return Err(invalid());
    }
    tx.execute("UPDATE devices SET team_room=? WHERE id=?", params![i.personal_id, i.id])?;
    teams::changed(tx, "updated", &i.id)?;
    Ok(DONE)
}

#[derive(Serialize, JsonSchema)]
struct MemberRooms {
    team_id: String,
    shared_id: String,
    personal_id: String,
    /// A prior unrelated grant could also see this room. Its existence is enough to warn.
    needs_review: bool,
}

fn member_rooms(db: &Connection, device: &str, ws: &str) -> Result<Option<MemberRooms>> {
    let Some(scope) = teammates::theirs(db, device)? else { return Ok(None) };
    let row = db
        .query_row(
            "SELECT t.id,t.shared_id,d.team_room FROM devices d
        JOIN device_teams t ON d.team_room IN (t.first_id,t.second_id)
        JOIN workspaces a ON a.id=d.team_room AND a.kind='personal' AND a.state='active'
        JOIN workspaces b ON b.id=t.shared_id AND b.kind='business' AND b.state='active'
        WHERE d.id=? AND d.role!='owner' AND d.revoked_at IS NULL AND ? IN (d.team_room,t.shared_id)",
            params![device, ws],
            |r| {
                Ok(MemberRooms {
                    team_id: r.get(0)?,
                    shared_id: r.get(1)?,
                    personal_id: r.get(2)?,
                    needs_review: false,
                })
            },
        )
        .optional()?;
    let Some(mut rooms) = row else { return Ok(None) };
    if !scope.contains(&rooms.shared_id) || !scope.contains(&rooms.personal_id) {
        return Ok(None);
    }
    rooms.needs_review=db.query_row(
        "SELECT EXISTS(SELECT 1 FROM devices d WHERE role!='owner' AND revoked_at IS NULL
          AND team_room IS NOT ?1 AND (workspaces IS NULL OR workspaces='*'
          OR EXISTS (SELECT 1 FROM json_each(CASE WHEN json_valid(workspaces) THEN workspaces ELSE '[]' END) WHERE value=?1)))",
        [&rooms.personal_id],|r|r.get(0))?;
    Ok(Some(rooms))
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::new(Effect::Admin, "devices.confirm_team_device", "Confirm the member using this device")
            .ui_only(),
        |c: Ctx, i: ConfirmTeamDevice| async move {
            owner_only(&c)?;
            c.write(|tx| {
                let result = confirm(tx, &i)?;
                super::history::record(super::history::confirmed(tx, &c, &i.id));
                Ok(result)
            })
        },
    );
    s.ops.add(
        Op::read("people.team_rooms", "Open my team and personal chats").ui_only(),
        |c: Ctx, _: Empty| async move {
            let ws = c.workspace()?;
            let Actor::Person { device_id, .. } = &c.actor else { return Ok(None) };
            c.read(|db| {
                let snapshot = db.unchecked_transaction()?;
                member_rooms(&snapshot, device_id, ws)
            })
        },
    );
}
