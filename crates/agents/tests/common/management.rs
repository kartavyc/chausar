//! A live, authenticated chat for tests of management requests and their approval cards.
use super::{Desk, id, text};
use chausar_kernel::{Actor, Ctx, testkit};
use chausar_providers::testkit::Step;
use serde_json::json;

pub async fn caller(d: &Desk, agent: &str) -> Ctx {
    let chat = id(&d.ok("conversations.create", json!({"agent_ids":[agent]})).await);
    d.brain.then([Step::Hang]);
    let run = text(&d.say(&chat, "Review the other agents.").await, "run_id");
    testkit::eventually("the owner chat to start", || d.brain.seen().iter().any(|t| t.run_id == run)).await;
    d.owner().with_actor(Actor::Agent { agent_id: agent.to_owned(), run_id: run })
}
