//! A workspace preference over the host's default. Neither calls a provider.
use chausar_kernel::{
    Actor, Code, Ctx, Effect, Empty, Error, NewEvent, Op, Result, Setup,
    base::{self, workspace},
};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

// This namespace is closed to generic settings operations.
pub(super) const SERVER: &str = "experiments.chat_summary_timing";

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Timing {
    Earlier,
    #[default]
    Standard,
    Later,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ContextPolicy {
    timing: Timing,
    pub percent: u64,
    pub history_tokens: usize,
}

impl ContextPolicy {
    pub(super) fn at_pressure(self, used: u64, window: u64) -> bool {
        window > 0 && u128::from(used) * 100 >= u128::from(window) * u128::from(self.percent)
    }
}

impl From<Timing> for ContextPolicy {
    fn from(timing: Timing) -> Self {
        // Stay below the 40k replay budget, even when the runtime gives no size.
        let (percent, history_tokens) = match timing {
            Timing::Earlier => (65, 24_000),
            Timing::Standard => (80, 36_000),
            Timing::Later => (90, 39_000),
        };
        Self { timing, percent, history_tokens }
    }
}

fn server(db: &Connection) -> Result<ContextPolicy> {
    Ok(base::setting(db, SERVER)?
        .and_then(|v| serde_json::from_value::<Timing>(v).ok())
        .unwrap_or_default()
        .into())
}

pub(super) fn read(db: &Connection, ws: &str) -> Result<ContextPolicy> {
    let settings = workspace(db, ws)?.settings;
    match serde_json::from_value::<Timing>(settings["chat_summary_timing"].clone()) {
        Ok(timing) => Ok(timing.into()),
        Err(_) => server(db),
    }
}

pub(super) fn still_applies(db: &Connection, ws: &str, expected: Option<ContextPolicy>) -> Result<bool> {
    Ok(match expected {
        Some(expected) => read(db, ws)? == expected,
        None => true,
    })
}

#[derive(Deserialize, JsonSchema)]
struct SetContextPolicy {
    previous: Timing,
    timing: Timing,
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("conversations.context_policy", "See when long chats are shortened").ui_only().for_team(),
        |c: Ctx, _: Empty| async move {
            if c.workspace_opt().is_none() && c.is_host_owner() {
                return c.read(server);
            }
            c.read(|db| read(db, c.workspace()?))
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "conversations.set_context_policy", "Set when long chats are shortened").ui_only(),
        |c: Ctx, i: SetContextPolicy| async move {
            if c.actor != Actor::Owner {
                return Err(Error::new(Code::Denied, "Only the owner can change when long chats are shortened."));
            }
            if c.workspace_opt().is_none() && c.is_host_owner() && c.approval().is_none() {
                return c.write(|tx| {
                    if server(tx)?.timing != i.previous {
                        return Err(Error::conflict("The summary timing changed. Check the latest setting and try again."));
                    }
                    base::set_setting(tx, SERVER, &json!(i.timing))?;
                    Ok(ContextPolicy::from(i.timing))
                });
            }
            let ws = c.workspace()?;
            c.write(|tx| {
                if read(tx, ws)?.timing != i.previous {
                    return Err(Error::conflict("The summary timing changed. Check the latest setting and try again."));
                }
                tx.execute(
                    "UPDATE workspaces SET settings=json_set(settings,'$.chat_summary_timing',json(?)),updated_at=? WHERE id=?",
                    params![json!(i.timing).to_string(), tx.now, ws],
                )?;
                tx.emit(NewEvent::new(ws, "workspaces", "updated", ws, json!({})))?;
                Ok(ContextPolicy::from(i.timing))
            })
        },
    );
}
