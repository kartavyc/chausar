//! `Setup::gate`: while a module holds an actor back, nothing that changes anything runs for it,
//! however the call gets here and whenever the gate closed. Looking goes on.

use chausar_kernel::approval::{self, Answer, ApprovalState};
use chausar_kernel::testkit::{self, agent, eventually, owner};
use chausar_kernel::*;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};

#[derive(Default)]
struct World {
    closed: AtomicBool,
    /// Close it while the call is looking things up.
    closes: AtomicBool,
    ran: AtomicUsize,
}
struct Gated(Arc<World>);
impl Module for Gated {
    fn name(&self) -> &'static str {
        "gated"
    }
    fn register(&self, s: &mut Setup) {
        let w = self.0.clone();
        s.gate(move |_, actor| {
            let held = actor.agent_id().is_some() && w.closed.load(SeqCst);
            Ok(held.then(|| Error::new(Code::Denied, "Show your plan first.")))
        });
        for op in [
            Op::write("demo.put", "Put it there"),
            Op::write("demo.kept", "Put it there").owners_yes("It is the owner's."),
            Op::read("demo.look", "Look"),
            // Its label says it looks; what it would do says otherwise.
            Op::read("demo.looks", "Look")
                .facts(|_| Facts { effect: Some(Effect::Write), ..Facts::default() }),
        ] {
            let (w, r) = (self.0.clone(), self.0.clone());
            let op = op.ready(move |_, _| {
                r.closed.fetch_or(r.closes.load(SeqCst), SeqCst);
                async { Ok(()) }
            });
            s.ops.add(op, move |_: Ctx, _: Value| {
                w.ran.fetch_add(1, SeqCst);
                async { Ok::<Value, Error>(json!({})) }
            });
        }
    }
}
async fn world() -> (Kernel, Arc<World>, Ctx) {
    let w = Arc::new(World::default());
    let k = testkit::kernel(vec![Box::new(Gated(w.clone()))]).await;
    let a = agent(&k, "agt_1");
    (k, w, a)
}
async fn rule(k: &Kernel, rule: &str) {
    let all = json!({"policy": {"title": "Anything", "rule": rule, "scope": {"tools": ["*"]}}});
    owner(k).call("permissions.save", all).await.expect("saved");
}
async fn cards(k: &Kernel) -> usize {
    owner(k).call("approvals.list", json!({})).await.expect("a list").as_array().map_or(0, Vec::len)
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_changes_while_the_gate_is_closed() {
    for how in ["allow", "ask"] {
        let (k, w, a) = world().await;
        rule(&k, how).await;
        w.closed.store(true, SeqCst);
        for op in ["demo.put", "demo.kept", "demo.looks"] {
            let e = a.call(op, json!({})).await.expect_err(op);
            assert_eq!((e.code, e.message.as_str()), (Code::Denied, "Show your plan first."), "{how} {op}");
        }
        assert_eq!((w.ran.load(SeqCst), cards(&k).await), (0, 0), "{how}: nothing ran, nobody was asked");
        owner(&k).call("demo.put", json!({})).await.expect("the owner is never held back");
        w.ran.store(0, SeqCst);
        if how == "allow" {
            a.call("demo.look", json!({})).await.expect("looking is free");
            assert_eq!(w.ran.load(SeqCst), 1);
        }
        k.shutdown().await;
    }
}

/// It closes after the first look at it, while the call is being prepared.
#[tokio::test(flavor = "multi_thread")]
async fn a_gate_that_closes_on_the_way_is_still_a_gate() {
    for how in ["allow", "ask"] {
        let (k, w, a) = world().await;
        rule(&k, how).await;
        w.closes.store(true, SeqCst);
        let e = a.call("demo.put", json!({})).await.expect_err("it is closed by now");
        assert_eq!(e.code, Code::Denied, "{how}: {e:?}");
        assert_eq!((w.ran.load(SeqCst), cards(&k).await), (0, 0), "{how}");
        k.shutdown().await;
    }
}

/// Asked before, approved after: the yes was for the call, and the call is held back now.
#[tokio::test(flavor = "multi_thread")]
async fn an_approved_call_passes_the_gate_too() {
    for op in ["demo.put", "demo.kept"] {
        let (k, w, a) = world().await;
        rule(&k, "ask").await;
        let e = a.call(op, json!({})).await.expect_err("asks");
        let id = e.data.expect("data")["approval_id"].as_str().expect("an id").to_string();
        w.closed.store(true, SeqCst);
        let yes = Answer {
            id: id.clone(),
            approve: true,
            note: None,
            remember: None,
            limits: None,
            input: None,
            seen: Some(testkit::seen(&id)),
        };
        let _ = approval::answer(&owner(&k), yes).await;
        eventually("the request to be settled", || {
            let s = k.db().read(|c| approval::get(c, &id)).expect("there").state;
            s != ApprovalState::Pending && s != ApprovalState::Approved
        })
        .await;
        assert_eq!(w.ran.load(SeqCst), 0, "{op}");
        k.shutdown().await;
    }
}
