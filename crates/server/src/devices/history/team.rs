//! Project at write time. Old server history has display names only, so it cannot
//! be safely attributed to a team, even when a workspace name looks unique.
use super::{AccessChange, AccessIdentity, AccessScope, Grant, distinguish};
use crate::devices::team_admin;
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{Actor, Ctx, Empty, Op, Result, Role, Setup, Tx};

pub(super) struct Team {
    ws: String,
    member: String,
    room: String,
}

impl Grant {
    pub(super) fn team(&self, db: &Connection) -> Result<Option<Team>> {
        let Some(ids) = crate::teammates::seen(self.rooms.as_deref()).workspaces else { return Ok(None) };
        Ok(db
            .query_row(
                "SELECT t.shared_id,CASE ?1 WHEN t.first_id THEN t.first_name ELSE t.second_name END,w.name
             FROM device_teams t JOIN workspaces w ON w.id=t.shared_id WHERE ?1 IN (t.first_id,t.second_id)",
                [&self.personal],
                |r| Ok(Team { ws: r.get(0)?, member: r.get(1)?, room: r.get(2)? }),
            )
            .optional()?
            .filter(|t| self.role != Role::Owner && ids.contains(&t.ws)))
    }
}

impl Team {
    fn scope(&self, role: Role) -> AccessScope {
        AccessScope {
            role,
            rooms: Some(vec![self.room.clone()]),
            workspace_levels: vec![],
            custom_roles: None,
            agent_changes: None,
        }
    }

    pub(super) fn levels(
        &self,
        tx: &Tx,
        c: &Ctx,
        device: &str,
        ws: &str,
        before: Role,
        after: &AccessScope,
    ) -> Result<()> {
        if self.ws != ws {
            return Ok(());
        }
        // Only a confirmed team admin can change another device as a non-owner.
        let by = if let Actor::Person { device_id, .. } = &c.actor {
            super::grant(tx, device_id)?
                .map(|g| g.team(tx))
                .transpose()?
                .flatten()
                .filter(|t| t.ws == ws)
                .map(|t| distinguish(&t.member, device_id))
        } else {
            None
        };
        let mut granted = self.scope(after.role);
        granted.agent_changes.clone_from(&after.agent_changes);
        append(
            tx,
            ws,
            AccessChange {
                seq: 0,
                at: tx.now,
                kind: "agents".into(),
                device: distinguish(&self.member, device),
                identity: Some(AccessIdentity::shared(ws, device)),
                changed_by: by,
                prior: Some(self.scope(before)),
                granted: Some(granted),
            },
        )
    }
}

pub(super) fn membership(tx: &Tx, kind: &str, prior: Option<&Grant>, granted: Option<&Grant>) -> Result<()> {
    let old = prior.map(|g| g.team(tx)).transpose()?.flatten();
    let new = granted.map(|g| g.team(tx)).transpose()?.flatten();
    // A change only to unrelated rooms must not create a visible history entry.
    if kind == "workspaces" && old.is_some() && new.is_some() {
        return Ok(());
    }
    let Some(team) = old.as_ref().or(new.as_ref()) else { return Ok(()) };
    let Some(device) = prior.or(granted) else { return Ok(()) };
    let by = matches!(kind, "left" | "left_server").then(|| team.member.clone());
    append(
        tx,
        &team.ws,
        AccessChange {
            seq: 0,
            at: tx.now,
            kind: kind.into(),
            device: distinguish(&team.member, &device.id),
            identity: Some(AccessIdentity::shared(&team.ws, &device.id)),
            changed_by: by,
            prior: prior.zip(old.as_ref()).map(|(g, t)| t.scope(g.role)),
            granted: granted.zip(new.as_ref()).map(|(g, t)| {
                let mut scope = t.scope(g.role);
                scope.workspace_levels.extend(g.levels.get(&t.ws).cloned());
                scope
            }),
        },
    )
}

pub(in crate::devices) fn admin(tx: &Tx, ws: &str, id: &str, enabled: bool, reader: bool) -> Result<()> {
    let (name, member, room): (String, String, String) = tx.query_row(
        "SELECT d.name,CASE d.team_room WHEN t.first_id THEN t.first_name WHEN t.second_id THEN t.second_name ELSE '' END,w.name
         FROM devices d JOIN device_teams t ON t.shared_id=? JOIN workspaces w ON w.id=t.shared_id WHERE d.id=?",
        [ws, id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let kind = match (reader, enabled) {
        (true, true) => "history_granted",
        (true, false) => "history_ended",
        (false, true) => "admin_granted",
        (false, false) => "admin_ended",
    };
    let scope = AccessScope {
        role: Role::Member,
        rooms: Some(vec![room]),
        workspace_levels: vec![],
        custom_roles: None,
        agent_changes: None,
    };
    append(
        tx,
        ws,
        AccessChange {
            seq: 0,
            at: tx.now,
            kind: kind.into(),
            device: distinguish(&member, id),
            identity: Some(AccessIdentity::shared(ws, id)),
            changed_by: None,
            prior: None,
            granted: Some(scope.clone()),
        },
    )?;
    let identity = super::lookup(tx, id, true)?.map(|g| AccessIdentity::server(tx, &g, None)).transpose()?;
    super::insert(tx, kind, &distinguish(&name, id), None, identity, None, Some(scope))
}

fn append(tx: &Tx, ws: &str, mut change: AccessChange) -> Result<()> {
    change.seq = tx.query_row(
        "SELECT coalesce(max(seq),0)+1 FROM device_team_history WHERE shared_id=?",
        [ws],
        |r| r.get(0),
    )?;
    tx.execute(
        "INSERT INTO device_team_history(shared_id,seq,change) VALUES(?,?,?)",
        params![ws, change.seq, serde_json::to_string(&change)?],
    )?;
    tx.execute(
        "DELETE FROM device_team_history WHERE shared_id=? AND seq<=?",
        params![ws, change.seq - 500],
    )?;
    Ok(())
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("team_access.history", "Review changes to team access").ui_only().owner_only(),
        |c: Ctx, _: Empty| async move {
            let ws = c.workspace()?;
            c.read(|db| {
                let db = db.unchecked_transaction()?;
                if !c.is_host_owner() || c.model_request().is_some() || c.approval().is_some() {
                    team_admin::check_history(&c, &db)?;
                }
                let mut q = db.prepare(
                    "SELECT change FROM device_team_history WHERE shared_id=? ORDER BY seq DESC LIMIT 500",
                )?;
                let mut changes = Vec::new();
                for row in q.query_map([ws], |r| r.get::<_, String>(0))? {
                    if let Ok(change) = serde_json::from_str::<AccessChange>(&row?) {
                        changes.push(change);
                    }
                }
                Ok(changes)
            })
        },
    );
}
