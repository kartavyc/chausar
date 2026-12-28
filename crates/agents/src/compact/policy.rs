//! A workspace preference for the next fresh chat request. It never calls or reconfigures a provider.
use chausar_kernel::{Actor, Code, Ctx, Effect, Empty, Error, NewEvent, Op, Result, Setup, base::workspace};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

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

pub(super) fn read(db: &Connection, ws: &str) -> Result<ContextPolicy> {
    let settings = workspace(db, ws)?.settings;
    Ok(serde_json::from_value::<Timing>(settings["chat_summary_timing"].clone()).unwrap_or_default().into())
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
        |c: Ctx, _: Empty| async move { c.read(|db| read(db, c.workspace()?)) },
    );
    s.ops.add(
        Op::new(Effect::Admin, "conversations.set_context_policy", "Set when long chats are shortened").ui_only(),
        |c: Ctx, i: SetContextPolicy| async move {
            if c.actor != Actor::Owner {
                return Err(Error::new(Code::Denied, "Only the owner can change when long chats are shortened."));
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
