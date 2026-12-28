//! Access management stays with the engine that issued it. Team recovery needs stable workspace
//! references, never the codes themselves. No state to drift from the actual devices or pairings.
mod audit;

use super::{PairStart, owner_only};
use chausar_kernel::base::{
    ManagedWorkspace, ManagedWorkspaces, Workspace, WorkspaceCreate, WorkspaceKind, WorkspaceState,
    create_ready_workspace, workspace,
};
use chausar_kernel::rusqlite::{Connection, OptionalExtension, Row, params};
use chausar_kernel::{Ctx, Effect, Empty, Error, Kernel, NewEvent, Op, Result, Role, Setup, Tx};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

pub const MIGRATION: &str = "
CREATE TABLE device_teams(
 id TEXT PRIMARY KEY, shared_id TEXT NOT NULL UNIQUE,
 first_name TEXT NOT NULL, first_id TEXT NOT NULL UNIQUE,
 second_name TEXT NOT NULL, second_id TEXT NOT NULL UNIQUE,
 created_at INTEGER NOT NULL
) STRICT;";

#[derive(Debug, Serialize, JsonSchema)]
pub(super) struct PendingPairing {
    pub(super) id: String,
    name: Option<String>,
    role: Role,
    /// Absent for broad invitations. Do not return codes, fingerprints, or pairing URLs.
    pub(super) workspaces: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    team_room: Option<String>,
    expires_at: i64,
}

#[derive(Debug, Serialize, JsonSchema)]
struct DeviceTeam {
    id: String,
    shared_id: String,
    first_name: String,
    first_id: String,
    second_name: String,
    second_id: String,
    created_at: i64,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct TeamRoom {
    name: String,
    /// Supplied only after an owner explicitly selects this existing workspace for recovery.
    #[serde(default)]
    existing_id: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct DeviceTeamCreate {
    /// Unique to one setup attempt. A lost reply can be recovered via devices.teams.
    id: String,
    shared: TeamRoom,
    first_name: String,
    first: TeamRoom,
    second_name: String,
    second: TeamRoom,
    #[serde(default)]
    confirm_existing: bool,
}

fn load(r: &Row) -> chausar_kernel::rusqlite::Result<DeviceTeam> {
    Ok(DeviceTeam {
        id: r.get("id")?,
        shared_id: r.get("shared_id")?,
        first_name: r.get("first_name")?,
        first_id: r.get("first_id")?,
        second_name: r.get("second_name")?,
        second_id: r.get("second_id")?,
        created_at: r.get("created_at")?,
    })
}

pub(super) fn changed(tx: &Tx, kind: &str, id: &str) -> Result<()> {
    tx.emit(NewEvent {
        workspace_id: None,
        topic: "devices".into(),
        kind: kind.into(),
        entity_id: id.into(),
        data: json!({}),
    })?;
    Ok(())
}

pub(super) fn pending(db: &Connection, now: i64) -> Result<Vec<PendingPairing>> {
    let mut q = db.prepare(
        "SELECT id,name,role,workspaces,expires_at,team_room FROM pairings
        WHERE used_at IS NULL AND expires_at>? ORDER BY expires_at,id",
    )?;
    Ok(q.query_map([now], |r| {
        let role = serde_json::from_value(json!(r.get::<_, String>("role")?)).unwrap_or(Role::Viewer);
        let workspaces = if role == Role::Owner {
            None
        } else {
            crate::teammates::seen(r.get::<_, Option<String>>("workspaces")?.as_deref()).workspaces
        };
        Ok(PendingPairing {
            id: r.get("id")?,
            name: r.get("name")?,
            role,
            workspaces,
            expires_at: r.get("expires_at")?,
            team_room: r.get("team_room")?,
        })
    })?
    .collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?)
}

/// Both checks run under the very same write lock as creation or issuance. A code redeemed
/// while the dialog was open will have moved to the devices table and is checked there.
fn check_broad(tx: &Tx) -> Result<()> {
    if tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM devices WHERE revoked_at IS NULL AND role!='owner'
        AND (workspaces IS NULL OR workspaces='*'))",
        [],
        |r| r.get::<_, bool>(0),
    )? {
        return Err(Error::invalid(
            "A member or viewer can see every workspace. Limit their access in Phones and computers before starting.",
        ));
    }
    if pending(tx, tx.now)?.iter().any(|p| p.workspaces.is_none()) {
        return Err(Error::invalid(
            "An unused code grants access to every workspace. Cancel it in Phones and computers or wait for it to expire.",
        ));
    }
    Ok(())
}

