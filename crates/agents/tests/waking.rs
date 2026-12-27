//! A workspace that arrived from somewhere else and is switched on here. The owner sees everything
//! agents would start, and nobody acts more freely than the owner chose to keep.
mod common;
use chausar_kernel::hold::{self, Keep, Otherwise, Waking, Why};
use chausar_providers::testkit::{Scripted, Step, answer, call};
use common::*;
use serde_json::{Value, json};
use std::sync::atomic::Ordering;
use std::time::Duration;

const HOUR: i64 = 60 * 60 * 1000;

fn held(d: &Desk, ws: &str) {
    d.k.db().write(|tx| hold::put(tx, ws, Why::Arrived)).expect("sleeps");
}
fn ours(d: &Desk, ws: &str) -> Vec<Waking> {
    let all = d.k.db().read(|c| d.k.waking(c, ws)).expect("a list").items;
    all.into_iter().filter(|i| i.id.starts_with("agents:")).collect()
}
fn wake(d: &Desk, ws: &str, keep: &Keep) {
    let seen = d.k.db().read(|c| d.k.waking(c, ws)).expect("a list").content;
    d.k.wake("owner", ws, &seen, keep).expect("wakes");
}
async fn level(d: &Desk, id: &str) -> Value {
    d.ok("agents.get", json!({ "id": id })).await["autonomy"].clone()
}
async fn at(d: &Desk, name: &str, autonomy: &str) -> String {
    let a = d.agent(name).await;
    d.ok("agents.update", json!({ "id": a, "autonomy": autonomy })).await;
    a
}

#[tokio::test(flavor = "multi_thread")]
async fn the_owner_is_shown_everything_agents_would_start() {
    let d = Desk::new(Scripted::new([Step::Hang])).await;
    let ws = d.owner().workspace().expect("one").to_string();
    let (free, limited) = (at(&d, "Asha", "autonomous").await, at(&d, "Bela", "within_limits").await);
    at(&d, "Chitra", "prepare").await;
    at(&d, "Dev", "suggest").await;

    // Work at every stage, a message behind it, and tasks with and without a day or an agent.
    let conv = d.chat().await;
    let working = text(&d.say(&conv, "Do the books").await, "run_id");
    d.turns(1).await;
    d.ok(
        "messages.send",
        json!({ "conversation_id": conv, "text": "And then the letters", "mode": "queue" }),
    )
    .await;
    let soon = chausar_kernel::testkit::START + HOUR;
    d.ok("agents.pause", json!({ "id": limited })).await;
    let task = async |more: Value| {
        let mut t = json!({ "title": "File the return" });
        t.as_object_mut().expect("an object").extend(more.as_object().cloned().expect("an object"));
        id(&d.ok("tasks.create", t).await)
    };
    let first = task(json!({ "agent_id": limited })).await;
    let due = task(json!({ "agent_id": limited, "due_at": soon, "depends_on": [first] })).await;
    task(json!({ "due_at": soon })).await;

    held(&d, &ws);
    let list = ours(&d, &ws);
    let of = |kind: &str| -> Vec<String> {
        let kind = format!("agents:{kind}:");
        list.iter().filter_map(|i| i.id.strip_prefix(&kind)).map(str::to_string).collect()
    };
    let mut agents = of("agent");
    agents.sort();
    let mut want = vec![free.clone(), limited.clone()];
    want.sort();
    assert_eq!(agents, want, "those who may act without asking, and no others");
    assert!(
        list.iter().filter(|i| i.id.starts_with("agents:agent:")).all(|i| i.otherwise == Otherwise::Prepare)
    );
    let runs = d.ok("runs.list", json!({ "limit": 50 })).await;
    let open: Vec<&str> = runs
        .as_array()
        .expect("runs")
        .iter()
        .filter(|r| !matches!(r["state"].as_str(), Some("done" | "failed" | "stopped")))
        .filter_map(|r| r["id"].as_str())
        .collect();
    assert!(open.contains(&working.as_str()) && open.len() >= 2, "{runs:#}");
    assert!(runs.as_array().expect("runs").iter().any(|r| r["state"] == "queued"), "{runs:#}");
    let mut shown = of("run");
    shown.sort();
    let mut want: Vec<String> = open.iter().map(|s| s.to_string()).collect();
    want.sort();
    assert_eq!(shown, want, "all work that would go on");
    assert_eq!(of("task"), [due], "and the one that starts later");
    assert_eq!(of("queued"), ["all"]);
}

