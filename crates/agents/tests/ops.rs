//! The operations other modules build on exist under their agreed names, and every lifecycle is sound.
mod common;
use chausar_kernel::Effect;
use chausar_providers::testkit::Scripted;
use common::*;

const CONTRACT: &str = "agents.create agents.update agents.get agents.list agents.draft agents.export agents.import agents.lead agents.ask
conversations.create conversations.list conversations.get conversations.update conversations.branch conversations.archive
messages.send messages.list messages.edit messages.react messages.search
runs.get runs.list runs.stop runs.steer tasks.create tasks.list tasks.update tasks.get tasks.delegate
memory.save memory.search memory.forget memory.list skills.save skills.list skills.get";

#[tokio::test(flavor = "multi_thread")]
async fn the_contract_is_there_and_lifecycles_have_no_dead_ends() {
    let d = Desk::new(Scripted::echo()).await;
    let missing: Vec<&str> = CONTRACT.split_whitespace().filter(|n| d.k.ops().get(n).is_none()).collect();
    assert!(missing.is_empty(), "{missing:?}");
    let problems: Vec<String> =
        d.k.machines()
            .iter()
            .flat_map(|m| m.audit().into_iter().map(|p| format!("{}: {p}", m.name)))
            .collect();
    assert!(problems.is_empty(), "{problems:#?}");
    assert_eq!(d.k.ops().get("memory.forget").map(|o| o.spec.effect), Some(Effect::Delete));
    // The owner's own answers are never available to an agent.
    for n in ["messages.answer", "skills.accept", "runs.resume", "memory.update"] {
        assert!(!d.k.ops().get(n).expect("exists").spec.agent, "{n}");
    }
}

/// Every turn pays for this list, so it has a budget.
#[tokio::test(flavor = "multi_thread")]
async fn the_tool_list_stays_small() {
    let d = Desk::new(Scripted::echo()).await;
    let conv = d.chat().await;
    let s = d.say(&conv, "Hello").await;
    d.until(&text(&s, "run_id"), "done").await;
    let mut sizes: Vec<(usize, String)> = vec![];
    for name in d.brain.last().expect("a turn").tools {
        let spec = &d.k.ops().get(&name).expect("an operation").spec;
        sizes.push((spec.description.len() + spec.input_schema.to_string().len(), name));
    }
    sizes.sort();
    let total: usize = sizes.iter().map(|s| s.0).sum();
    println!("{total} bytes {sizes:?}");
    assert!(total < 30_000, "{total} bytes: {sizes:?}");
}