fn existing(db: &Connection, id: &str, kind: WorkspaceKind) -> Result<Workspace> {
    let w = workspace(db, id)?;
    if w.kind != kind || w.state != WorkspaceState::Active {
        return Err(Error::invalid("Choose an active workspace of the right kind."));
    }
    Ok(w)
}

fn room(
    k: &Kernel,
    tx: &Tx,
    source: &Workspace,
    input: &TeamRoom,
    kind: WorkspaceKind,
    confirmed: bool,
) -> Result<String> {
    if let Some(id) = &input.existing_id {
        let found = existing(tx, id, kind)?;
        if !confirmed || found.name != input.name {
            return Err(Error::invalid(
                "Check the workspaces you selected and confirm who should have access.",
            ));
        }
        if tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM device_teams WHERE ? IN (shared_id,first_id,second_id))",
            [id],
            |r| r.get::<_, bool>(0),
        )? {
            return Err(Error::invalid(
                "This workspace already belongs to a saved team. Open that team to continue.",
            ));
        }
        return Ok(found.id);
    }
    let name = input.name.trim();
    if name.is_empty() || name.chars().count() > 100 || name.chars().any(char::is_control) {
        return Err(Error::invalid("Choose a workspace name of up to 100 characters."));
    }
    let mut names = tx.prepare("SELECT name FROM workspaces")?;
    for row in names.query_map([], |r| r.get::<_, String>(0))? {
        if row?.trim().to_lowercase() == name.to_lowercase() {
            return Err(Error::invalid(
                "That workspace name already exists. Choose a new name or recover an earlier setup.",
            ));
        }
    }
    Ok(create_ready_workspace(
        k,
        tx,
        WorkspaceCreate {
            name: name.into(),
            kind,
            currency: Some(source.currency.clone()),
            timezone: Some(source.timezone.clone()),
            language: Some(source.language.clone()),
            icon: None,
            color: None,
        },
    )?
    .id)
}

fn create(k: &Kernel, tx: &Tx, source: &Workspace, i: &DeviceTeamCreate) -> Result<DeviceTeam> {
    check_broad(tx)?;
    if !(8..=80).contains(&i.id.len()) || !i.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(Error::invalid("Start a new team setup."));
    }
    if tx
        .query_row("SELECT EXISTS(SELECT 1 FROM device_teams WHERE id=?)", [&i.id], |r| r.get::<_, bool>(0))?
    {
        return Err(Error::invalid("This team is already saved. Open it to continue."));
    }
    let first_name = i.first_name.trim();
    let second_name = i.second_name.trim();
    if first_name.to_lowercase() == second_name.to_lowercase()
        || [first_name, second_name]
            .iter()
            .any(|n| n.is_empty() || n.chars().count() > 40 || n.chars().any(char::is_control))
    {
        return Err(Error::invalid("Choose two different names of up to 40 characters each."));
    }
    let shared = room(k, tx, source, &i.shared, WorkspaceKind::Business, i.confirm_existing)?;
    let first = room(k, tx, source, &i.first, WorkspaceKind::Personal, i.confirm_existing)?;
    let second = room(k, tx, source, &i.second, WorkspaceKind::Personal, i.confirm_existing)?;
    if first == second {
        return Err(Error::invalid("Choose a different personal workspace for each member."));
    }
    tx.execute(
        "INSERT INTO device_teams(id,shared_id,first_name,first_id,second_name,second_id,created_at)
         VALUES(?,?,?,?,?,?,?)",
        params![i.id, shared, first_name, first, second_name, second, tx.now],
    )?;
    changed(tx, "team_created", &i.id)?;
    Ok(tx.query_row("SELECT * FROM device_teams WHERE id=?", [&i.id], load)?)
}

