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

fn preference(db: &Connection, ws: &str) -> Result<Option<Timing>> {
    let settings = workspace(db, ws)?.settings;
    Ok(serde_json::from_value(settings["chat_summary_timing"].clone()).ok())
}

pub(super) fn read(db: &Connection, ws: &str) -> Result<ContextPolicy> {
    preference(db, ws)?.map_or_else(|| server(db), |timing| Ok(timing.into()))
}

pub(super) fn still_applies(db: &Connection, ws: &str, expected: Option<ContextPolicy>) -> Result<bool> {
    Ok(match expected {
        Some(expected) => read(db, ws)? == expected,
        None => true,
    })
}

// Keep the saved job policy independent of the settings screen. A workspace
// can deliberately pin the same value as the server, then rejoin it later.
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum SummaryScope {
    Server,
    Inherited,
    Workspace,
}

#[derive(Serialize, JsonSchema)]
struct SummaryTiming {
    #[serde(flatten)]
    policy: ContextPolicy,
    scope: SummaryScope,
    #[serde(skip_serializing_if = "Option::is_none")]
    server_timing: Option<Timing>,
}

fn view(c: &Ctx, db: &Connection) -> Result<SummaryTiming> {
    if c.workspace_opt().is_none() && c.is_host_owner() {
        return Ok(SummaryTiming { policy: server(db)?, scope: SummaryScope::Server, server_timing: None });
    }
    let own = preference(db, c.workspace()?)?;
    let default = server(db)?;
    Ok(SummaryTiming {
        policy: own.map_or(default, Into::into),
        scope: if own.is_some() { SummaryScope::Workspace } else { SummaryScope::Inherited },
        server_timing: (c.actor == Actor::Owner).then_some(default.timing),
    })
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetContextPolicy {
    previous: Timing,
    timing: Timing,
    // Older clients always set an explicit timing. Only a client that
    // reviewed both the scope and default can remove an override.
    expected_scope: Option<SummaryScope>,
    expected_server: Option<Timing>,
    #[serde(default)]
    inherit: bool,
}

fn save(c: &Ctx, i: SetContextPolicy) -> Result<SummaryTiming> {
    if c.actor != Actor::Owner || c.approval().is_some() {
        return Err(Error::new(Code::Denied, "Only the owner can change when long chats are shortened."));
    }
    c.write(|tx| {
        let current = view(c, tx)?;
        if current.policy.timing != i.previous
            || i.expected_scope.is_some_and(|s| s != current.scope)
            || i.expected_server.is_some_and(|t| Some(t) != current.server_timing)
            || (i.inherit && (i.expected_scope != Some(SummaryScope::Workspace)
                || i.expected_server != Some(i.timing)))
        {
            return Err(Error::conflict("The summary timing changed. Check the latest setting and try again."));
        }
        if current.scope == SummaryScope::Server {
            base::set_setting(tx, SERVER, &json!(i.timing))?;
        } else {
            let ws = c.workspace()?;
            if i.inherit {
                tx.execute(
                    "UPDATE workspaces SET settings=json_remove(settings,'$.chat_summary_timing'),updated_at=? WHERE id=?",
                    params![tx.now, ws],
                )?;
            } else {
                tx.execute(
                    "UPDATE workspaces SET settings=json_set(settings,'$.chat_summary_timing',json(?)),updated_at=? WHERE id=?",
                    params![json!(i.timing).to_string(), tx.now, ws],
                )?;
            }
            tx.emit(NewEvent::new(ws, "workspaces", "updated", ws, json!({})))?;
        }
        view(c, tx)
    })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("conversations.context_policy", "See when long chats are shortened").ui_only().for_team(),
        |c: Ctx, _: Empty| async move { c.read(|db| view(&c, db)) },
    );
    s.ops.add(
        Op::new(Effect::Admin, "conversations.set_context_policy", "Set when long chats are shortened")
            .ui_only(),
        |c: Ctx, i: SetContextPolicy| async move { save(&c, i) },
    );
}
