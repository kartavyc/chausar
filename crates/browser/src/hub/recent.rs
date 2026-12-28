//! Short-lived hints for people choosing a tab. No page, title or action is recorded.
use super::{Actor, Ctx, Hub, LiveTab, MINUTE, Result, lock};
use chausar_kernel::{
    Op, Setup,
    kernel::{BrowserChatOrigin, BrowserRunBusy},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

#[derive(Clone)]
struct Use {
    agent: String,
    run: String,
    at: i64,
}

#[derive(Default)]
pub(super) struct Activity(VecDeque<Use>);

impl LiveTab {
    pub(crate) fn note_use(&self, c: &Ctx) {
        let Actor::Agent { agent_id, run_id } = &c.actor else { return };
        let mut history = lock(&self.recent);
        history.0.retain(|u| u.run != *run_id);
        history.0.push_front(Use { agent: agent_id.clone(), run: run_id.clone(), at: c.k.now() });
        // Bound memory independently of the number of owner reads or running chats.
        history.0.truncate(32);
    }
}

#[derive(Deserialize, JsonSchema)]
struct RecentUseIn {
    conversation_id: Option<String>,
}

#[derive(Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum ChatRelation {
    This,
    Other,
}

#[derive(Serialize, JsonSchema)]
struct RecentTabUse {
    tab: String,
    agent_id: String,
    age_ms: i64,
    chat: Option<ChatRelation>,
}

pub(crate) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("browser.recent_use", "Recent use of browser tabs").ui_only().owner_only(),
        |c: Ctx, i: RecentUseIn| async move {
            let ws = c.workspace()?;
            let hub = Hub::of(&c.k)?;
            let origin = c.k.ext::<BrowserChatOrigin>();
            let busy = c.k.ext::<BrowserRunBusy>();
            let now = c.k.now();
            c.read(|db| {
                let mut q =
                    db.prepare("SELECT id FROM browser_tabs WHERE workspace_id=? AND state='agent'")?;
                let mut uses = vec![];
                for id in q.query_map([ws], |r| r.get::<_, String>(0))? {
                    let id = id?;
                    let Some(tab) = hub.live(&id) else { continue };
                    if tab.with_owner() || crate::checkout::private(&tab) {
                        continue;
                    }
                    let history = lock(&tab.recent).0.clone();
                    let mut best = None;
                    for u in history {
                        let active = match &busy {
                            Some(check) => (check.0)(db, ws, &u.run, &u.agent)?,
                            None => false,
                        };
                        let age_ms = if active { 0 } else { now.saturating_sub(u.at).max(0) };
                        if age_ms >= 2 * MINUTE {
                            continue;
                        }
                        let chat = match (&origin, &i.conversation_id) {
                            (Some(lookup), Some(current)) => {
                                (lookup.0)(db, ws, &u.run, &u.agent)?.map(|id| {
                                    if id == *current { ChatRelation::This } else { ChatRelation::Other }
                                })
                            }
                            _ => None,
                        };
                        // A different chat using this tab matters even after this chat's own first call.
                        let other = chat == Some(ChatRelation::Other);
                        if other || best.is_none() {
                            best = Some(RecentTabUse { tab: id.clone(), agent_id: u.agent, age_ms, chat });
                        }
                        if other || i.conversation_id.is_none() {
                            break;
                        }
                    }
                    if let Some(row) = best {
                        uses.push(row)
                    }
                }
                Ok(uses)
            })
        },
    );
}
