//! Host-controlled directories. Provisioning and signing in are separate.
//! Only a reviewed invitation can bind a device, never a name or address.
mod http;
use super::{MINUTE, Pairing, Sessions, hash, history, new_code, random_bytes, team_access, teams};
use chausar_kernel::{
    Code, Ctx, DONE, Done, Effect, Empty, Error, Kernel, Op, Result, Role, Secret, Setup, Tx, Vault,
    base::{WorkspaceKind, WorkspaceState, workspace},
    new_id,
    rusqlite::{Connection, OptionalExtension, params},
};
pub(crate) use http::routes;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

chausar_kernel::machine! {
    DirectoryMember: "directory_member" on "scim_users";
    states DirectoryState {
        Active = "active" ("The owner can pair a device for this member."),
        Inactive = "inactive" ("The directory has stopped access for this member.")
    }
    events DirectoryEvent { Enable = "enable", Disable = "disable" }
    Active: Disable => Inactive;
    Inactive: Enable => Active;
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DirectorySetup {
    name: String,
    room: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DirectoryId {
    directory: String,
}

#[derive(Serialize, JsonSchema)]
struct DirectoryToken {
    directory: String,
    token: String,
}

#[derive(Serialize, JsonSchema)]
struct CompanyDirectory {
    id: String,
    name: String,
    room: String,
    members: Vec<ProvisionedMember>,
}

#[derive(Serialize, JsonSchema)]
struct ProvisionedMember {
    id: String,
    username: String,
    external_id: Option<String>,
    active: bool,
    revision: String,
    devices: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DirectoryInvite {
    directory: String,
    member: String,
    revision: String,
    room: String,
    /// Only this owner-chosen label is shared with the workspace.
    device_name: String,
}

fn host(c: &Ctx) -> Result<()> {
    if !c.is_host_owner() {
        return Err(Error::new(Code::Denied, "Only the owner on this computer can manage directories."));
    }
    Ok(())
}

fn list(db: &Connection) -> Result<Vec<CompanyDirectory>> {
    let snapshot = db.unchecked_transaction()?;
    let mut directories = snapshot.prepare("SELECT id,name,room FROM scim_directories ORDER BY name")?;
    let mut users = snapshot.prepare(
        "SELECT id,username,external_id,state='active',revision FROM scim_users WHERE directory=? ORDER BY lookup",
    )?;
    let mut devices =
        snapshot.prepare("SELECT id FROM devices WHERE scim_user=? AND revoked_at IS NULL ORDER BY id")?;
    let mut result = Vec::new();
    let mut rows = directories.query([])?;
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let mut members = Vec::new();
        let mut entries = users.query([&id])?;
        while let Some(user) = entries.next()? {
            let member: String = user.get(0)?;
            let devices = devices.query_map([&member], |r| r.get(0))?.collect::<Result<_, _>>()?;
            members.push(ProvisionedMember {
                id: member,
                username: user.get(1)?,
                external_id: user.get(2)?,
                active: user.get(3)?,
                revision: user.get(4)?,
                devices,
            });
        }
        result.push(CompanyDirectory { id, name: row.get(1)?, room: row.get(2)?, members });
    }
    Ok(result)
}

fn key(id: &str) -> String {
    format!("scim:{id}:verifier")
}

fn missing() -> Error {
    Error::conflict("The directory or member changed. Check the list again.")
}

fn label(value: &str) -> Result<&str> {
    let name = value.trim();
    if name.is_empty() || name.len() > 80 || name.chars().any(char::is_control) {
        return Err(Error::invalid("Choose a name of up to 80 characters."));
    }
    Ok(name)
}

fn scope(tx: &Tx, id: &str) -> Result<String> {
    let w = workspace(tx, id)?;
    if w.state != WorkspaceState::Active || w.kind != WorkspaceKind::Business {
        return Err(Error::invalid("Choose an active business workspace for the directory."));
    }
    let rooms = serde_json::to_string(&[id])?;
    team_access::protect(tx, &rooms, None)?;
    Ok(rooms)
}

fn issue(c: &Ctx, tx: &Tx, id: String, kind: &str) -> Result<DirectoryToken> {
    let name: String = tx
        .query_row("SELECT name FROM scim_directories WHERE id=?", [&id], |r| r.get(0))
        .optional()?
        .ok_or_else(missing)?;
    let token = format!("{id}.{}", hex::encode(random_bytes::<32>()));
    c.k.vault().put(tx, &key(&id), &Secret::new(hash(&token)))?;
    history::directory(tx, kind, &name);
    teams::changed(tx, "directory", &id)?;
    Ok(DirectoryToken { directory: id, token })
}

fn pair(tx: &Tx, i: DirectoryInvite) -> Result<Pairing> {
    let name = label(&i.device_name)?;
    let ok: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM scim_users u JOIN scim_directories d ON u.directory=d.id
          WHERE d.id=? AND d.room=? AND u.id=? AND u.revision=? AND u.state='active')",
        params![i.directory, i.room, i.member, i.revision],
        |r| r.get(0),
    )?;
    if !ok {
        return Err(missing());
    }
    let rooms = scope(tx, &i.room)?;
    let code = new_code();
    let expires_at = tx.now + 5 * MINUTE;
    let id = new_id("pair");
    tx.execute(
        "INSERT INTO pairings(id,code_hash,name,role,expires_at,created_at,workspaces,scim_user,scim_revision)
         VALUES(?,?,?,'member',?,?,?,?,?)",
        params![id, hash(&code), name, expires_at, tx.now, rooms, i.member, i.revision],
    )?;
    history::directory(tx, "directory_invited", &format!("{} · {name}", i.member));
    teams::changed(tx, "invited", &id)?;
    Ok(Pairing {
        id,
        code,
        role: Role::Member,
        workspaces: Some(vec![i.room]),
        expires_at,
        url: None,
        qr_svg: None,
    })
}

