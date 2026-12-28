//! ACP interruption with no provider tool events and no real external action.

#[path = "common/acp_permission.rs"]
mod acp_permission;
mod common;

use chausar_kernel::approval::native::{NativePermissionDelivery as Delivery, Reply};
use chausar_kernel::{Actor, Clock, Code, Module, NewEvent, Role, Setup, testkit};
use chausar_providers::testkit::{PROVIDER, Scripted, Step, answer};
use chausar_providers::{PrivateDir, ProviderHub};
use common::{Desk, id, text};
use rusqlite::params;
use serde_json::json;
use std::sync::Arc;

const ORIGINAL: &str = "Do the sample action.";
const REVIEW: &str = "I checked the sample action. Summarize the result.";

struct FixtureHub(Arc<ProviderHub>);

impl Module for FixtureHub {
    fn name(&self) -> &'static str {
        "providers"
    }

    fn register(&self, setup: &mut Setup) {
        setup.provide(self.0.clone());
    }
}

async fn acp_desk(place: &PrivateDir, role: &str) -> Desk {
    let hub = ProviderHub::empty();
    hub.add(PROVIDER, "Fixture ACP", acp_permission::runtime(role, place));
    let (home, clock, world) =
        (testkit::temp_home(), Clock::manual(testkit::START), Arc::<common::World>::default());
    let modules: Vec<Box<dyn Module>> = vec![
        Box::new(FixtureHub(Arc::new(hub))),
        Box::new(common::Fixture(world.clone())),
        Box::new(chausar_agents::Agents),
        Box::new(chausar_server::ServerModule::default()),
    ];
    let k = testkit::open(home.clone(), clock.clone(), modules);
    k.start().await.unwrap();
    let brain = Scripted::replying(|_| vec![answer("Reviewed summary.")]);
    Desk { k, home, clock, brain, world }
}

async fn saw_silent_action(d: &Desk, run: &str, place: &PrivateDir) {
    testkit::eventually("the local ACP fixture acted after decoding the prompt", || {
        std::fs::read_to_string(place.path().join("outcome")).as_deref().is_ok_and(|s| s == "acted")
    })
    .await;
    let kinds: Vec<_> =
        d.k.db()
            .events_after(0, 10_000)
            .unwrap()
            .into_iter()
            .filter(|e| e.topic == "runs" && e.entity_id == run)
            .map(|e| e.kind)
            .collect();
    assert!(kinds.iter().any(|k| k == "acp_prompt_dispatching"));
    assert!(!kinds.iter().any(|k| k == "native_action_dispatching"));
    assert_eq!(d.ok("runs.calls", json!({"id":run})).await, json!([]));
}

