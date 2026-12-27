//! Consent stays on this engine. A new revision on every change invalidates
//! both stale settings screens and queued work from an earlier opt-in.
use chausar_kernel::{Actor, Code, Ctx, Effect, Empty, Error, Op, Result, Setup, base, new_id};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

pub(super) const KEY: &str = "experiments.background_summaries";

#[derive(Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ServerExperiments {
    background_summaries: bool,
    revision: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetServerExperiments {
    previous: String,
    background_summaries: bool,
    allow_ai_costs: bool,
}

fn read(db: &Connection) -> Result<ServerExperiments> {
    Ok(base::setting(db, KEY)?
        .and_then(|v| serde_json::from_value::<ServerExperiments>(v).ok())
        .filter(|v| v.revision.starts_with("experiment_"))
        .unwrap_or_default())
}

pub(super) fn consent(db: &Connection) -> Result<Option<String>> {
    let value = read(db)?;
    Ok(value.background_summaries.then_some(value.revision))
}

fn owner(c: &Ctx) -> Result<()> {
    if c.actor != Actor::Owner || c.approval().is_some() {
        return Err(Error::new(Code::Denied, "Only the owner can manage experimental features."));
    }
    Ok(())
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("servers.experiments", "See experimental features on this server").ui_only(),
        |c: Ctx, _: Empty| async move {
            owner(&c)?;
            c.read(read)
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "servers.set_experiments", "Change experimental features on this server")
            .ui_only(),
        |c: Ctx, i: SetServerExperiments| async move {
            owner(&c)?;
            if i.background_summaries && !i.allow_ai_costs {
                return Err(Error::invalid(
                    "Agree to possible AI charges before turning on background summaries.",
                ));
            }
            c.write(|tx| {
                let current = read(tx)?;
                if current.revision != i.previous {
                    return Err(Error::conflict(
                        "Experimental features changed. Check the latest settings and try again.",
                    ));
                }
                if current.background_summaries == i.background_summaries {
                    return Ok(current);
                }
                let next = ServerExperiments {
                    background_summaries: i.background_summaries,
                    revision: new_id("experiment"),
                };
                base::set_setting(tx, KEY, &json!(next))?;
                Ok(next)
            })
        },
    );
}