pub(crate) fn require_unmanaged(tx: &Tx, id: &str) -> Result<()> {
    if id.starts_with("mt_") {
        return Err(Error::new(
            Code::Denied,
            "Revoke the existing machine token before changing its access.",
        ));
    }
    if tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM devices WHERE id=? AND scim_user IS NOT NULL)",
        [id],
        |r| r.get::<_, bool>(0),
    )? {
        return Err(Error::new(
            Code::Denied,
            "Directory devices can only use their assigned workspace as members.",
        ));
    }
    Ok(())
}

// Invalidating unused codes and live credentials is one transaction with the
// directory change. Bound ids come only from successful pairing, never the IdP.
fn revoke(tx: &Tx, directory: &str, member: Option<&str>) -> Result<Vec<String>> {
    tx.execute(
        "UPDATE pairings SET expires_at=0 WHERE used_at IS NULL AND scim_user IN
          (SELECT id FROM scim_users WHERE directory=?1 AND (?2 IS NULL OR id=?2))",
        params![directory, member],
    )?;
    let ids = tx
        .prepare(
            "UPDATE devices SET revoked_at=?1 WHERE revoked_at IS NULL AND scim_user IN
         (SELECT id FROM scim_users u
          WHERE u.directory=?2 AND (?3 IS NULL OR u.id=?3)) RETURNING id",
        )?
        .query_map(params![tx.now, directory, member], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    for id in &ids {
        history::record(history::removed(tx, id, None, "directory_revoked"));
        teams::changed(tx, "revoked", id)?;
    }
    Ok(ids)
}

fn remove(tx: &Tx, id: &str) -> Result<Vec<String>> {
    let name: String = tx
        .query_row("SELECT name FROM scim_directories WHERE id=?", [id], |r| r.get(0))
        .optional()?
        .ok_or_else(missing)?;
    let ids = revoke(tx, id, None)?;
    Vault::remove_named(tx, &key(id))?;
    tx.execute("DELETE FROM settings WHERE key=?", [format!("account:scim_groups:{id}")])?;
    tx.execute("DELETE FROM scim_directories WHERE id=?", [id])?;
    history::directory(tx, "directory_removed", &name);
    teams::changed(tx, "directory", id)?;
    Ok(ids)
}

// A backup predating an offboarding must not bring its credentials back.
pub(crate) fn on_start(k: &Kernel) -> Result<()> {
    k.db().write(|tx| {
        if let Some(restored) = chausar_kernel::mark::last_put_back(tx)? {
            let ids = tx
                .prepare("SELECT id FROM scim_directories WHERE created_at<=?")?
                .query_map([restored.noticed_at], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            for id in ids {
                remove(tx, &id)?;
            }
            // A carried device may be newer than every pairing and user in the backup.
            tx.execute(
                "UPDATE devices SET revoked_at=? WHERE revoked_at IS NULL AND scim_user IS NOT NULL
                 AND NOT EXISTS(SELECT 1 FROM scim_users WHERE id=devices.scim_user AND state='active')",
                [tx.now],
            )?;
        }
        Ok(())
    })
}

pub(super) fn register(s: &mut Setup, sessions: Arc<Sessions>) {
    s.machine::<DirectoryMember>();
    s.ops.add(
        Op::read("devices.directories", "Review company directories").ui_only(),
        |c: Ctx, _: Empty| async move {
            super::owner_only(&c)?;
            if !c.is_host_owner() {
                return Ok(None);
            }
            c.read(list).map(Some)
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "devices.directory_add", "Connect a company directory").ui_only(),
        |c: Ctx, i: DirectorySetup| async move {
            host(&c)?;
            c.write(|tx| {
                let id = new_id("scim");
                let name = label(&i.name)?;
                scope(tx, &i.room)?;
                let inserted = tx.execute(
                    "INSERT INTO scim_directories(id,name,room,created_at) VALUES(?,?,?,?)
                     ON CONFLICT(name) DO NOTHING",
                    params![id, name, i.room, tx.now],
                )?;
                if inserted == 0 {
                    return Err(Error::conflict("Choose another name for this directory."));
                }
                issue(&c, tx, id, "directory_added")
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "devices.directory_rotate", "Replace a directory token").ui_only(),
        |c: Ctx, i: DirectoryId| async move {
            host(&c)?;
            c.write(|tx| issue(&c, tx, i.directory, "directory_rotated"))
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "devices.directory_pair", "Pair a directory member’s device").ui_only(),
        |c: Ctx, i: DirectoryInvite| async move {
            host(&c)?;
            c.write(|tx| pair(tx, i))
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "devices.directory_remove", "Disconnect a company directory").ui_only(),
        move |c: Ctx, i: DirectoryId| {
            let sessions = sessions.clone();
            async move {
                host(&c)?;
                let ids = c.write(|tx| remove(tx, &i.directory))?;
                for id in ids {
                    sessions.drop_device(&id);
                }
                Ok::<Done, Error>(DONE)
            }
        },
    );
}

#[test]
fn directory_transitions_are_complete() {
    assert!(chausar_kernel::machine::describe::<DirectoryMember>().audit().is_empty());
}
