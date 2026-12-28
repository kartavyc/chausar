//! Chat appearance belongs to the owner or one continuous member grant in a workspace.
use super::{hash, task_people, workspace_people};
use chausar_kernel::base::{WorkspaceState, workspace};
use chausar_kernel::people::nothing_here;
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{Actor, Ctx, Empty, Error, Op, Result, Role, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Serialize, JsonSchema)]
struct ChatColourPreference {
    colour: Option<String>,
    revision: String,
}

#[derive(Serialize, JsonSchema)]
struct ChatColours {
    owner: Option<String>,
    /// Colours by the same device IDs already used for chat attribution.
    members: BTreeMap<String, String>,
    own: Option<ChatColourPreference>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ChatColourChange {
    /// A #rrggbb colour, or an empty string for the default.
    colour: String,
    revision: String,
}

/// The workspace owner's key or the member's continuous task grant. A current viewer has no key.
pub fn own_reader(c: &Ctx, db: &Connection, ws: &str) -> Result<Option<String>> {
    match &c.actor {
        Actor::Owner => {
            // Paired owners speak as the workspace owner. Check they still hold that role.
            if let Some(device) = c.authenticated_device()
                && !db
                    .prepare_cached(
                        "SELECT 1 FROM devices WHERE id=? AND role='owner' AND revoked_at IS NULL",
                    )?
                    .exists([device])?
            {
                return Err(nothing_here());
            }
            Ok(Some(task_people::key(ws, "owner")))
        }
        Actor::Person { device_id, role: Role::Member } => {
            let grant = task_people::active_member_grant(db, device_id, ws)?.ok_or_else(nothing_here)?;
            Ok(Some(task_people::key(ws, &grant)))
        }
        Actor::Person { device_id, role: Role::Viewer }
            if db
                .prepare_cached("SELECT 1 FROM devices WHERE id=? AND role='viewer' AND revoked_at IS NULL")?
                .exists([device_id])?
                && crate::teammates::theirs(db, device_id)?.is_some_and(|scope| scope.contains(ws)) =>
        {
            Ok(None)
        }
        _ => Err(nothing_here()),
    }
}

fn current(db: &Connection, ws: &str, reader: &str) -> Result<ChatColourPreference> {
    Ok(db
        .prepare_cached("SELECT colour,revision FROM chat_colours WHERE workspace_id=? AND reader=?")?
        .query_row([ws, reader], |row| {
            Ok(ChatColourPreference { colour: row.get(0)?, revision: row.get(1)? })
        })
        .optional()?
        .unwrap_or_else(|| ChatColourPreference {
            colour: None,
            revision: hash(&format!("chat-colour\0{ws}\0{reader}")),
        }))
}

pub(super) fn chosen(db: &Connection, ws: &str) -> Result<BTreeMap<String, String>> {
    let mut q = db.prepare_cached(
        "SELECT reader,colour FROM chat_colours WHERE workspace_id=? AND colour IS NOT NULL",
    )?;
    Ok(q.query_map([ws], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<chausar_kernel::rusqlite::Result<_>>()?)
}

fn read(c: &Ctx) -> Result<ChatColours> {
    let ws = c.workspace()?;
    c.read(|db| {
        let db = db.unchecked_transaction()?;
        workspace(&db, ws)?;
        let own = own_reader(c, &db, ws)?.map(|reader| current(&db, ws, &reader)).transpose()?;
        let mut colours = chosen(&db, ws)?;
        let owner = colours.remove(&task_people::key(ws, "owner"));
        let mut members = BTreeMap::new();
        if !colours.is_empty() {
            for person in workspace_people(&db, ws, &c.actor)? {
                if person.role == Role::Member
                    && let Some(grant) = task_people::active_member_grant(&db, &person.device_id, ws)?
                    && let Some(colour) = colours.get(&task_people::key(ws, &grant))
                {
                    members.insert(person.device_id, colour.clone());
                }
            }
        }
        Ok(ChatColours { owner, members, own })
    })
}

fn save(c: &Ctx, change: ChatColourChange) -> Result<ChatColourPreference> {
    let ws = c.workspace()?;
    let value = change.colour.trim();
    let colour = if value.is_empty() {
        None
    } else if value.len() == 7 && value.starts_with('#') && value[1..].bytes().all(|b| b.is_ascii_hexdigit())
    {
        Some(value.to_ascii_lowercase())
    } else {
        return Err(Error::invalid("Use a colour like #3366ff."));
    };
    let (preference, changed) = c.write(|tx| {
        if workspace(tx, ws)?.state != WorkspaceState::Active {
            return Err(nothing_here());
        }
        let reader = own_reader(c, tx, ws)?.ok_or_else(nothing_here)?;
        let before = current(tx, ws, &reader)?;
        if before.revision != change.revision {
            return Err(Error::conflict("This setting changed elsewhere. Check the latest text before saving."));
        }
        if before.colour == colour {
            return Ok((before, false));
        }
        // Retain the revision through a reset so an earlier editor cannot replay its save.
        let revision = uuid::Uuid::new_v4().simple().to_string();
        tx.execute(
            "INSERT INTO chat_colours(workspace_id,reader,colour,revision) VALUES (?,?,?,?)
             ON CONFLICT(workspace_id,reader) DO UPDATE SET colour=excluded.colour,revision=excluded.revision",
            params![ws, reader, colour, revision],
        )?;
        Ok((ChatColourPreference { colour, revision }, true))
    })?;
    if changed {
        // Peers re-read their own workspace view. No sender or colour goes in the feed.
        c.k.signal(Some(ws), ws, "chat_colours_changed", Value::Null);
    }
    Ok(preference)
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("people.chat_colours", "See chat colours in this workspace").ui_only(),
        |c: Ctx, _: Empty| async move { read(&c) },
    );
    s.ops.add(
        Op::write("people.set_chat_colour", "Save your chat colour").ui_only().for_team(),
        |c: Ctx, i: ChatColourChange| async move { save(&c, i) },
    );
}
