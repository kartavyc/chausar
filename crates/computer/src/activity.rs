//! The owner can page back through this workspace's actions. Summarise old
//! rows as well as new ones. Never return menu paths, keys, coordinates,
//! handover messages, window names or the contents of an app in this report.
use chausar_kernel::{Ctx, Op, Setup};
use rusqlite::params;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Deserialize, JsonSchema)]
struct ComputerReportIn {
    before: Option<i64>,
    #[serde(default)]
    problems: bool,
}
#[derive(Serialize, JsonSchema)]
struct ComputerReport {
    items: Vec<ComputerEntry>,
    before: Option<i64>,
}
#[derive(Serialize, JsonSchema)]
struct ComputerEntry {
    id: i64,
    actor: String,
    agent_id: Option<String>,
    app: Option<String>,
    action: String,
    outcome: String,
    at: i64,
}

pub(crate) fn name(app: &str) -> Option<&str> {
    let app = app.trim();
    (!app.is_empty()
        && app.len() <= 160
        && !app.contains(['/', '\\', '@', '?', '#', ':'])
        && !app.chars().any(char::is_control))
    .then_some(app)
}

pub(crate) fn action(raw: &str) -> String {
    let row = serde_json::from_str::<Value>(raw).unwrap_or_default();
    row.get("do")
        .and_then(Value::as_str)
        .filter(|kind| {
            matches!(
                *kind,
                "press"
                    | "set_value"
                    | "click"
                    | "menu"
                    | "type"
                    | "key"
                    | "scroll"
                    | "launch"
                    | "tree"
                    | "menus"
                    | "show"
                    | "screenshot"
                    | "live_requested"
                    | "live_allowed"
                    | "live_started"
                    | "view_requested"
                    | "view_allowed"
                    | "view_collected"
                    | "view_denied"
                    | "view_expired"
                    | "view_ended"
                    | "stop"
                    | "hand_over"
                    | "hand_back"
                    | "owner_took_over"
                    | "release"
                    | "reset"
                    | "idle"
                    | "restart"
                    | "revoked"
            )
        })
        .unwrap_or("other")
        .into()
}

pub(crate) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("computer.activity", "Review computer activity in this workspace").ui_only(),
        |c: Ctx, i: ComputerReportIn| async move {
            let ws = c.workspace()?;
            let private = crate::desktop::Access::start(&c).is_err();
            c.read(|db| {
                let mut q = db.prepare(
                    "SELECT id,actor,app,action,outcome,at FROM computer_actions
                  WHERE workspace_id=?1 AND id<?2 AND (?3=0 OR outcome!='done')
                  ORDER BY id DESC LIMIT 26",
                )?;
                let mut items = q
                    .query_map(params![ws, i.before.unwrap_or(i64::MAX), i.problems], |r| {
                        let actor: String = r.get(1)?;
                        let id = actor.strip_prefix("agent:").filter(|id| {
                            id.len() <= 100
                                && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
                        });
                        Ok(ComputerEntry {
                            id: r.get(0)?,
                            actor: actor
                                .split(':')
                                .next()
                                .filter(|who| matches!(*who, "agent" | "owner" | "workflow" | "system"))
                                .unwrap_or("other")
                                .into(),
                            agent_id: id.map(str::to_string),
                            app: r
                                .get::<_, Option<String>>(2)?
                                .as_deref()
                                .filter(|_| !private)
                                .and_then(name)
                                .map(str::to_string),
                            action: action(&r.get::<_, String>(3)?),
                            outcome: match r.get::<_, String>(4)?.as_str() {
                                out @ ("done" | "failed" | "uncertain" | "permission missing"
                                | "unchanged") => out,
                                _ => "unknown",
                            }
                            .into(),
                            at: r.get(5)?,
                        })
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                let more = items.len() > 25;
                items.truncate(25);
                let before = items.last().filter(|_| more).map(|x| x.id);
                Ok(ComputerReport { items, before })
            })
        },
    );
}