/// Unless the owner keeps an agent as it was, it asks before anything leaves. Other workspaces are
/// left alone.
#[tokio::test(flavor = "multi_thread")]
async fn nobody_wakes_freer_than_the_owner_kept_them() {
    let d = Desk::new(Scripted::echo()).await;
    let ws = d.owner().workspace().expect("one").to_string();
    let free = at(&d, "Asha", "autonomous").await;
    let limited = at(&d, "Bela", "within_limits").await;
    let kept = at(&d, "Chitra", "autonomous").await;
    let careful = at(&d, "Dev", "suggest").await;
    let shop = id(&d.ok("workspaces.create", json!({ "name": "Shop", "kind": "business" })).await);
    let there = d.k.ctx(chausar_kernel::Actor::Owner, Some(&shop));
    let a = there.call("agents.create", json!({ "name": "Esha" })).await.expect("an agent");
    let set = json!({ "id": a["id"], "autonomy": "autonomous" });
    there.call("agents.update", set).await.expect("updates");

    held(&d, &ws);
    wake(&d, &ws, &Keep { all: false, ids: vec![format!("agents:agent:{kept}")] });
    let mut got = vec![];
    for a in [&free, &limited, &kept, &careful] {
        got.push(level(&d, a).await);
    }
    assert_eq!(got, ["prepare", "prepare", "autonomous", "suggest"]);
    let other = there.call("agents.get", json!({ "id": a["id"] })).await.expect("there");
    assert_eq!(other["autonomy"], "autonomous", "another workspace is not touched");

    d.ok("agents.update", json!({ "id": free, "autonomy": "autonomous" })).await;
    held(&d, &ws);
    wake(&d, &ws, &Keep { all: true, ids: vec![] });
    assert_eq!(level(&d, &free).await, "autonomous", "the owner kept them all");
}

/// Work that was under way when the workspace left was started by a freer agent. It goes on as the
/// agent is now.
#[tokio::test(flavor = "multi_thread")]
async fn work_under_way_does_not_keep_the_old_freedom() {
    let d = Desk::new(Scripted::new([
        call("messages.ask", json!({ "question": "Shall I?" })),
        answer("I asked."),
    ]))
    .await;
    let ws = d.owner().workspace().expect("one").to_string();
    let lead = d.lead().await;
    d.ok("agents.update", json!({ "id": lead["id"], "autonomy": "autonomous" })).await;
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Send the note").await, "run_id");
    d.until(&run, "waiting").await;
    held(&d, &ws);
    wake(&d, &ws, &Keep::default());
    d.brain
        .then([call("fixture.send", json!({ "to": "asha", "text": "Hello" })), answer("It needs your yes.")]);
    d.say(&conv, "Yes").await;
    d.turns(2).await;
    let mut asked = json!([]);
    for _ in 0..400 {
        asked = d.ok("approvals.list", json!({ "state": "pending" })).await;
        if asked.as_array().is_some_and(|a| !a.is_empty()) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    assert_eq!(asked[0]["tool"], "fixture.send", "{asked:#}");
    assert_eq!(d.world.sent.load(Ordering::SeqCst), 0);
}

/// A file brings tasks and their days, and none of the work that was lined up for them.
#[tokio::test(flavor = "multi_thread")]
async fn a_task_that_arrived_is_still_overdue_on_its_day() {
    let d = Desk::new(Scripted::echo()).await;
    let ws = d.owner().workspace().expect("one").to_string();
    let at = chausar_kernel::testkit::START + HOUR;
    let t = id(&d.ok("tasks.create", json!({ "title": "File the return", "due_at": at })).await);
    d.k.db()
        .write(|tx| Ok(tx.execute("DELETE FROM jobs WHERE kind='agents.task_due'", [])?))
        .expect("as a file brings it");
    held(&d, &ws);
    wake(&d, &ws, &Keep::default());
    d.clock.advance(HOUR + 1000);
    for _ in 0..400 {
        if d.ok("tasks.get", json!({ "id": t })).await["overdue"] == true {
            return;
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    panic!("nobody heard that the task is overdue");
}
