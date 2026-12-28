//! Consent stays on this engine. A new revision on every change invalidates
//! both stale settings screens and queued work from an earlier opt-in.
use chausar_kernel::{Actor, Code, Ctx, Effect, Empty, Error, Op, Result, Setup, base, new_id};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

const KEY: &str = "experiments.background_summaries";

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

fn owner(c: &Ctx) -> Result<()> {
    if c.actor != Actor::Owner || c.approval().is_some() {
        return Err(Error::new(Code::Denied, "Only the owner can manage experimental features."));
    }
    Ok(())
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("servers.experiments", "See experimental features on this server").ui_only().owner_only(),
        |c: Ctx, _: Empty| async move {
            owner(&c)?;
            c.read(|db| Ok(ServerExperiments { background_summaries: false, ..read(db)? }))
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "servers.set_experiments", "Change experimental features on this server")
            .ui_only()
            .owner_only(),
        |c: Ctx, i: SetServerExperiments| async move {
            owner(&c)?;
            if i.background_summaries || i.allow_ai_costs {
                return Err(Error::invalid("Set a spending limit in background review settings."));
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
                tx.execute(
                    "INSERT INTO settings(key,value,updated_at) VALUES(?1,?2,?3)
                     ON CONFLICT(key) DO UPDATE SET value=?2,updated_at=?3",
                    params![KEY, serde_json::to_string(&next)?, tx.now],
                )?;
                Ok(next)
            })
        },
    );
}
