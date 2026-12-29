//! The owner reviews a local crop or the square from a selected workspace attachment.
//! Reads are bound to the saved revision or the pending review on screen.
use super::in_workspace;
use chausar_kernel::{Actor, Code, Ctx, Effect, Error, NewEvent, Op, Result, Setup, Tx};
use rusqlite::params;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize, JsonSchema)]
struct GetPortrait {
    id: String,
    /// The saved revision, or the exact review bound for a pending proposal.
    revision: String,
    proposal_id: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct SetPortrait {
    id: String,
    /// The revision shown, or an empty string for the original icon.
    previous: String,
    /// Exactly 96 × 96 RGBA pixels in lowercase hexadecimal. Null removes the picture.
    rgba: Option<String>,
}

fn changed() -> Error {
    Error::conflict("The agent’s picture changed. Open it again before saving.")
}

fn read(c: &Ctx, i: GetPortrait) -> Result<String> {
    let ws = c.workspace()?;
    c.read(|db| {
        let a = in_workspace(db, ws, &i.id)?;
        if a.portrait.as_deref() != Some(i.revision.as_str()) {
            return Err(changed());
        }
        Ok(db.query_row(
            "SELECT rgba FROM agent_portraits WHERE agent_id=? AND revision=?",
            params![i.id, i.revision],
            |r| r.get(0),
        )?)
    })
}

pub(crate) fn validate(rgba: &str) -> Result<()> {
    if rgba.len() != 96 * 96 * 4 * 2
        || !rgba.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        || rgba.as_bytes().as_chunks::<8>().0.iter().all(|pixel| &pixel[6..] == b"00")
    {
        return Err(Error::invalid("Choose a picture with visible pixels and crop it again."));
    }
    Ok(())
}

pub(super) fn replace(tx: &Tx, id: &str, rgba: Option<&str>) -> Result<Option<String>> {
    let revision = if let Some(rgba) = rgba {
        validate(rgba)?;
        let revision = uuid::Uuid::new_v4().simple().to_string();
        tx.execute(
            "INSERT INTO agent_portraits(agent_id,revision,rgba) VALUES(?,?,?)
             ON CONFLICT(agent_id) DO UPDATE SET revision=excluded.revision,rgba=excluded.rgba",
            params![id, revision, rgba],
        )?;
        Some(revision)
    } else {
        tx.execute("DELETE FROM agent_portraits WHERE agent_id=?", [id])?;
        None
    };
    Ok(revision)
}

fn save(c: &Ctx, i: SetPortrait) -> Result<Option<String>> {
    let ws = c.workspace()?;
    if c.actor != Actor::Owner {
        return Err(Error::new(Code::Denied, "Only the owner can change agent pictures."));
    }
    c.write(|tx| {
        let a = in_workspace(tx, ws, &i.id)?;
        if a.portrait.as_deref().unwrap_or_default() != i.previous {
            return Err(changed());
        }
        let revision = replace(tx, &i.id, i.rgba.as_deref())?;
        tx.execute("UPDATE agents SET updated_at=? WHERE id=?", params![tx.now, i.id])?;
        tx.emit(NewEvent::new(ws, "agents", "updated", &i.id, json!({})))?;
        Ok(revision)
    })
}

pub(crate) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("agents.portrait", "See an agent’s picture").ui_only(),
        |c: Ctx, i: GetPortrait| async move {
            if let Some(request) = &i.proposal_id {
                super::profile_proposal::picture::preview(&c, &i.id, request, &i.revision).await
            } else {
                read(&c, i)
            }
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "agents.set_portrait", "Change an agent’s picture").ui_only(),
        |c: Ctx, i: SetPortrait| async move { save(&c, i) },
    );
}