pub(super) fn check_invite(tx: &Tx, id: &str, i: &PairStart) -> Result<String> {
    check_broad(tx)?;
    let team = tx
        .query_row("SELECT * FROM device_teams WHERE id=?", [id], load)
        .optional()?
        .ok_or_else(|| Error::not_found("team", id))?;
    let own = match i.name.as_deref() {
        Some(n) if n == team.first_name => team.first_id,
        Some(n) if n == team.second_name => team.second_id,
        _ => return Err(Error::invalid("Choose a member of this team.")),
    };
    if i.role != Role::Member
        || i.every
        || i.workspaces.len() != 2
        || !i.workspaces.contains(&own)
        || !i.workspaces.contains(&team.shared_id)
    {
        return Err(Error::invalid("Choose only the shared workspace and this member’s personal workspace."));
    }
    existing(tx, &own, WorkspaceKind::Personal)?;
    existing(tx, &team.shared_id, WorkspaceKind::Business)?;
    if let Some(source) = i.additional_device_for.as_deref()
        && !super::team_access::source_valid(tx, source, &own)?
    {
        return Err(Error::invalid("Check the device and both workspaces before confirming this person."));
    }
    let occupied = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM devices d JOIN json_each(d.workspaces) w
       WHERE d.role!='owner' AND d.revoked_at IS NULL AND json_valid(d.workspaces) AND w.value=?1 AND (?2=0 OR d.team_room IS NOT ?1))",
        params![own,i.additional_device_for.is_some()],
        |r| r.get::<_, bool>(0),
    )?;
    if occupied {
        return Err(Error::invalid(
            "A paired device already has access to this personal workspace. Review its access first.",
        ));
    }
    if pending(tx, tx.now)?.iter().any(|p| p.workspaces.as_ref().is_some_and(|w| w.contains(&own))) {
        return Err(Error::invalid(
            "An unused code already opens this personal workspace. Cancel it before issuing another.",
        ));
    }
    Ok(own)
}

fn managed_workspaces(db: &Connection, open: &str) -> Result<Vec<ManagedWorkspace>> {
    let mut q = db.prepare_cached(
        "SELECT w.id, w.id<>t.shared_id
         FROM device_teams t
         JOIN workspaces w ON w.id IN (t.shared_id,t.first_id,t.second_id)
         JOIN workspaces current ON current.id=?1 AND current.state='active'
         WHERE ?1 IN (t.shared_id,t.first_id,t.second_id) AND w.state='active'
           AND w.kind=CASE WHEN w.id=t.shared_id THEN 'business' ELSE 'personal' END
           AND NOT EXISTS(SELECT 1 FROM holds WHERE workspace_id IN (w.id,?1))",
    )?;
    Ok(q.query_map([open], |r| Ok(ManagedWorkspace { id: r.get(0)?, personal: r.get(1)? }))?
        .collect::<chausar_kernel::rusqlite::Result<_>>()?)
}

pub(super) fn register(s: &mut Setup) {
    audit::register(s);
    s.provide(std::sync::Arc::new(ManagedWorkspaces(managed_workspaces)));
    s.ops.add(
        Op::read("devices.pairings", "List unused device codes").ui_only(),
        |c: Ctx, _: Empty| async move {
            owner_only(&c)?;
            c.read(|db| pending(db, c.k.now()))
        },
    );
    s.ops.add(
        Op::read("devices.teams", "List saved device teams").ui_only(),
        |c: Ctx, _: Empty| async move {
            owner_only(&c)?;
            c.read(|db| {
                let mut q = db.prepare("SELECT * FROM device_teams ORDER BY created_at DESC,id")?;
                Ok(q.query_map([], load)?.collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?)
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "devices.team_create", "Set up two people").ui_only(),
        |c: Ctx, i: DeviceTeamCreate| async move {
            owner_only(&c)?;
            let source = c.workspace()?.to_string();
            c.write(|tx| create(&c.k, tx, &workspace(tx, &source)?, &i))
        },
    );
}
