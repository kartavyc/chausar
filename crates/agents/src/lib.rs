//! Agents, conversations, durable runs, goals, teams, memory and skills.
//!
//! - `agent`, `bundle`: who works here, and moving them between engines.
//! - `conversation`, `message`, `queue`: what is said, and how a message starts, joins or waits.
//! - `run`: work as a state machine that survives restarts; `toolbox`, `mcp`, `own`: what it can use.
//! - `context`, `compact`: what a model is told, and keeping it inside its window.
//! - `mark`, `hand`: whose words those are, and what work does with the freedom of whoever asked.
//! - `task`, `ask`: handing work over, inside a team or from another module.
//! - `memory`, `skill`, `learn`: what is kept afterwards.

mod access;
pub mod agent;
mod app_studio;
mod artifacts;
pub mod ask;
mod background_review;
pub mod brain;
pub mod bundle;
mod chat_ai;
pub mod compact;
pub mod context;
pub mod conversation;
pub mod forget;
pub mod gone;
pub mod hand;
pub mod heard;
mod incoming_call;
pub mod json;
pub mod learn;
pub mod mark;
pub mod mcp;
pub mod memory;
pub mod message;
mod next_message;
pub mod only;
pub mod own;
mod permit;
pub mod plan;
pub mod queue;
mod recap;
pub mod redact;
pub mod run;
pub mod session;
mod side_question;
mod side_work;
pub mod skill;
pub mod skill_md;
pub mod sources;
mod specialists;
pub mod task;
mod temporary;
pub mod toolbox;
pub mod types;
pub mod view;
pub mod waking;
mod year;

pub use app_studio::AppViewer;
pub use mark::untrusted;
pub use mcp::Mcp;

use chausar_kernel::{
    Actor, Autonomy, Event, Forget, Kept, Kernel, Migration, Module, Result, Setup, Subscriber, Tx,
};
use std::sync::Arc;

/// The agents module. Add it in the engine's module list, with the providers module.
#[derive(Default)]
pub struct Agents;

