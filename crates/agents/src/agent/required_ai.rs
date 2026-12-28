//! One AI for every agent here, when the owner asks for it.
//!
//! The rule lives in the workspace's settings, so it covers agents added later and moves with the
//! workspace. It is read when work takes a turn and never written into an agent, a chat or a routine:
//! each keeps its own choice, which applies again once the rule is removed.

use super::lead_id;
use chausar_kernel::{Actor, Code, Ctx, Effect, Empty, Error, NewEvent, Op, Result, Setup};
use chausar_providers::{Choice, ProviderHub};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

/// A rule that cannot be read still holds. It names no account, so work stops and says so instead of
/// going to an AI the owner did not ask for.
pub(super) fn parse(raw: Option<&str>) -> Option<Choice> {
    let raw = raw.filter(|s| *s != "null")?;
    let rule = serde_json::from_str::<Choice>(raw).ok();
    Some(
        rule.filter(|c| c.provider_id.is_some() && c.model.is_some())
            .unwrap_or_else(|| Choice { provider_id: Some(String::new()), ..Choice::default() }),
    )
}

pub(crate) fn read(db: &Connection, ws: &str) -> Result<Option<Choice>> {
    let raw: Option<String> = db
        .prepare_cached("SELECT settings->'$.required_ai' FROM workspaces WHERE id=?")?
        .query_row([ws], |r| r.get(0))
        .optional()?
        .flatten();
    Ok(parse(raw.as_deref()))
}

/// For a choice of AI that would be saved and then never used.
pub(crate) fn refused() -> Error {
    Error::new(Code::NotAllowedNow, "The owner chose one AI for every agent in this workspace.")
        .recovery("Change or remove that choice under Agents first.")
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
struct RequiredAi {
    /// None lets each agent, chat and routine use its own AI.
    choice: Option<Choice>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RequireAi {
    /// The choice shown when the owner opened the setting.
    previous: Option<Choice>,
    /// A connected account and one of its listed models. None removes the rule.
    choice: Option<Choice>,
}

fn owner(c: &Ctx) -> Result<&str> {
    if c.actor != Actor::Owner || c.approval().is_some() {
        return Err(Error::new(Code::Denied, "Only the owner can choose one AI for every agent."));
    }
    c.workspace()
}

async fn save(c: Ctx, i: RequireAi) -> Result<RequiredAi> {
    let ws = owner(&c)?;
    let hub = c.k.ext::<ProviderHub>();
    if let Some(pick) = &i.choice {
        let Some(id) = pick.provider_id.as_deref().filter(|_| pick.model.is_some()) else {
            return Err(Error::invalid("Choose an AI account and one of its models."));
        };
        if let Some(hub) = &hub {
            hub.refresh_programs(&c, Some(&[id])).await;
        }
    }
    c.write(|tx| {
        let now = read(tx, ws)?;
        if now != i.previous {
            return Err(Error::conflict("The AI for every agent changed in another window.")
                .recovery("Check the current choice and try again."));
        }
        if now == i.choice {
            return Ok(RequiredAi { choice: now });
        }
        match &i.choice {
            Some(pick) => {
                hub.as_ref()
                    .ok_or_else(|| Error::missing("provider", "No AI provider is set up."))?
                    .check_pick(tx, ws, pick)?;
                tx.execute(
                    "UPDATE workspaces SET settings=json_set(settings,'$.required_ai',json(?)), updated_at=? WHERE id=?",
                    params![serde_json::to_string(pick)?, tx.now, ws],
                )?
            }
            None => tx.execute(
                "UPDATE workspaces SET settings=json_remove(settings,'$.required_ai'), updated_at=? WHERE id=?",
                params![tx.now, ws],
            )?,
        };
        // Consent to spend on background reviews was for the AI each agent had until now.
        crate::background_review::invalidate(tx, ws, None)?;
        crate::run::waits::ai_changed(tx, ws)?;
        tx.emit(NewEvent::new(ws, "workspaces", "updated", ws, json!({})))?;
        let lead = lead_id(tx, ws)?.unwrap_or_default();
        tx.emit(NewEvent::new(ws, "agents", "updated", &lead, json!({"required_ai": true})))?;
        Ok(RequiredAi { choice: i.choice })
    })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("agents.required_ai", "See the AI every agent must use").ui_only().owner_only(),
        |c: Ctx, _: Empty| async move {
            let ws = owner(&c)?;
            c.read(|db| Ok(RequiredAi { choice: read(db, ws)? }))
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "agents.require_ai", "Choose one AI for every agent").ui_only().owner_only(),
        save,
    );
}
