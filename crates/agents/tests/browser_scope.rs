//! A browser wrapper can dispatch more than the operations named in the model's tool list.
mod common;

use chausar_kernel::{Clock, Ctx, Effect, Module, Op, Setup, testkit};
use chausar_providers::testkit::{Scripted, answer, call};
use common::{Desk, World, modules};
use serde_json::{Value, json};
use std::sync::Arc;

// Exercise discovery and dispatch in the real toolbox without a browser or any external effects.
struct Browser;
impl Module for Browser {
    fn name(&self) -> &'static str {
        "browser"
    }

    fn register(&self, s: &mut Setup) {
        for name in ["browser.run_steps", "browser.replay"] {
            s.ops.add(Op::new(Effect::Act, name, "Run browser actions"), |c: Ctx, input: Value| async move {
                if input["review"] == true {
                    c.call("fixture.note", json!({"text": "step 1"})).await?;
                    c.call("fixture.send", json!({"to": "test"})).await.map_err(|mut error| {
                        if let Some(data) = error.data.as_mut() {
                            data["completed"] = json!(1);
                        }
                        error
                    })?;
                }
                Ok(json!("acted"))
            });
        }
        s.ops.add(Op::read("browser.snapshot", "Read browser page"), |_: Ctx, _: Value| async {
            Ok(json!("page"))
        });
    }
}

async fn desk() -> Desk {
    let brain = Scripted::new([]);
    let (home, clock, world) =
        (testkit::temp_home(), Clock::manual(testkit::START), Arc::new(World::default()));
    let mut all = modules(&brain, &world);
    all.push(Box::new(Browser));
    let k = testkit::open(home.clone(), clock.clone(), all);
    k.start().await.expect("starts");
    Desk { k, home, clock, brain, world }
}

#[tokio::test(flavor = "multi_thread")]
async fn browser_wrappers_need_the_whole_area_in_both_tool_lists() {
    let d = desk().await;
    let id = d.agent("Reva").await;
    let wrappers = ["browser.run_steps", "browser.replay", "browser.snapshot"];
    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        for (profile, work) in [
            (json!(wrappers), json!(["*"])),
            (json!([]), json!(wrappers)),
            (json!(["browser.*"]), json!(["browser.r*", "browser.snapshot"])),
            (json!(["browser.r*", "browser.snapshot"]), json!(["browser.*"])),
        ] {
            d.ok("agents.update", json!({"id": id, "tools": profile, "autonomy": level})).await;
            d.brain.then([
                call("tools.search", json!({"query": "browser"})),
                call("browser.snapshot", json!({"tab":"sample"})),
                call("browser.run_steps", json!({})),
                call("browser.replay", json!({})),
                call("tools.call", json!({"name": "browser.run_steps", "input": {}})),
                call("tools_call", json!({"name": "browser_replay", "input": {}})),
                call("mcp__chausar__browser_run_steps", json!({})),
                answer("Checked."),
            ]);
            let q = json!({"agent_id": id, "prompt": "Review", "tools": work});
            let run = d.ok("agents.ask", q).await;
            let s = d.brain.last().expect("a turn");
            let search = s.results[0].as_ref().expect("search").to_string();
            assert!(search.contains("browser.snapshot"), "{search}");
            for name in &wrappers[..2] {
                assert!(!search.contains(name) && !s.tools.iter().any(|t| t == name), "{name}");
            }
            assert!(s.results[1].is_ok() && s.results[2..].iter().all(Result::is_err), "{:?}", s.results);
            let calls = d.ok("runs.calls", json!({"id": run["run_id"]})).await;
            assert_eq!(calls.as_array().map(Vec::len), Some(1), "{calls}");
            assert_eq!(d.ok("approvals.list", json!({})).await, json!([]));
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn browser_area_or_unrestricted_work_still_allows_both_wrappers() {
    let d = desk().await;
    let id = d.agent("Reva").await;
    for (profile, work) in [(json!(["browser.*"]), json!(["browser.*"])), (json!([]), json!(["*"]))] {
        d.ok("agents.update", json!({"id": id, "tools": profile, "autonomy": "prepare"})).await;
        d.brain.then([
            call("tools.search", json!({"query": "browser"})),
            call("browser.run_steps", json!({})),
            call("tools_call", json!({"name": "browser_replay", "input": {}})),
            answer("Done."),
        ]);
        d.ok("agents.ask", json!({"agent_id": id, "prompt": "Check", "tools": work})).await;
        let s = d.brain.last().expect("a turn");
        let search = s.results[0].as_ref().expect("search").to_string();
        assert!(search.contains("browser.run_steps") && search.contains("browser.replay"), "{search}");
        for r in &s.results[1..] {
            assert!(r.as_ref().expect("ran").to_string().contains("acted"), "{r:?}");
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_child_approval_describes_the_partial_sequence_and_does_not_restart_it() {
    for name in ["browser.run_steps", "browser.replay"] {
        let d = desk().await;
        d.brain.then([call(name, json!({"review":true})), answer("Waiting.")]);
        d.brain.then([answer("Checked.")]);
        let chat = d.chat().await;
        let run = common::text(&d.say(&chat, "Check the page").await, "run_id");
        d.until(&run, "waiting").await;
        let result = d.brain.last().unwrap().results[0].clone().unwrap();
        assert_eq!(result["status"], "waiting_for_owner");
        assert_eq!(result["completed"], 1);
        assert!(result["what_happens_next"].as_str().unwrap().contains("Do not repeat"));
        assert_eq!(d.noted(), 1);
        let a = &result["approval_id"];
        d.ok("approvals.answer", json!({"id": a, "seen":testkit::seen(a), "approve":true})).await;
        d.until(&run, "done").await;
        assert_eq!(d.noted(), 1);
        assert_eq!(d.world.sent.load(std::sync::atomic::Ordering::SeqCst), 1);
    }
}
