//! A saved team is the organization boundary. No team, actor, or room comes from the request.
use super::super::{task_people, team_access};
use super::managed_workspaces;
use chausar_kernel::event::audit::{PAGE_SIZE, team_download};
use chausar_kernel::kernel::OwnerDevices;
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{Actor, Code, Ctx, Empty, Error, Ms, Op, Result, Role, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[cfg(test)]
mod tests;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TeamAuditQuery {
    #[serde(default)]
    before: Option<i64>,
}

#[derive(Serialize, JsonSchema)]
struct TeamAuditScope {
    own_only: bool,
    limit: usize,
}

struct Access {
    rooms: BTreeSet<String>,
    since: Ms,
}

fn denied() -> Error {
    Error::new(Code::Denied, "Team audit access is unavailable.")
        .recovery("Open an active workspace in your saved team and check your device access.")
}

fn access(c: &Ctx, db: &Connection) -> Result<Option<Access>> {
    let ws = c.workspace()?;
    let active = managed_workspaces(db, ws)?;
    let Some(shared) = active.iter().find(|w| !w.personal) else { return Ok(None) };
    let mut rooms: BTreeSet<_> = active.iter().map(|w| w.id.clone()).collect();
    match &c.actor {
        Actor::Owner => {
            if c.is_paired() {
                let id = c.authenticated_device().ok_or_else(denied)?;
                let owners = c.k.ext::<OwnerDevices>().ok_or_else(denied)?;
                if (owners.0)(db, id)?.is_none() {
                    return Err(denied());
                }
            }
        }
        Actor::Person { device_id, role: Role::Member } => {
            if c.authenticated_device().is_some_and(|id| id != device_id) {
                return Err(denied());
            }
            let mut personal = None;
            for room in active.iter().filter(|w| w.personal) {
                if team_access::source_valid(db, device_id, &room.id)? {
                    personal = Some(room.id.clone());
                    break;
                }
            }
            let Some(personal) = personal else { return Ok(None) };
            rooms = BTreeSet::from([shared.id.clone(), personal]);
            // A limited agent grant in another room must not be bypassed via the open room.
            for id in &rooms {
                if task_people::active_member_grant(db, device_id, id)?.is_none()
                    || c.k.scope_in(db, device_id, id)?.is_some()
                {
                    return Ok(None);
                }
            }
        }
        _ => return Err(denied()),
    }
    if !rooms.contains(ws) {
        return Ok(None);
    }
    // Recovery can attach existing workspaces with history predating the team.
    let since =
        db.query_row("SELECT created_at FROM device_teams WHERE shared_id=?", [&shared.id], |r| r.get(0))?;
    Ok(Some(Access { rooms, since }))
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("audit.team_scope", "Check team audit access").ui_only(),
        |c: Ctx, _: Empty| async move {
            c.read(|db| {
                let snapshot = db.unchecked_transaction()?;
                Ok(access(&c, &snapshot)?
                    .map(|_| TeamAuditScope { own_only: !matches!(c.actor, Actor::Owner), limit: PAGE_SIZE }))
            })
        },
    );
    s.ops.add(
        Op::write("audit.team_export", "Download the team audit log").ui_only().for_team(),
        |c: Ctx, i: TeamAuditQuery| async move {
            if i.before.is_some_and(|seq| seq <= 0) {
                return Err(Error::invalid("Choose a valid audit log position."));
            }
            c.write(|tx| {
                let a = access(&c, tx)?.ok_or_else(denied)?;
                team_download(&c, tx, a.rooms, a.since, i.before)
            })
        },
    );
}
