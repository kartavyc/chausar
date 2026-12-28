mod common;

use chausar_kernel::{Actor, Clock, Code, Ctx, MINUTE, Role, testkit};
use chausar_providers::testkit::{Scripted, Step, answer, call};
use common::{Desk, World, id, modules, text};
use serde_json::{Value, json};
use std::sync::Arc;

const REQUEST: &str = "voice.request_call";
const LIST: &str = "voice.incoming_calls";
const ANSWER: &str = "voice.answer_call";
const DECLINE: &str = "voice.decline_call";
const CONFIGURE: &str = "voice.configure_incoming_calls";
const REASON: &str = "Review the sample layout together";

async fn opt_in(d: &Desk) {
    assert_eq!(d.ok("voice.incoming_call_setting", json!({})).await, json!({"enabled":false}));
    d.ok(CONFIGURE, json!({"enabled":true})).await;
}

async fn permission(d: &Desk, rule: &str, prior: Option<&str>, limit: Option<u32>) -> Value {
    d.ok("permissions.save", json!({"id":prior,"policy":{
        "title":"Sample call rule","rule":rule,"scope":{"tools":[REQUEST]},"limits":{"count_per_day":limit}
    }})).await
}

async fn complete_offer(d: &Desk) -> (String, Value) {
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Ask me to talk about the layout.").await, "run_id");
    d.until(&run, "done").await;
    let offer = d.ok(LIST, json!({})).await;
    assert_eq!(offer["conversation_id"], chat, "{:?}", d.brain.last().unwrap().results);
    (chat, offer)
}

async fn active_agent(d: &Desk) -> Ctx {
    let chat = d.chat().await;
    let sent = d.say(&chat, "Review the layout.").await;
    let run = text(&sent, "run_id");
    let working = d.until(&run, "working").await;
    d.owner().with_actor(Actor::Agent { agent_id: text(&working, "agent_id"), run_id: run })
}

fn state(d: &Desk, ring: &Value) -> String {
    d.k.db()
        .read(|db| Ok(db.query_row("SELECT state FROM agent_calls WHERE id=?", [id(ring)], |r| r.get(0))?))
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn scripted_call_is_answered_once_across_owner_contexts_without_using_voice_or_quota_again() {
    let brain = Scripted::new([call(REQUEST, json!({"reason":REASON})), answer("I asked.")]);
    let (home, clock, world) =
        (testkit::temp_home(), Clock::manual(testkit::START), Arc::new(World::default()));
    let mut all = modules(&brain, &world);
    all.push(Box::new(chausar_server::ServerModule::default()));
    let k = testkit::open(home.clone(), clock.clone(), all);
    k.start().await.unwrap();
    let d = Desk { k, home, clock, brain, world };
    d.k.db()
        .write(|tx| {
            for name in ["First", "Second", "Removed"] {
                tx.execute(
                    "INSERT INTO devices(id,name,role,token_hash,created_at) VALUES(?1,?1,'owner',?1,0)",
                    [name],
                )?;
            }
            Ok(())
        })
        .unwrap();
    opt_in(&d).await;
    let policy = permission(&d, "allow", None, Some(1)).await;
    let (chat, offer) = complete_offer(&d).await;
    assert_eq!(offer["reason"], REASON);
    let turn = d.brain.last().unwrap();
    assert!(turn.results[0].as_ref().unwrap().as_str().unwrap().contains(&id(&offer)));
    let uses = || {
        d.k.db()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT count(*) FROM policy_uses WHERE policy_id=?",
                    [id(&policy)],
                    |r| r.get::<_, u32>(0),
                )?)
            })
            .unwrap()
    };
    assert_eq!(uses(), 1);

    let input = json!({"id": id(&offer)});
    let paired = |id| d.k.ctx(Actor::Owner, None).with_device(Some(id), true).with_remote_origin(true);
    let removed = paired("Removed");
    d.k.db()
        .write(|tx| {
            tx.execute("UPDATE devices SET revoked_at=? WHERE id='Removed'", [tx.now])?;
            Ok(())
        })
        .unwrap();
    assert_eq!(removed.call(ANSWER, input.clone()).await.unwrap_err().code, Code::Denied);
    let start = Arc::new(tokio::sync::Barrier::new(2));
    let pick = |device| {
        let (ctx, input, start) = (paired(device), input.clone(), start.clone());
        tokio::spawn(async move {
            start.wait().await;
            ctx.call(ANSWER, input).await.unwrap()
        })
    };
    let (first, second) = tokio::join!(pick("First"), pick("Second"));
    let first = first.unwrap();
    let device = if first.is_null() { "Second" } else { "First" };
    let mut results = [first, second.unwrap()].into_iter().filter(|v| !v.is_null());
    let winner = results.next().unwrap();
    assert_eq!(winner["conversation_id"], chat);
    assert_eq!(winner["agent_id"], offer["agent_id"]);
    assert_eq!(results.next(), None);
    assert_eq!(uses(), 1);
    let recorded: String = d
        .k
        .db()
        .read(|db| {
            Ok(db.query_row("SELECT answered_by FROM agent_calls WHERE id=?", [id(&offer)], |r| r.get(0))?)
        })
        .unwrap();
    assert_eq!(recorded, device);
    assert_eq!(state(&d, &offer), "answered");
    assert!(d.ok(LIST, json!({})).await.is_null());
    assert_eq!(d.ok(DECLINE, input).await, false);
    assert_eq!(d.said(&chat).await, ["owner: Ask me to talk about the layout.", "agent: I asked."]);
    let receipts = d.ok("receipts.list", json!({})).await;
    assert_eq!(receipts.as_array().unwrap().len(), 1);
    assert_eq!(receipts[0]["tool"], REQUEST);
}