#[async_trait::async_trait]
impl Module for Agents {
    fn name(&self) -> &'static str {
        "agents"
    }
    fn migrations(&self) -> Vec<Migration> {
        vec![
            Migration { module: "agents", version: 1, sql: include_str!("schema.sql") },
            // The only tools a run may use, when it was started with fewer than its agent has.
            Migration { module: "agents", version: 2, sql: "ALTER TABLE runs ADD COLUMN tools TEXT;" },
            // Who wrote a goal or had a hand in a task. Version 3 belongs to the providers' permissions.
            Migration {
                module: "agents",
                version: 4,
                sql: "ALTER TABLE runs ADD COLUMN goal_by TEXT; ALTER TABLE tasks ADD COLUMN hand TEXT;",
            },
            // Every agent that wrote, changed, started or joined a run.
            Migration {
                module: "agents",
                version: 5,
                sql: "ALTER TABLE runs ADD COLUMN hands TEXT NOT NULL DEFAULT '[]';",
            },
            // Plan first: the question about this run's plan that the owner said yes to (`plan`).
            Migration { module: "agents", version: 6, sql: "ALTER TABLE runs ADD COLUMN plan_gate TEXT;" },
            // An optional model for a conversation, independent of every agent's settings.
            Migration {
                module: "agents",
                version: 7,
                sql: "ALTER TABLE conversations ADD COLUMN ai_choice TEXT;",
            },
            // Personal read positions belong to pairings on this engine.
            Migration { module: "agents", version: 8, sql: include_str!("conversation/reads.sql") },
            // Old runs did not record who joined them. Keep those runs and
            // their normal work, but require a fresh request for host access.
            Migration {
                module: "agents",
                version: 9,
                sql: "ALTER TABLE runs ADD COLUMN computer_blocked INTEGER NOT NULL DEFAULT 1;",
            },
            Migration { module: "agents", version: 10, sql: include_str!("task/people.sql") },
            Migration { module: "agents", version: 11, sql: include_str!("agent/portrait.sql") },
            Migration {
                module: "agents",
                version: 12,
                sql: "ALTER TABLE conversations ADD COLUMN next_ai TEXT;",
            },
            Migration { module: "agents", version: 13, sql: include_str!("memory/budget.sql") },
            Migration { module: "agents", version: 14, sql: include_str!("run/codex.sql") },
            Migration { module: "agents", version: 15, sql: include_str!("conversation/routine.sql") },
            Migration { module: "agents", version: 16, sql: include_str!("conversation/channel.sql") },
            Migration { module: "agents", version: 17, sql: include_str!("run/routine_wake.sql") },
            Migration { module: "agents", version: 18, sql: include_str!("run/routine_follow.sql") },
            Migration { module: "agents", version: 19, sql: access::MIGRATION },
            Migration { module: "agents", version: 20, sql: include_str!("conversation/limits.sql") },
            Migration { module: "agents", version: 21, sql: include_str!("task/chat_follow_ups.sql") },
            Migration { module: "agents", version: 22, sql: include_str!("task/set_aside.sql") },
            Migration { module: "agents", version: 23, sql: include_str!("incoming_call.sql") },
            Migration { module: "agents", version: 24, sql: include_str!("conversation/room_digest.sql") },
            Migration { module: "agents", version: 25, sql: include_str!("conversation/product_cart.sql") },
            Migration { module: "agents", version: 26, sql: include_str!("session.sql") },
            Migration { module: "agents", version: 27, sql: include_str!("memory/service.sql") },
            Migration { module: "agents", version: 28, sql: include_str!("run/model_route.sql") },
            Migration { module: "agents", version: 29, sql: include_str!("queue/automatic_channel.sql") },
            Migration { module: "agents", version: 30, sql: include_str!("queue/channel_continuations.sql") },
            Migration { module: "agents", version: 31, sql: include_str!("run/channel_alerts.sql") },
            Migration { module: "agents", version: 32, sql: include_str!("conversation/folders.sql") },
            Migration { module: "agents", version: 33, sql: queue::owner_origin::MIGRATION },
            Migration { module: "agents", version: 34, sql: queue::owner_origin::INSTRUCTIONS_MIGRATION },
            Migration {
                module: "agents",
                version: 35,
                sql: include_str!("conversation/chat_alert_pauses.sql"),
            },
            Migration {
                module: "agents",
                version: 36,
                sql: include_str!("run/agent_notification_preferences.sql"),
            },
            Migration { module: "agents", version: 37, sql: include_str!("task/scratchpad.sql") },
            Migration { module: "agents", version: 38, sql: include_str!("agent/instruction_history.sql") },
            Migration { module: "agents", version: 39, sql: include_str!("conversation/channel_memory.sql") },
            Migration { module: "agents", version: 40, sql: include_str!("app_studio/links.sql") },
            Migration { module: "agents", version: 41, sql: include_str!("session/destination.sql") },
            Migration {
                module: "agents",
                version: 42,
                sql: include_str!("conversation/channel_memory/sources.sql"),
            },
            Migration { module: "agents", version: 43, sql: include_str!("queue/openai/member_threads.sql") },
            Migration { module: "agents", version: 44, sql: include_str!("skill/folders.sql") },
        ]
    }
    fn forget(&self, tx: &Tx, f: &Forget) -> Result<Option<Vec<Kept>>> {
        forget::forget(tx, f).map(Some)
    }
    fn pause_workspace(&self, tx: &Tx, ws: &str) -> Result<u32> {
        waking::pause(tx, ws)
    }
    fn waking(
        &self,
        c: &rusqlite::Connection,
        ws: &str,
    ) -> Result<Option<Vec<chausar_kernel::hold::Waking>>> {
        waking::waking(c, ws).map(Some)
    }
    fn wake(&self, tx: &Tx, ws: &str, keep: &chausar_kernel::hold::Keep) -> Result<()> {
        waking::wake(tx, ws, keep)
    }
    fn register(&self, s: &mut Setup) {
        s.provide(Arc::new(chausar_kernel::kernel::SharedMessage(message::shareable)));
        s.ops.export::<types::Part>();
        s.ops.export::<types::Sender>();
        s.provide(Arc::new(mcp::Desk::default()));
        s.autonomy(|db, actor, _ws| match actor {
            Actor::Agent { agent_id, run_id } => agent::autonomy(db, agent_id, run_id),
            _ => Ok(Autonomy::default()),
        });
        s.gate(plan::gate);
        s.provide(Arc::new(chausar_kernel::kernel::ComputerOrigin(hand::computer_origin)));
        s.provide(Arc::new(chausar_kernel::kernel::BrowserAgentBusy(conversation::browser_agent_busy)));
        s.provide(Arc::new(chausar_kernel::kernel::BrowserRunBusy(conversation::browser_run_busy)));
        s.provide(Arc::new(chausar_kernel::kernel::BrowserChatOrigin(conversation::browser_chat_origin)));
        s.provide(Arc::new(chausar_kernel::kernel::BrowserChatScope(queue::browser_tab::scope)));
        s.hands(|c, actor| match actor {
            Actor::Agent { agent_id, run_id } => hand::of_run(c, agent_id, run_id),
            _ => Ok(vec![]),
        });
        s.subscribe("agents.workspaces", &["workspaces"], NewWorkspace);
        access::register(s);
        agent::register(s);
        agent::portrait::register(s);
        artifacts::register(s);
        ask::register(s);
        bundle::register(s);
        compact::register(s);
        background_review::register(s);
        #[cfg(unix)]
        brain::register_scratch(s);
        conversation::register(s);
        chat_ai::register(s);
        app_studio::register(s);
        side_work::register(s);
        next_message::register(s);
        recap::register(s);
        year::register(s);
        heard::register(s);
        incoming_call::register(s);
        learn::register(s);
        memory::register(s);
        message::register(s);
        own::register(s);
        permit::register(s);
        queue::register(s);
        run::register(s);
        session::register(s);
        side_question::register(s);
        temporary::register(s);
        skill::register(s);
        sources::register(s);
        specialists::register(s);
        task::register(s);
        toolbox::register(s);
        view::register(s);
    }
    async fn start(&self, k: &Kernel) -> Result<()> {
        let all: Vec<String> = k.db().read(|c| {
            let mut q = c.prepare("SELECT id FROM workspaces WHERE state='active'")?;
            Ok(q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
        })?;
        for ws in all {
            settle_in(k, &ws)?;
        }
        app_studio::recover_all(k).await;
        incoming_call::recover(k)?;
        queue::openai::recover(k)?;
        run::revocation::recover(k)?;
        run::drive::recover(k)
    }
}
/// Every workspace has its lead agent and tidies its memory.
fn settle_in(k: &Kernel, ws: &str) -> Result<()> {
    k.db().write(|tx| {
        agent::lead(tx, ws)?;
        task::set_aside::schedule(tx, ws)?;
        conversation::room_digest::recover(tx, ws)?;
        memory::schedule(tx, ws)
    })
}
struct NewWorkspace;
#[async_trait::async_trait]
impl Subscriber for NewWorkspace {
    async fn on_event(&self, k: &Kernel, e: &Event) -> Result<()> {
        if e.kind == "created" { settle_in(k, &e.entity_id) } else { Ok(()) }
    }
}
