//! On whose say a message goes: the person who approved it, under the permissions as they are when
//! it is due and not as they were when it was written.

mod common;
use chausar_kernel::testkit;
use chausar_kernel::{Actor, Autonomy, Code, Ctx, Empty, HOUR, Module, Op, Reach, Role, Setup};
use common::Desk;
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

async fn rule(d: &Desk, policy: Value) -> String {
    d.ok("permissions.save", json!({ "policy": policy })).await["id"].as_str().unwrap().to_string()
}
fn person(d: &Desk, device: &str, role: Role) -> Ctx {
    d.k.ctx(Actor::Person { device_id: device.into(), role }, Some(&d.ws))
}
async fn approve_as(d: &Desk, who: &Ctx, id: &str, n: usize) {
    let fp = d.get(id).await["steps"][n - 1]["fingerprint"].clone();
    who.call("outreach.approve", json!({ "id": id, "step": n.to_string(), "fingerprint": fp }))
        .await
        .unwrap();
}
/// Long enough for anything that may go to have gone.
async fn wait(d: &Desk, id: &str) -> Value {
    for _ in 0..2 {
        d.to_next(id).await;
        d.settle_down().await;
    }
    d.get(id).await
}
fn asked(d: &Desk) -> i64 {
    d.sql("SELECT count(*) FROM approvals")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_goes_as_the_person_who_approved_it() {
    let d = Desk::new().await;
    let agent = testkit::agent(&d.k, "agt_1");
    let id = agent.call("outreach.start", d.plan("asha@example.com")).await.unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    d.send_next(&id, 1).await;
    approve_as(&d, &person(&d, "dev_2", Role::Member), &id, 2).await;
    d.to_next(&id).await;
    d.sent(&id, 2).await;
    let by: Vec<String> = d.inbox.left().into_iter().map(|m| m.by).collect();
    assert_eq!(by, ["owner", "person:dev_2"], "never the agent that wrote it, and never \"system\"");
    assert_eq!(asked(&d), 0, "an approval word for word is the yes; nobody is asked again");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rule_made_after_the_approval_still_holds_the_message() {
    let d = Desk::new().await;
    let id = d.start("asha@example.com").await;
    d.approve(&id, 1).await;
    let no = rule(&d, json!({ "title": "Nothing to example.com", "rule": "deny", "scope": { "recipients": ["@example.com"] } })).await;
    let s = wait(&d, &id).await;
    assert!(d.inbox.left().is_empty());
    assert_eq!((s["state"].as_str(), s["steps"][0]["state"].as_str()), (Some("attention"), Some("approved")));
    let why = s["steps"][0]["problem"].as_str().unwrap();
    assert!(why.contains("Nothing to example.com") && why.contains("resume"), "{why}");
    // Nothing more can be approved or begun to them while it stands, by anybody.
    let fp = s["steps"][1]["fingerprint"].clone();
    let e = d.err("outreach.approve", json!({ "id": id, "step": "2", "fingerprint": fp })).await;
    assert!(e.code == Code::Denied && e.message.contains("Nothing to example.com"), "{e:?}");
    let many = d
        .ok("outreach.approve_many", json!({ "messages": [{ "id": id, "step": "2", "fingerprint": fp }] }))
        .await;
    assert_eq!((&many["approved"], &many["results"][0]["problem"]["code"]), (&json!(0), &json!("denied")));
    assert_eq!(d.err("outreach.start", d.plan("ravi@example.com")).await.code, Code::Denied);
    assert_eq!(d.sql::<i64>("SELECT count(*) FROM outreach_sequences"), 1, "and nothing is left of the try");
    // The owner thinks again.
    d.ok("permissions.remove", json!({ "id": no })).await;
    d.ok("outreach.resume", json!({ "id": id })).await;
    d.to_next(&id).await;
    d.sent(&id, 1).await;
    assert_eq!(d.inbox.left().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rule_about_one_agent_holds_for_what_it_wrote_and_nothing_else() {
    let d = Desk::new().await;
    let mut ids = vec![];
    for (who, to) in [("agt_1", "asha@example.com"), ("agt_2", "ravi@example.com")] {
        let s = testkit::agent(&d.k, who).call("outreach.start", d.plan(to)).await.unwrap();
        let id = s["id"].as_str().unwrap().to_string();
        d.approve(&id, 1).await;
        ids.push(id);
    }
    let scope = json!({ "agent_ids": ["agt_1"], "effects": ["send"] });
    rule(&d, json!({ "title": "It only prepares", "rule": "deny", "scope": scope })).await;
    d.to_next(&ids[1]).await;
    d.sent(&ids[1], 1).await;
    let s = wait(&d, &ids[0]).await;
    assert_eq!(s["state"], "attention", "{s:#}");
    let to: Vec<String> = d.inbox.left().into_iter().map(|m| m.to).collect();
    assert_eq!(to, ["ravi@example.com"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn rules_hold_for_every_agent_behind_the_words() {
    let d = Desk::new().await;
    let no = json!({ "title": "It only prepares", "rule": "deny", "scope": { "agent_ids": ["agt_1"], "effects": ["send"] } });
    // The owner's own sequence, reworded by that agent, and one by a workflow it had a hand in.
    let mine = d.start("asha@example.com").await;
    let new = json!({ "id": mine, "step": "1", "text": "Hello Asha, in an agent's words." });
    testkit::agent(&d.k, "agt_1").call("outreach.revise", new).await.unwrap();
    let reach = Reach {
        autonomy: Autonomy::Prepare,
        agents: vec!["agt_2".into(), "agt_1".into()],
        tools: None,
        author: None,
    };
    let flow = Actor::Workflow {
        workflow_id: "wfl_1".into(),
        run_id: "run_1".into(),
        step: None,
        reach: Some(reach),
    };
    let flow = d.k.ctx(flow, Some(&d.ws));
    let s = flow.call("outreach.start", d.plan("ravi@example.com")).await.unwrap();
    let theirs = s["id"].as_str().unwrap().to_string();
    for id in [&mine, &theirs] {
        d.approve(id, 1).await;
    }
    rule(&d, no).await;
    for id in [&mine, &theirs] {
        assert_eq!(wait(&d, id).await["state"], "attention");
    }
    assert!(d.inbox.left().is_empty());
    assert_eq!(
        flow.call("outreach.start", d.plan("meera@example.com")).await.unwrap_err().code,
        Code::Denied
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_yes_to_leaving_one_message_out_is_not_a_yes_to_another() {
    let d = Desk::new().await;
    rule(&d, json!({ "title": "Ask about changes", "rule": "ask", "scope": { "tools": ["outreach.skip"] } }))
        .await;
    let id = d.start("asha@example.com").await;
    let agent = testkit::agent(&d.k, "agt_1");
    let e = agent.call("outreach.skip", json!({ "id": id })).await.unwrap_err();
    let yes = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
    // What the owner has on the screen: leave out the first one.
    let seen = chausar_kernel::testkit::seen(&yes);
    // "The next one" was the first. By the time the owner answers it is the second.
    d.ok("outreach.skip", json!({ "id": id, "step": "1" })).await;
    let e = d
        .owner
        .call("approvals.answer", json!({ "id": yes, "seen": seen, "approve": true }))
        .await
        .unwrap_err();
    assert!(e.message.to_lowercase().contains("changed"), "{e:?}");
    d.settle_down().await;
    let s = d.get(&id).await;
    assert_eq!(
        (&s["steps"][0]["state"], &s["steps"][1]["state"]),
        (&json!("skipped"), &json!("draft")),
        "{s:#}"
    );
    // Nothing ran, and the question is still there, to be read again.
    assert_eq!(d.ok("approvals.get", json!({ "id": yes })).await["state"], "pending");
}

#[tokio::test(flavor = "multi_thread")]
async fn rules_that_ask_or_allow_neither_ask_twice_nor_count_twice() {
    let d = Desk::new().await;
    rule(&d, json!({ "title": "Ask before writing", "rule": "ask", "scope": { "tools": ["inbox.send"], "recipients": ["asha@example.com"] } })).await;
    let some = rule(&d, json!({ "title": "A few a day", "rule": "allow", "scope": { "tools": ["inbox.send"], "recipients": ["ravi@example.com"] }, "limits": { "count_per_day": 2 } })).await;
    for to in ["asha@example.com", "ravi@example.com"] {
        let id = d.start(to).await;
        d.send_next(&id, 1).await;
        d.k.clock().advance(HOUR);
    }
    assert_eq!((d.inbox.left().len(), asked(&d)), (2, 0));
    let used = format!("SELECT count(*) FROM policy_uses WHERE policy_id='{some}'");
    assert_eq!(d.sql::<i64>(&used), 1, "once for the message that went, not for looking");
}

#[derive(Serialize, JsonSchema)]
struct Any(Value);
/// The paired devices, as the server lists them.
struct Devices(Arc<Mutex<Value>>);
impl Module for Devices {
    fn name(&self) -> &'static str {
        "stub_devices"
    }
    fn register(&self, s: &mut Setup) {
        let all = self.0.clone();
        s.ops.add(Op::read("devices.list", "List paired devices").ui_only(), move |_: Ctx, _: Empty| {
            let v = all.lock().unwrap().clone();
            async move { if v.is_null() { Err(chausar_kernel::Error::unavailable("Busy.")) } else { Ok(Any(v)) } }
        });
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_approval_lasts_only_while_whoever_gave_it_may_still_give_it() {
    let device = |role: &str, gone: Value| json!([{ "id": "dev_2", "role": role, "revoked_at": gone }]);
    let mut all = tokio::task::JoinSet::new();
    for (name, after, goes) in [
        ("as before", device("member", Value::Null), true),
        ("removed", device("member", json!(1)), false),
        ("allowed less", device("viewer", Value::Null), false),
        ("forgotten", json!([]), false),
    ] {
        all.spawn(async move {
            let list = Arc::new(Mutex::new(device("member", Value::Null)));
            let d = Desk::with_more(vec![Box::new(Devices(list.clone()))]).await;
            let id = d.start("asha@example.com").await;
            approve_as(&d, &person(&d, "dev_2", Role::Member), &id, 1).await;
            // Not being able to look is no answer, so it waits.
            *list.lock().unwrap() = Value::Null;
            let s = wait(&d, &id).await;
            assert!(d.inbox.left().is_empty(), "{name}: {s:#}");
            *list.lock().unwrap() = after;
            let s = wait(&d, &id).await;
            assert_eq!(d.inbox.left().len(), usize::from(goes), "{name}: {s:#}");
            if !goes {
                assert_eq!(
                    (&s["state"], &s["steps"][0]["state"]),
                    (&json!("needs_approval"), &json!("draft")),
                    "{name}"
                );
                assert!(s["reason"].as_str().unwrap().contains("may no longer approve"), "{name}: {s:#}");
                // The owner takes it over.
                d.send_next(&id, 1).await;
                assert_eq!(d.inbox.left()[0].by, "owner");
            }
        });
    }
    while let Some(r) = all.join_next().await {
        r.unwrap();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_approval_that_does_not_say_whose_it_was_is_asked_for_again() {
    let d = Desk::new().await;
    let id = d.start("asha@example.com").await;
    d.approve(&id, 1).await;
    d.k.db().write(|tx| Ok(tx.execute("UPDATE outreach_steps SET approved_as=NULL", [])?)).unwrap();
    let s = wait(&d, &id).await;
    assert_eq!((s["state"].as_str(), d.inbox.left().len()), (Some("needs_approval"), 0), "{s:#}");
    d.send_next(&id, 1).await;
    assert_eq!(d.inbox.left().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn rules_about_reading_do_not_stop_our_own_checks() {
    let d = Desk::new().await;
    for r in ["ask", "deny"] {
        rule(&d, json!({ "title": "Accounts are private", "rule": r, "scope": { "tools": ["connections.*", "objects.get", "inbox.thread"] } })).await;
    }
    let agent = testkit::agent(&d.k, "agt_1");
    let s = agent.call("outreach.start", d.plan("asha@example.com")).await.expect("prepared as usual");
    let id = s["id"].as_str().unwrap().to_string();
    d.send_next(&id, 1).await;
    d.send_next(&id, 2).await;
    assert_eq!((d.inbox.left().len(), asked(&d)), (2, 0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_yes_to_stopping_is_not_a_yes_to_pausing_or_to_another_sequence() {
    let d = Desk::new().await;
    let (a, b) = (d.start("asha@example.com").await, d.start("ravi@example.com").await);
    let words = |op: &str, id: &str| {
        let (op, input, c) = (op.to_string(), json!({ "id": id, "reason": "whatever" }), d.owner.clone());
        async move { c.facts(&op, &input).await.unwrap().1 }
    };
    let (stop_a, pause_a, stop_b) = (
        words("outreach.stop", &a).await,
        words("outreach.pause", &a).await,
        words("outreach.stop", &b).await,
    );
    assert!(stop_a.content.is_some() && pause_a.content.is_some());
    assert_ne!(stop_a.content, pause_a.content, "not the same yes");
    assert_ne!(stop_a.content, stop_b.content, "not the same sequence");
    assert_eq!(stop_a.content, words("outreach.stop", &a).await.content, "and nothing else decides it");
    // Stopping is no harder than it was: no recipient or record is named for a rule to catch, and an
    // agent that only prepares stops what it wrote without being asked.
    assert!(stop_a.everyone().next().is_none() && stop_a.object_id.is_none());
    let agent = testkit::agent(&d.k, "agt_1");
    agent.call("outreach.stop", json!({ "id": a })).await.unwrap();
    agent.call("outreach.pause", json!({ "id": b })).await.unwrap();
    assert_eq!(
        (asked(&d), d.get(&a).await["state"].clone(), d.get(&b).await["state"].clone()),
        (0, json!("stopped"), json!("paused"))
    );
    // A rule that asks about stopping still asks, once.
    let c = d.start("meera@example.com").await;
    rule(
        &d,
        json!({ "title": "Ask before stopping", "rule": "ask", "scope": { "tools": ["outreach.stop"] } }),
    )
    .await;
    let e = agent.call("outreach.stop", json!({ "id": c })).await.unwrap_err();
    assert!(e.data.unwrap()["approval_id"].is_string());
    assert_eq!(asked(&d), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rule_that_forbids_a_message_shows_before_approve_is_pressed() {
    let d = Desk::new().await;
    let (id, other) = (d.start("asha@example.com").await, d.start("ravi@example.com").await);
    let blocks = |v: &Value| -> Vec<String> {
        v["checks"]["blocks"].as_array().unwrap().iter().map(|b| b["code"].as_str().unwrap().into()).collect()
    };
    let first = |d: &Value, id: &str| {
        d["messages"].as_array().unwrap().iter().find(|m| m["id"] == id).unwrap().clone()
    };
    let before = d.get(&id).await;
    assert_eq!(before["steps"][0]["checks"]["ok"], true, "{before:#}");
    // A rule that only asks first is no reason to stop anyone from pressing the button.
    rule(
        &d,
        json!({ "title": "Ask about Ravi", "rule": "ask", "scope": { "recipients": ["ravi@example.com"] } }),
    )
    .await;
    assert_eq!(d.get(&other).await["steps"][0]["checks"]["ok"], true);
    rule(&d, json!({ "title": "Nothing to example.com", "rule": "deny", "scope": { "recipients": ["asha@example.com"] } })).await;
    let after = d.get(&id).await;
    let step = &after["steps"][0];
    assert_eq!(step["checks"]["ok"], false, "{after:#}");
    assert_eq!(blocks(step), ["permission_denies"]);
    let words = step["checks"]["blocks"][0]["message"].as_str().unwrap();
    assert!(words.contains("Nothing to example.com"), "it names the rule: {words}");
    assert_eq!(d.get(&other).await["steps"][0]["checks"]["ok"], true, "somebody else is fine");
    // The same on the day's list, where messages are approved in bulk.
    let list = d.ok("outreach.prepared", json!({})).await;
    assert_eq!(first(&list, &id)["checks"]["ok"], false);
    assert_eq!(first(&list, &other)["checks"]["ok"], true);
    // Pressing it anyway is refused, as it always was, and looking cost nothing.
    let fp = step["fingerprint"].clone();
    let no = d.err("outreach.approve", json!({ "id": id, "step": "1", "fingerprint": fp })).await;
    assert_eq!(no.code, Code::Denied);
    assert_eq!(asked(&d), 0);
    // Take the rule away and the message is fine again.
    let rules = d.ok("permissions.list", json!({})).await;
    let deny = rules.as_array().unwrap().iter().find(|p| p["rule"] == "deny").unwrap()["id"].clone();
    d.ok("permissions.remove", json!({ "id": deny })).await;
    assert_eq!(d.get(&id).await["steps"][0]["checks"]["ok"], true);
}

/// Says that Helper had a hand in whatever Boss does, as the agents module does when Helper asked.
struct Asked;
#[async_trait::async_trait]
impl Module for Asked {
    fn name(&self) -> &'static str {
        "asked"
    }
    fn register(&self, s: &mut Setup) {
        s.hands(|_, actor| {
            Ok(if actor.agent_id() == Some("agt_boss") { vec!["agt_helper".into()] } else { vec![] })
        });
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_never_about_the_agent_that_asked_holds_for_what_another_agent_wrote() {
    let d = Desk::with_more(vec![Box::new(Asked)]).await;
    let no = json!({ "title": "Helper never sends", "rule": "deny", "scope": { "agent_ids": ["agt_helper"], "effects": ["send"] } });
    let boss = testkit::agent(&d.k, "agt_boss");
    // Helper asked Boss, Boss wrote it, a person approved it; then the owner said never to Helper.
    let id = boss.call("outreach.start", d.plan("asha@example.com")).await.unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    d.approve(&id, 1).await;
    rule(&d, no.clone()).await;
    assert_eq!(wait(&d, &id).await["state"], "attention");
    assert!(d.inbox.left().is_empty());
    // And with the rule already there, it cannot even be written.
    assert_eq!(boss.call("outreach.start", d.plan("ravi@example.com")).await.unwrap_err().code, Code::Denied);
    // Boss alone, with nobody asking, is not touched by a rule about Helper.
    let alone = testkit::agent(&d.k, "agt_other");
    alone.call("outreach.start", d.plan("meera@example.com")).await.unwrap();
}