async fn requires_review(d: &Desk, run: &str) {
    let failed = d.until(run, "failed").await;
    assert_eq!(failed["error"]["code"], "uncertain");
    assert_eq!(failed["turn"], 1);
    for input in [json!({"id":run}), json!({"id":run,"note":"  "})] {
        assert_eq!(d.call("runs.resume", input).await.unwrap_err().code, Code::Uncertain);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_or_restarting_silent_acp_requires_review_before_a_fresh_turn() {
    for explicit_stop in [true, false] {
        let place = PrivateDir::new().unwrap();
        let d = acp_desk(&place, "silent-stall").await;
        let run = text(&d.say(&d.chat().await, ORIGINAL).await, "run_id");
        saw_silent_action(&d, &run, &place).await;
        let d = if explicit_stop {
            assert_eq!(d.ok("runs.stop", json!({"id":run})).await["stopped"], 1);
            requires_review(&d, &run).await;
            assert_eq!(d.ok("runs.stop", json!({"id":run})).await["stopped"], 0);
            d.restart().await
        } else {
            d.crash().await
        };
        requires_review(&d, &run).await;
        assert!(d.brain.seen().is_empty());
        d.ok("runs.resume", json!({"id":run,"note":REVIEW})).await;
        assert_eq!(d.until(&run, "done").await["result"], "Reviewed summary.");
        let seen = d.brain.last().unwrap();
        assert_eq!(seen.session, None);
        assert!(seen.text().contains(REVIEW));
        assert!(!seen.text().contains(ORIGINAL));
        assert!(
            seen.history.iter().any(|p| p.text.contains("The outcome of an earlier action is uncertain."))
        );
        d.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn lowering_agent_autonomy_requires_review_for_silent_acp() {
    let place = PrivateDir::new().unwrap();
    let d = acp_desk(&place, "silent-stall").await;
    let agent = id(&d.lead().await);
    d.ok("agents.update", json!({"id":agent,"autonomy":"autonomous"})).await;
    let run = text(&d.say(&d.chat().await, ORIGINAL).await, "run_id");
    saw_silent_action(&d, &run, &place).await;
    d.ok("agents.update", json!({"id":agent,"autonomy":"prepare"})).await;
    requires_review(&d, &run).await;
    assert_eq!(d.run(&run).await["error"]["data"]["review_run"], run);
    d.k.shutdown().await;
}

#[cfg(unix)]
async fn autonomy_drain_waits_for_exit(role: &str, ready: &str) {
    use std::time::Duration;
    use tokio::time::timeout;

    let place = PrivateDir::new().unwrap();
    let d = acp_desk(&place, role).await;
    let agent = id(&d.lead().await);
    d.ok("agents.update", json!({"id":agent,"autonomy":"autonomous"})).await;
    let run = text(&d.say(&d.chat().await, ORIGINAL).await, "run_id");
    testkit::eventually("the ACP fixture is ready to be stopped", || {
        std::fs::read_to_string(place.path().join("outcome")).as_deref().is_ok_and(|s| s == ready)
    })
    .await;
    let owner = d.owner();
    let mut save =
        tokio::spawn(
            async move { owner.call("agents.update", json!({"id":agent,"autonomy":"prepare"})).await },
        );
    testkit::eventually("the ACP fixture received TERM", || place.path().join("stopping").is_file()).await;
    if role == "cancel-drain" {
        assert!(place.path().join("cancelled").is_file());
    }
    assert!(
        timeout(Duration::from_millis(200), &mut save).await.is_err(),
        "the settings save returned while the ACP process was still alive"
    );
    std::fs::write(place.path().join("exit"), b"exit now").unwrap();
    assert_eq!(timeout(Duration::from_secs(8), save).await.unwrap().unwrap().unwrap()["autonomy"], "prepare");
    assert!(place.path().join("exiting").is_file());
    if role == "cancel-drain" {
        requires_review(&d, &run).await;
    }
    d.k.shutdown().await;
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn acknowledged_acp_cancellation_drains_until_process_exit() {
    autonomy_drain_waits_for_exit("cancel-drain", "acted").await;
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn acp_cancellation_during_initialize_drains_until_process_exit() {
    autonomy_drain_waits_for_exit("initialize-drain", "initializing").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn changing_a_member_to_viewer_requires_review_for_their_silent_acp_turn() {
    let place = PrivateDir::new().unwrap();
    let d = acp_desk(&place, "silent-stall").await;
    let ws = testkit::first_workspace(&d.k);
    d.k.db()
        .write(|tx| {
            tx.execute("UPDATE workspaces SET kind='business' WHERE id=?", [&ws])?;
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces)
             VALUES('member','Sample member','member','member',0,?)",
                [json!([ws]).to_string()],
            )?;
            Ok(())
        })
        .unwrap();
    let member = d.k.ctx(Actor::Person { device_id: "member".into(), role: Role::Member }, Some(&ws));
    let chat = d.chat().await;
    let sent = member.call("messages.send", json!({"conversation_id":chat,"text":ORIGINAL})).await.unwrap();
    let run = text(&sent, "run_id");
    saw_silent_action(&d, &run, &place).await;
    d.ok("devices.set_role", json!({"id":"member","role":"viewer"})).await;
    requires_review(&d, &run).await;
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn zero_byte_permission_evidence_clears_only_the_exact_dispatch() {
    for (delivery, linked, review) in [
        (Delivery::Withheld, true, false),
        (Delivery::Cancelled, true, false),
        (Delivery::Uncertain, true, true),
        (Delivery::Sent, true, true),
        (Delivery::Withheld, false, true),
    ] {
        // An ACP-shaped run with no native prompt dispatch isolates the permission evidence.
        let brain = Scripted::new([Step::Hang]);
        brain.with_unattributed_tool_steps();
        let d = Desk::new(brain.clone()).await;
        let agent = id(&d.lead().await);
        d.plan_first(&agent, true).await;
        let run = text(&d.say(&d.chat().await, ORIGINAL).await, "run_id");
        testkit::eventually("the constrained turn opened", || !brain.seen().is_empty()).await;
        assert!(!brain.last().unwrap().own_tools);
        let ws = testkit::first_workspace(&d.k);
        let actor = Actor::Agent { agent_id: agent, run_id: run.clone() };
        let mut reply = Reply::new(&d.owner().with_actor(actor.clone()), "fixture_approval").unwrap();
        d.k.db().write(|tx| {
            tx.execute(
                "INSERT INTO approvals(id,workspace_id,tool,title,summary,effect,input,facts,because,actor,digest,
                 state,expires_at,created_at,updated_at,native_permission_delivery)
                 VALUES('fixture_approval',?1,'runs.own_tool','Fixture','Fixture','write','{}','{}','fixture',
                 ?2,'fixture','done',0,0,0,'waiting')",
                params![ws, serde_json::to_string(&actor)?],
            )?;
            tx.emit(NewEvent::new(&ws, "runs", "native_action_dispatching", &run,
                json!({"turn":1,"provider_id":PROVIDER,"approval_id":if linked { "fixture_approval" } else { "other_approval" }}),
            ))?;
            Ok(())
        }).unwrap();
        reply.begin().unwrap();
        if delivery != Delivery::Uncertain {
            reply.finish(delivery);
        }
        assert_eq!(d.ok("runs.stop", json!({"id":run})).await["stopped"], 1);
        if review {
            requires_review(&d, &run).await;
        } else {
            d.until(&run, "stopped").await;
        }
        d.k.shutdown().await;
    }
}