#[tokio::test(flavor = "multi_thread")]
async fn opt_in_origin_and_owner_click_apply_at_every_autonomy_level() {
    let d = Desk::new(Scripted::new([Step::Hang])).await;
    let actor = active_agent(&d).await;
    let Actor::Agent { agent_id, run_id } = &actor.actor else { unreachable!() };
    let ask = json!({"reason":REASON});
    for autonomy in ["suggest", "prepare", "within_limits", "autonomous"] {
        d.ok("agents.update", json!({"id":agent_id,"autonomy":autonomy})).await;
        assert_eq!(actor.call(REQUEST, ask.clone()).await.unwrap_err().code, Code::NotAllowedNow);
        assert!(actor.call(CONFIGURE, json!({"enabled":true})).await.is_err());
        assert!(actor.call(ANSWER, json!({"id":"unused"})).await.is_err());
    }
    opt_in(&d).await;
    let wrong = d
        .owner()
        .with_actor(Actor::Agent { agent_id: d.agent("Another agent").await, run_id: run_id.clone() });
    assert_eq!(wrong.call(REQUEST, ask.clone()).await.unwrap_err().code, Code::NotAllowedNow);
    assert_eq!(d.call(REQUEST, ask.clone()).await.unwrap_err().code, Code::NotAllowedNow);
    let no_device = d.owner().with_paired(true);
    assert_eq!(no_device.call(LIST, json!({})).await.unwrap_err().code, Code::Denied);
    let member = d.owner().with_actor(Actor::Person { device_id: "member".into(), role: Role::Member });
    assert_eq!(member.call(ANSWER, json!({"id":"unused"})).await.unwrap_err().code, Code::Denied);
    assert!(d.ok(LIST, json!({})).await.is_null());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_one_time_approval_can_ring_but_a_new_deny_can_stop_it() {
    let d = Desk::new(Scripted::new([Step::Hang])).await;
    opt_in(&d).await;
    let actor = active_agent(&d).await;
    let ask = actor.call(REQUEST, json!({"reason":format!("  {REASON}  ")})).await.unwrap_err();
    assert_eq!(ask.code, Code::ApprovalRequired);
    assert!(d.ok(LIST, json!({})).await.is_null());
    let approval_id = text(ask.data.as_ref().unwrap(), "approval_id");
    let pending = d.ok("approvals.get", json!({"id":approval_id})).await;
    let facts = &pending["facts"];
    let lines = facts["shown"].as_array().unwrap();
    let line = |label: &str| &lines.iter().find(|line| line["label"] == label).unwrap()["text"];
    assert_eq!(line("Call reason"), REASON);
    assert_eq!(
        line("Note"),
        "Ring the owner in Chausar for up to 45 seconds. The voice chat starts only if the owner answers."
    );
    assert_eq!(facts["recipient"], "chausar:owner");
    let seen = &facts["bound"];
    assert!(seen.is_string());
    let input = json!({"reason":"Review the sample colours instead"});
    let edit = d.ok("approvals.preview", json!({"id":approval_id,"input":input})).await;
    assert_ne!(&edit["bound"], seen);
    let stale = d
        .call("approvals.answer", json!({"id":approval_id,"seen":seen,"approve":true,"input":input}))
        .await
        .unwrap_err();
    assert_eq!(stale.code, Code::Conflict);
    assert!(d.ok(LIST, json!({})).await.is_null());
    d.ok("approvals.answer", json!({"id":approval_id,"seen":seen,"approve":true})).await;
    let approved = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let approval = d.ok("approvals.get", json!({"id":approval_id})).await;
            if approval["state"] != "approved" {
                break approval;
            }
            tokio::time::sleep(std::time::Duration::from_millis(15)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(approved["state"], "done", "{approved}");
    let offer = d.ok(LIST, json!({})).await;
    assert_eq!(offer["reason"], REASON);
    assert_eq!(offer["conversation_id"], facts["object_id"]);
    assert!(
        line("Conversation").as_str().unwrap().ends_with(&format!("({})", text(&offer, "conversation_id")))
    );
    permission(&d, "deny", None, None).await;
    assert!(d.ok(ANSWER, json!({"id":id(&offer)})).await.is_null());
    assert_eq!(state(&d, &offer), "cancelled");
    assert!(d.ok(LIST, json!({})).await.is_null());
}

#[tokio::test(flavor = "multi_thread")]
async fn decline_cancel_timeout_and_restart_never_restore_an_offer() {
    let make = || [call(REQUEST, json!({"reason":REASON})), answer("I asked.")];
    let d = Desk::new(Scripted::new(make())).await;
    opt_in(&d).await;
    permission(&d, "allow", None, None).await;

    let (_, declined) = complete_offer(&d).await;
    assert_eq!(d.ok(DECLINE, json!({"id":id(&declined)})).await, true);
    assert_eq!(state(&d, &declined), "declined");
    assert!(d.ok(ANSWER, json!({"id":id(&declined)})).await.is_null());
    d.clock.advance(2 * MINUTE);

    d.brain.then([Step::Hang]);
    let a = active_agent(&d).await;
    let ticket = a.call(REQUEST, json!({"reason":REASON})).await.unwrap();
    let again = a.call(REQUEST, json!({"reason":REASON})).await.unwrap();
    assert_eq!(ticket, again);
    assert_eq!(a.call("voice.cancel_call", json!({"id":id(&ticket)})).await.unwrap(), true);
    assert_eq!(state(&d, &ticket), "cancelled");
    assert!(d.ok(LIST, json!({})).await.is_null());
    d.ok("runs.stop", json!({"id":a.actor.run_id()})).await;
    d.clock.advance(2 * MINUTE);

    d.brain.then(make());
    let (_, missed) = complete_offer(&d).await;
    d.clock.advance(45_000);
    assert!(d.ok(LIST, json!({})).await.is_null());
    testkit::eventually("the call expires without a click", || state(&d, &missed) == "missed").await;
    assert!(d.ok(ANSWER, json!({"id":id(&missed)})).await.is_null());
    assert_eq!(state(&d, &missed), "missed");
    d.clock.advance(2 * MINUTE);

    d.brain.then(make());
    let (_, restart) = complete_offer(&d).await;
    let d = d.restart().await;
    assert!(d.ok(LIST, json!({})).await.is_null());
    assert_eq!(state(&d, &restart), "cancelled");
    assert_eq!(d.ok("voice.incoming_call_setting", json!({})).await, json!({"enabled":true}));

    d.clock.advance(2 * MINUTE);
    d.brain.then(make());
    let (_, silenced) = complete_offer(&d).await;
    d.ok(CONFIGURE, json!({"enabled":false})).await;
    assert!(d.ok(ANSWER, json!({"id":id(&silenced)})).await.is_null());
    assert_eq!(state(&d, &silenced), "cancelled");
}
