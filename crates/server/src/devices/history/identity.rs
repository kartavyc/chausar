//! Link snapshots to the exact pairing, never to a display name or a short suffix.
//! The team projection has a different reference per shared workspace, and never
//! receives server device labels, actor references or custom role names.
use super::Grant;
use chausar_kernel::Result;
use chausar_kernel::rusqlite::{Connection, OptionalExtension};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, JsonSchema)]
pub(super) struct AccessIdentity {
    device_ref: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    member: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    actor_ref: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    actor_member: Option<String>,
}

pub(in crate::devices) fn reference(id: &str) -> String {
    crate::devices::hash(&format!("access-history:{id}"))
}

fn member(db: &Connection, room: Option<&str>) -> Result<Option<String>> {
    let Some(room) = room else { return Ok(None) };
    Ok(db
        .query_row(
            "SELECT CASE ?1 WHEN first_id THEN first_name ELSE second_name END
         FROM device_teams WHERE ?1 IN (first_id,second_id)",
            [room],
            |r| r.get(0),
        )
        .optional()?)
}

impl AccessIdentity {
    pub(super) fn server(db: &Connection, target: &Grant, by: Option<&str>) -> Result<Self> {
        let actor_room: Option<String> = db
            .query_row("SELECT team_room FROM devices WHERE id=?", [by], |r| r.get(0))
            .optional()?
            .flatten();
        Ok(Self {
            device_ref: reference(&target.id),
            member: member(db, target.personal.as_deref())?,
            actor_ref: by.map(reference),
            actor_member: member(db, actor_room.as_deref())?,
        })
    }

    pub(super) fn shared(ws: &str, id: &str) -> Self {
        Self {
            device_ref: crate::devices::hash(&format!("shared-history:{ws}:{id}")),
            member: None,
            actor_ref: None,
            actor_member: None,
        }
    }
}
