//! Which workspaces a paired device may see. The owner names them when pairing and can change them
//! later; "every workspace" is a choice of its own and the only one that takes in workspaces made
//! later. A device with the owner role has everything. Devices paired before the choice existed keep
//! every workspace, and the list says so. The kernel enforces it (`chausar_kernel::people`).
//!
//! Stored in `devices.workspaces` and `pairings.workspaces`: NULL for a device paired before
//! (every workspace), `"*"` for every workspace chosen, otherwise a JSON list of ids.

use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{Ctx, Error, Result, Role, Theirs};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub const MIGRATION: &str =
    "ALTER TABLE devices ADD COLUMN workspaces TEXT; ALTER TABLE pairings ADD COLUMN workspaces TEXT;";
const EVERY: &str = "*";

/// What the owner chose for a device.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Choice {
    /// The workspaces it may see. Ignored when `every` is set.
    #[serde(default)]
    pub workspaces: Vec<String>,
    /// Every workspace, also those made later.
    #[serde(default)]
    pub every: bool,
}

/// How a device's workspaces are shown.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Seen {
    /// Its workspaces; absent when it sees every one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspaces: Option<Vec<String>>,
    /// Paired before workspaces could be chosen, so it sees every one until the owner chooses.
    pub before_choosing: bool,
}

/// The stored value for a choice, checked: the workspaces exist and there is at least one. The owner
/// role sees everything whatever was chosen.
pub fn stored(c: &Connection, role: Role, choice: &Choice) -> Result<String> {
    if role == Role::Owner || choice.every {
        return Ok(EVERY.into());
    }
    let wanted: BTreeSet<&str> =
        choice.workspaces.iter().map(|w| w.trim()).filter(|w| !w.is_empty()).collect();
    if wanted.is_empty() {
        return Err(Error::invalid("Choose at least one workspace, or every workspace.")
            .recovery("Tick the workspaces this person may see."));
    }
    for w in &wanted {
        chausar_kernel::base::workspace(c, w)?;
    }
    Ok(serde_json::to_string(&wanted)?)
}

/// What a pairing made without a choice gets: the workspace the owner is in, or else the first.
pub fn default_choice(c: &Ctx) -> Result<Choice> {
    let ws = match c.workspace_opt() {
        Some(w) => w,
        None => c.read(|db| {
            Ok(db.query_row("SELECT id FROM workspaces ORDER BY created_at LIMIT 1", [], |r| r.get(0))?)
        })?,
    };
    Ok(Choice { workspaces: vec![ws], every: false })
}

pub fn seen(raw: Option<&str>) -> Seen {
    match raw {
        None => Seen { workspaces: None, before_choosing: true },
        Some(EVERY) => Seen { workspaces: None, before_choosing: false },
        Some(list) => {
            Seen { workspaces: Some(serde_json::from_str(list).unwrap_or_default()), before_choosing: false }
        }
    }
}

/// Work saved before a downgrade, removal or narrower grant must not start later.
pub(crate) fn member_can_write(c: &Connection, id: &str, workspace: &str) -> Result<bool> {
    let writer: bool = c.query_row(
        "SELECT EXISTS(SELECT 1 FROM devices WHERE id=? AND revoked_at IS NULL AND role IN ('member','owner'))",
        [id], |row| row.get(0),
    )?;
    Ok(writer && theirs(c, id)?.is_some_and(|scope| scope.contains(workspace)))
}

/// For the kernel: the workspaces of device `id`, `None` when there is no such device. A revoked
/// device sees nothing.
pub fn theirs(c: &Connection, id: &str) -> Result<Option<Theirs>> {
    let row: Option<(Option<String>, String, Option<i64>)> = c
        .query_row("SELECT workspaces, role, revoked_at FROM devices WHERE id=?", [id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .optional()?;
    let Some((raw, role, revoked)) = row else { return Ok(None) };
    if revoked.is_some() {
        return Ok(Some(Theirs::These(BTreeSet::new())));
    }
    if role == "owner" {
        return Ok(Some(Theirs::Every));
    }
    Ok(Some(match seen(raw.as_deref()).workspaces {
        None => Theirs::Every,
        Some(w) => Theirs::These(w.into_iter().collect()),
    }))
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct SetWorkspaces {
    pub id: String,
    #[serde(flatten)]
    pub choice: Choice,
}

/// Change a device's workspaces. Returns whether it exists.
pub fn set(c: &Ctx, i: &SetWorkspaces) -> Result<bool> {
    c.write(|tx| {
        let role: Option<String> = tx
            .query_row("SELECT role FROM devices WHERE id=? AND revoked_at IS NULL", [&i.id], |r| r.get(0))
            .optional()?;
        let Some(role) = role else { return Ok(false) };
        let role: Role = serde_json::from_value(Value::String(role)).unwrap_or(Role::Viewer);
        crate::devices::scim::require_unmanaged(tx, &i.id)?;
        let prior = crate::devices::history::current(tx, &i.id)?;
        let v = stored(tx, role, &i.choice)?;
        crate::devices::team_access::change(tx, &i.id, role, &v)?;
        tx.execute("UPDATE devices SET workspaces=? WHERE id=?", params![v, i.id])?;
        crate::devices::history::record(crate::devices::history::changed(tx, c, &i.id, prior));
        tx.emit(chausar_kernel::NewEvent {
            workspace_id: None,
            topic: "devices".into(),
            kind: "updated".into(),
            entity_id: i.id.clone(),
            data: json!({ "workspaces": seen(Some(&v)) }),
        })?;
        Ok(true)
    })
}

/// What a role change does to the workspaces a device sees, written in the same step. A device that
/// sees every workspace because it was the owner's, or because it was paired before anyone could
/// choose, is not left so when it becomes a member or viewer: the owner must choose then. `None`
/// keeps what is stored.
pub fn on_role_change(c: &Connection, id: &str, to: Role, choice: Option<&Choice>) -> Result<Option<String>> {
    let row: Option<(String, Option<String>)> = c
        .query_row("SELECT role, workspaces FROM devices WHERE id=? AND revoked_at IS NULL", [id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .optional()?;
    let Some((from, stored_now)) = row else { return Ok(None) };
    if to == Role::Owner {
        return Ok(Some(EVERY.into()));
    }
    let must_choose = from == "owner" || stored_now.is_none();
    match choice {
        Some(ch) => Ok(Some(stored(c, to, ch)?)),
        None if must_choose => Err(Error::invalid("Choose which workspaces this device sees.")
            .recovery("Tick the workspaces it may see, or every workspace.")),
        None if from == "viewer" && to == Role::Member => {
            // A legacy viewer with broad read access must not gain write access
            // to a teammate's saved personal room by changing role alone.
            Ok(stored_now)
        }
        None => Ok(None),
    }
}
