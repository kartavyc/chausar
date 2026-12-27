//! A held workspace: nothing acts in it by itself until the owner switches it on, and then only
//! what was shown.

use chausar_kernel::hold::{self, Keep, Otherwise, Waking, WakingKind, Why};
use chausar_kernel::job::{JobCtx, JobHandler, Outcome};
use chausar_kernel::testkit::{self, eventually, first_workspace, owner};
use chausar_kernel::*;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};

#[derive(Default)]
struct Counts {
    ran: AtomicU32,
    sent: AtomicU32,
    heard: AtomicU32,
}
struct Demo(Arc<Counts>);
struct Work(Arc<Counts>);
#[async_trait::async_trait]
impl JobHandler for Work {
    async fn run(&self, _: JobCtx) -> Result<Outcome> {
        self.0.ran.fetch_add(1, SeqCst);
        Outcome::done()
    }
}
struct Ear(Arc<Counts>);
#[async_trait::async_trait]
impl Subscriber for Ear {
    async fn on_event(&self, _: &Kernel, e: &Event) -> Result<()> {
        if e.kind == "inbound" {
            self.0.heard.fetch_add(1, SeqCst);
        }
        Ok(())
    }
}
#[async_trait::async_trait]
impl Module for Demo {
    fn name(&self) -> &'static str {
        "demo"
    }
    fn register(&self, s: &mut Setup) {
        s.job("demo.work", Work(self.0.clone()));
        s.subscribe("demo", &["demo"], Ear(self.0.clone()));
        let n = self.0.clone();
        s.ops.add(Op::new(Effect::Write, "demo.note", "Write a note"), |_c: Ctx, _: Empty| async move {
            Ok(DONE)
        });
        s.ops.add(Op::new(Effect::Send, "demo.send", "Send a note"), move |c: Ctx, _: Empty| {
            let n = n.clone();
            async move {
                c.external("demo.send", "k", "a note", json!({}), || async move {
                    n.sent.fetch_add(1, SeqCst);
                    Dispatch::Confirmed(json!({}))
                })
                .await?;
                Ok(DONE)
            }
        });
    }
    fn waking(&self, c: &rusqlite::Connection, ws: &str) -> Result<Option<Vec<Waking>>> {
        let n: i64 =
            c.query_row("SELECT count(*) FROM jobs WHERE workspace_id=? AND kind='demo.work'", [ws], |r| {
                r.get(0)
            })?;
        Ok(Some(vec![Waking {
            id: "demo:schedule:1".into(),
            kind: WakingKind::Schedule,
            title: format!("{n} pieces of work"),
            detail: "Runs them".into(),
            next_at: None,
            otherwise: Otherwise::AsShown,
        }]))
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_held_workspace_does_nothing_by_itself_until_it_wakes() {
    let n = Arc::new(Counts::default());
    let k = testkit::kernel(vec![Box::new(Demo(n.clone()))]).await;
    let ws = first_workspace(&k);
    k.db()
        .write(|tx| {
            hold::put(tx, &ws, Why::Arrived)?;
            tx.enqueue(NewJob::new(&ws, "demo.work", json!({})))?;
            tx.emit(NewEvent::new(&ws, "demo", "inbound", "m1", json!({})))?;
            tx.execute(
                "INSERT INTO policies(id,workspace_id,title,rule,scope,limits,enabled,origin,created_at,updated_at) VALUES('pol_a',?,'Send freely','allow','{}','{}',1,'owner',1,1)",
                [&ws],
            )?;
            Ok(())
        })
        .unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    assert_eq!(n.ran.load(SeqCst), 0, "no job runs");
    assert_eq!(n.heard.load(SeqCst), 0, "no subscriber hears it");
    for actor in [
        Actor::Agent { agent_id: "agt_a".into(), run_id: "run_a".into() },
        Actor::System { name: "chausar".into() },
        Actor::Workflow { workflow_id: "wf_a".into(), run_id: "run_b".into(), step: None, reach: None },
    ] {
        let e = k.ctx(actor.clone(), Some(&ws)).call("demo.send", json!({})).await.unwrap_err();
        assert_eq!(e.code, Code::NotAllowedNow, "{actor:?}");
        let e = k.ctx(actor.clone(), Some(&ws)).call("demo.note", json!({})).await.unwrap_err();
        assert_eq!(e.code, Code::NotAllowedNow, "{actor:?}");
    }
    assert_eq!(n.sent.load(SeqCst), 0, "nothing reaches outside");
    // The owner looks and changes things.
    owner(&k).call("demo.note", json!({})).await.unwrap();

    let list = k.db().read(|c| k.waking(c, &ws)).unwrap();
    assert!(list.items.iter().any(|i| i.id == "kernel:rule:pol_a" && i.detail.contains("Allow")), "{list:?}");
    assert!(list.items.iter().any(|i| i.id == "demo:schedule:1"));
    // What was shown is what is switched on: if it changed since, nothing changes.
    k.db().write(|tx| tx.enqueue(NewJob::new(&ws, "demo.work", json!({"n": 2})))).unwrap();
    let e = k.wake("owner", &ws, &list.content, &Keep::default()).unwrap_err();
    assert_eq!(e.code, Code::Conflict);
    assert!(k.is_held(&ws));
    let list = k.db().read(|c| k.waking(c, &ws)).unwrap();
    k.wake("owner", &ws, &list.content, &Keep::default()).unwrap();

    eventually("the work and the waiting event", || n.ran.load(SeqCst) == 2 && n.heard.load(SeqCst) == 1)
        .await;
    let enabled: i64 = k
        .db()
        .read(|c| Ok(c.query_row("SELECT enabled FROM policies WHERE id='pol_a'", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(enabled, 0, "a rule that allows without asking is off unless kept");
    let agent = k.ctx(Actor::Agent { agent_id: "agt_a".into(), run_id: "run_a".into() }, Some(&ws));
    let r: Result<Value> = agent.call("demo.note", json!({})).await;
    assert!(r.is_ok(), "awake again: {r:?}");
}
