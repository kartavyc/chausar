//! The owner's defaults for every agent in every workspace on this engine. They are written here
//! on purpose and never filled in from a workspace. Each turn reads them, so clearing them is enough
//! to withdraw them, and they stay behind when an agent or a workspace moves to another engine.
use super::guidance::{WorkspaceGuidance, changed, only_owner};
use chausar_kernel::{Ctx, Effect, Empty, Op, Result, Setup, Tx, base, forget::Who, new_id};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ServerGuidance {
    /// New on every change, so an edit begun before somebody changed the text and back is refused.
    /// Empty until the first save.
    revision: String,
    shared: WorkspaceGuidance,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetServerGuidance {
    /// The revision the owner reviewed.
    revision: String,
    shared: WorkspaceGuidance,
}

fn read(db: &Connection) -> Result<ServerGuidance> {
    Ok(base::setting(db, base::SERVER_GUIDANCE)?.map(serde_json::from_value).transpose()?.unwrap_or_default())
}

pub(crate) fn shared(db: &Connection) -> Result<WorkspaceGuidance> {
    Ok(read(db)?.shared)
}

/// The event this writes also starts fresh provider sessions (`workspace_rules::applied_revision`).
fn write(tx: &Tx, shared: WorkspaceGuidance) -> Result<ServerGuidance> {
    let next = ServerGuidance { revision: new_id("guidance"), shared };
    base::set_setting(tx, base::SERVER_GUIDANCE, &json!(next))?;
    Ok(next)
}

/// These words reach the workspace the person was forgotten in, so they go from here too.
pub(super) fn forget(tx: &Tx, who: &Who) -> Result<()> {
    let mut shared = shared(tx)?;
    if shared.forget(who) {
        write(tx, shared)?;
    }
    Ok(())
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("agents.server_guidance", "See instructions and style for every agent on this server")
            .ui_only()
            .owner_only(),
        |c: Ctx, _: Empty| async move {
            only_owner(&c)?;
            c.read(read)
        },
    );
    s.ops.add(
        Op::new(
            Effect::Admin,
            "agents.set_server_guidance",
            "Change instructions and style for every agent on this server",
        )
        .ui_only()
        .owner_only(),
        |c: Ctx, i: SetServerGuidance| async move {
            only_owner(&c)?;
            let next = i.shared.checked()?;
            c.write(|tx| {
                let saved = read(tx)?;
                if saved.revision != i.revision {
                    return Err(changed());
                }
                if saved.shared == next { Ok(saved) } else { write(tx, next) }
            })
        },
    );
}
