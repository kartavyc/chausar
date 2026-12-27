//! Switching a plan on: only what was looked at, all of it or nothing, and nothing leaves the house.
mod common;
use chausar_kernel::{Code, Error};
use common::*;
use serde_json::{Value, json};
use std::sync::atomic::Ordering;

/// How many agents, tasks, routines and dashboards there are.
async fn counts(d: &Desk) -> (usize, usize, usize, usize) {
    let n = |v: Value| v.as_array().map_or(0, Vec::len);
    let tasks = d.ok("tasks.list", json!({"limit": 500})).await;
    let open = tasks.as_array().into_iter().flatten().filter(|t| t["state"] != "cancelled").count();
    (
        n(d.ok("agents.list", json!({})).await),
        open,
        n(d.ok("routines.list", json!({})).await),
        d.boards.there(),
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn looking_creates_nothing_and_says_everything() {
    let d = Desk::new().await;
    let (_, plan) = ready(&d).await;
    let before = counts(&d).await;
    let seen = d.ok("plans.preview", json!({"id": plan})).await;
    assert_eq!(counts(&d).await, before, "looking changes nothing");
    let items = list(&seen, "items");
    let scout = items.iter().find(|i| i["kind"] == "agent").expect("the agent");
    assert!(line(scout, "Instructions").contains("Ask before writing to anybody"), "its orders: {scout:#}");
    for outside in ["send", "publish", "spend", "delete", "admin"] {
        assert!(list(scout, "asks").contains(&json!(outside)), "{outside} is asked for");
        for i in items {
            assert!(!list(i, "by_itself").contains(&json!(outside)), "{outside} never goes by itself: {i:#}");
        }
    }
    let routine = items.iter().find(|i| i["kind"] == "routine").expect("the routine");
    assert!(routine["when"].as_str().is_some_and(|w| !w.contains('*')), "when, in words: {routine:#}");
    assert_eq!(seen["fingerprint"], d.ok("plans.preview", json!({"id": plan})).await["fingerprint"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn what_was_looked_at_is_what_is_made() {
    let d = Desk::new().await;
    let (_, plan) = ready(&d).await;
    let seen = d.ok("plans.preview", json!({"id": plan})).await;
    // It changes after the look: the old yes is worth nothing.
    d.ok("plans.save", json!({"id": plan, "changes": {"parts": {"routines": []}}})).await;
    let before = counts(&d).await;
    let old = json!({"id": plan, "fingerprint": seen["fingerprint"]});
    let e = d.call("plans.activate", old).await.expect_err("an old yes");
    assert_eq!(e.code, Code::Conflict, "{e:?}");
    assert!(d.call("plans.activate", json!({"id": plan, "fingerprint": ""})).await.is_err());
    assert_eq!(counts(&d).await, before);
}

/// An agent may look, and may not switch anything on, let a paused plan go on, or end one.
#[tokio::test(flavor = "multi_thread")]
async fn no_agent_switches_a_plan_on() {
    use chausar_providers::testkit::{answer, call};
    let d = Desk::new().await;
    let (conv, plan) = ready(&d).await;
    let seen = d.ok("plans.preview", json!({"id": plan})).await;
    let before = counts(&d).await;
    let steps = vec![
        call("plans.activate", json!({"id": plan, "fingerprint": seen["fingerprint"]})),
        call("plans.resume", json!({"id": plan, "fingerprint": seen["fingerprint"]})),
        call("plans.end", json!({"id": plan})),
        answer("Done."),
    ];
    d.say(&conv, "Looks fine.", steps).await;
    assert_eq!(d.ok("plans.get", json!({"id": plan})).await["state"], "ready");
    assert_eq!(counts(&d).await, before);
}

#[tokio::test(flavor = "multi_thread")]
async fn it_is_made_once_and_the_first_work_starts() {
    let d = Desk::new().await;
    let before = counts(&d).await;
    let (_, plan) = running(&d).await;
    let w = work_done(&d).await;
    let first = list(&w, "work")
        .iter()
        .find(|x| x["title"] == "A list of twenty families to ask")
        .expect("the first work");
    assert_eq!(first["result"], "Twenty places, each with what to say.", "{first:#}");
    let after = counts(&d).await;
    assert_eq!(
        (after.0, after.1, after.2, after.3),
        (before.0 + 1, before.1 + 3, before.2 + 1, before.3 + 1)
    );
    // Its agent asks before anything leaves.
    let all = d.ok("agents.list", json!({})).await;
    let scout = all.as_array().expect("agents").iter().find(|a| a["name"] == "Scout").expect("Scout");
    assert_eq!(scout["autonomy"], "prepare");
    // Nothing is new, so there is nothing to switch on a second time.
    assert_eq!(d.ok("plans.preview", json!({"id": plan})).await["can"], false);
    // Pausing stops what starts by itself; only the person lets it go on.
    d.ok("plans.pause", json!({"id": plan})).await;
    let paused = |v: &Value| v.as_array().expect("routines").iter().all(|r| r["state"] == "paused");
    assert!(paused(&d.ok("routines.list", json!({})).await));
    go_on(&d, &plan).await;
    assert!(!paused(&d.ok("routines.list", json!({})).await));
}

/// One part cannot be made: all that was made before it is taken away again, and the plan says why.
#[tokio::test(flavor = "multi_thread")]
async fn a_failure_in_the_middle_takes_everything_back() {
    let d = Desk::new().await;
    let (_, plan) = ready(&d).await;
    let before = counts(&d).await;
    d.boards.fails.lock().expect("fails").push(Error::invalid("This dashboard cannot be drawn."));
    switch_on(&d, &plan).await;
    let p = settled(&d, &plan).await;
    assert_eq!(p["switching"]["state"], "undone", "{:#}", p["switching"]);
    assert!(
        p["switching"]["problem"]
            .as_str()
            .is_some_and(|t| t.contains("Families") && t.contains("cannot be drawn"))
    );
    assert_eq!(p["switching"]["still_there"], json!([]));
    assert_eq!(p["state"], "ready", "the plan is as it was");
    assert_eq!(counts(&d).await, before, "nothing is left over");
    // Put right, it can be switched on as if nothing had happened.
    work(&d.brain);
    switch_on(&d, &plan).await;
    assert_eq!(settled(&d, &plan).await["state"], "active");
}

/// Something that passes by itself is tried again, and nothing is made twice.
#[tokio::test(flavor = "multi_thread")]
async fn a_passing_trouble_is_tried_again() {
    let d = Desk::new().await;
    let (_, plan) = ready(&d).await;
    let before = counts(&d).await;
    d.boards.fails.lock().expect("fails").extend([Error::internal("busy"), Error::internal("busy")]);
    work(&d.brain);
    switch_on(&d, &plan).await;
    let p = settled(&d, &plan).await;
    assert_eq!(p["state"], "active", "{:#}", p["switching"]);
    let after = counts(&d).await;
    assert_eq!(
        (after.0, after.1, after.2, after.3),
        (before.0 + 1, before.1 + 3, before.2 + 1, before.3 + 1)
    );
}

/// The power goes out when a part is made but not yet written down: after the restart it is found, not
/// made a second time, and the rest follows.
#[tokio::test(flavor = "multi_thread")]
async fn a_restart_in_the_middle_goes_on() {
    let d = Desk::new().await;
    let (_, plan) = ready(&d).await;
    let before = counts(&d).await;
    d.boards.hangs.store(true, Ordering::SeqCst);
    let reached = d.boards.clone();
    switch_on(&d, &plan).await;
    reached.reached.notified().await;
    // While it is being made the plan holds still.
    let e =
        d.call("plans.save", json!({"id": plan, "changes": {"pricing": "Other"}})).await.expect_err("held");
    assert_eq!(e.code, Code::NotAllowedNow);
    assert!(d.call("plans.pause", json!({"id": plan})).await.is_err());
    work(&d.brain);
    let d = d.crash().await;
    let p = settled(&d, &plan).await;
    assert_eq!(p["state"], "active", "{:#}", p["switching"]);
    let after = counts(&d).await;
    assert_eq!(
        (after.0, after.1, after.2, after.3),
        (before.0 + 1, before.1 + 3, before.2 + 1, before.3 + 1)
    );
}

/// A workspace arrives from elsewhere while a plan in it was being switched on. The yes was given there:
/// here nothing more is made with the person's authority until they say yes themselves.
#[tokio::test(flavor = "multi_thread")]
async fn a_yes_from_another_engine_is_no_yes_here() {
    let d = Desk::new().await;
    let (_, plan) = ready(&d).await;
    d.boards.hangs.store(true, Ordering::SeqCst);
    let reached = d.boards.clone();
    switch_on(&d, &plan).await;
    reached.reached.notified().await;
    let before = counts(&d).await;
    let ws =
        d.k.db()
            .read(|c| Ok(c.query_row("SELECT workspace_id FROM plans", [], |r| r.get::<_, String>(0))?))
            .expect("ws");
    let d = d
        .crash_then(|k| {
            let c = k.ctx(chausar_kernel::Actor::Owner, Some(&ws));
            let keep = chausar_kernel::hold::Keep::default();
            c.write(|tx| chausar_kernel::Module::wake(&chausar_plans::Plans, tx, &ws, &keep)).expect("wakes");
        })
        .await;
    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    let p = d.ok("plans.get", json!({"id": plan})).await;
    assert_eq!(
        (p["state"].clone(), p["switching"]["state"].clone()),
        (json!("ready"), json!("undone")),
        "{:#}",
        p["switching"]
    );
    assert!(
        list(&p["switching"], "still_there").contains(&json!("Scout")),
        "what is there is named: {:#}",
        p["switching"]
    );
    let after = counts(&d).await;
    assert_eq!((after.0, after.1, after.2, after.3), before, "nothing more was made");
}
