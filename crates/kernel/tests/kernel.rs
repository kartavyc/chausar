use chausar_kernel::approval::{self, Answer, ApprovalState, Remember};
use chausar_kernel::external::{self, ReceiptState};
use chausar_kernel::job::{self, JobMachine, JobState};
use chausar_kernel::machine::describe;
use chausar_kernel::policy::{Limits, PolicyInput, Rule, Scope};
use chausar_kernel::testkit::{self, agent, eventually, first_workspace, owner};
use chausar_kernel::*;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};

#[derive(Default)]
struct Counts {
    sent: AtomicU32,
    step: AtomicU32,
    tries: AtomicU32,
    seen: AtomicU32,
}
struct Demo(Arc<Counts>);
#[derive(Serialize, Deserialize, JsonSchema)]
struct Mail {
    to: String,
    text: String,
    #[serde(default)]
    cost: Option<Money>,
}
struct Flaky(Arc<Counts>);
#[async_trait::async_trait]
impl JobHandler for Flaky {
    async fn run(&self, j: JobCtx) -> Result<Outcome> {
        let c = self.0.clone();
        let v: u32 = j.step("once", || async move { Ok(c.step.fetch_add(1, SeqCst) + 1) }).await?;
        if self.0.tries.fetch_add(1, SeqCst) < 2 {
            return Err(Error::unavailable("down"));
        }
        Ok(Outcome::Done(json!(v)))
    }
}
struct Waits;
#[async_trait::async_trait]
impl JobHandler for Waits {
    async fn run(&self, j: JobCtx) -> Result<Outcome> {
        let open: Option<bool> = j.read(|c| Ok(base::setting(c, "door")?.and_then(|v| v.as_bool())))?;
        if open == Some(true) {
            Outcome::done()
        } else {
            Ok(Outcome::Wait { key: "door".into(), until: None })
        }
    }
}
struct Slow;
#[async_trait::async_trait]
impl JobHandler for Slow {
    async fn run(&self, j: JobCtx) -> Result<Outcome> {
        j.cancel.cancelled().await;
        Err(Error::new(Code::Cancelled, "Stopped."))
    }
}
struct Seen(Arc<Counts>);
#[async_trait::async_trait]
impl Subscriber for Seen {
    async fn on_event(&self, _: &Kernel, e: &Event) -> Result<()> {
        if e.kind == "created" {
            self.0.seen.fetch_add(1, SeqCst);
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
        s.job("demo.flaky", Flaky(self.0.clone()));
        s.job("demo.waits", Waits);
        s.job("demo.slow", Slow);
        s.subscribe("demo", &["workspaces"], Seen(self.0.clone()));
        let n = self.0.clone();
        s.ops.add(
            Op::new(Effect::Send, "demo.send", "Send a message").facts(|v| Facts {
                recipient: v["to"].as_str().map(Into::into),
                amount: serde_json::from_value(v["cost"].clone()).ok(),
                effect: v["cost"].is_object().then_some(Effect::Spend),
                summary: Some(format!("Send a message to {}", v["to"].as_str().unwrap_or("someone"))),
                ..Default::default()
            }),
            move |c: Ctx, m: Mail| {
                let n = n.clone();
                async move {
                    let key = format!("mail:{}:{}", m.to, m.text);
                    let text = m.text.clone();
                    c.external("demo.send", &key, "a message", json!({"to": m.to}), || async move {
                        n.sent.fetch_add(1, SeqCst);
                        match text.as_str() {
                            "lost" => Dispatch::Unknown("connection dropped".into()),
                            "hangs" => std::future::pending().await,
                            "bad" => Dispatch::Rejected(Error::invalid("No such address.")),
                            _ => Dispatch::Confirmed(json!({"id": "m1"})),
                        }
                    })
                    .await
                }
            },
        );
    }
}
async fn demo() -> (Kernel, Arc<Counts>) {
    let n = Arc::new(Counts::default());
    (testkit::kernel(vec![Box::new(Demo(n.clone()))]).await, n)
}
fn mail(to: &str, text: &str) -> Value {
    json!({"to": to, "text": text})
}

#[test]
fn machines_are_sound() {
    for m in [
        describe::<JobMachine>(),
        describe::<approval::ApprovalMachine>(),
        describe::<external::ReceiptMachine>(),
        describe::<base::WorkspaceMachine>(),
    ] {
        assert_eq!(m.audit(), Vec::<String>::new());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_asks_once_and_approval_runs_that_exact_call_once() {
    let (k, n) = demo().await;
    let a = agent(&k, "agt_1");
    let e = a.call("demo.send", mail("a@x.in", "hi")).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired);
    let again = a.call("demo.send", mail("a@x.in", "hi")).await.unwrap_err();
    assert_eq!(e.data, again.data, "the same question is not asked twice");
    assert_eq!(n.sent.load(SeqCst), 0);
    let id = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
    approval::answer(
        &owner(&k),
        Answer {
            id: id.clone(),
            approve: true,
            note: None,
            remember: Some(Remember::Same),
            limits: None,
            input: None,
            seen: Some(testkit::seen(&id)),
        },
    )
    .await
    .unwrap();
    eventually("approved call", || {
        k.db().read(|c| approval::get(c, &id)).unwrap().state == ApprovalState::Done
    })
    .await;
    assert_eq!(n.sent.load(SeqCst), 1);
    // Remembered for this recipient only.
    a.call("demo.send", mail("a@x.in", "second")).await.unwrap();
    assert_eq!(a.call("demo.send", mail("b@x.in", "hi")).await.unwrap_err().code, Code::ApprovalRequired);
    assert!(
        approval::answer(
            &owner(&k),
            Answer { id, approve: false, note: None, remember: None, limits: None, input: None, seen: None }
        )
        .await
        .is_err()
    );
}

/// "Always" must never mean more than the owner saw.
#[tokio::test(flavor = "multi_thread")]
async fn a_remembered_yes_covers_only_who_the_owner_saw() {
    let (k, _) = demo().await;
    let (a, o) = (agent(&k, "agt_1"), owner(&k));
    let ask = |input: Value| {
        let a = a.clone();
        async move {
            let e = a.call("demo.send", input).await.unwrap_err();
            assert_eq!(e.code, Code::ApprovalRequired);
            e.data.unwrap()["approval_id"].as_str().unwrap().to_string()
        }
    };
    let yes = |id: &str, input: Option<Value>| Answer {
        id: id.into(),
        approve: true,
        note: None,
        remember: Some(Remember::Same),
        limits: None,
        input,
        seen: Some(testkit::seen(id)),
    };
    // The owner corrects the address, then says always: the corrected one is remembered.
    let id = ask(mail("wrong@x.in", "hi")).await;
    let right = mail("right@x.in", "hi");
    // A yes to the edited call names the edited call as it was shown (`approvals.preview`).
    let seen = Some(testkit::seen_edited(&k, &id, &right).await);
    let done = approval::answer(&o, Answer { seen, ..yes(&id, Some(right)) }).await.unwrap();
    assert_eq!(done.facts.recipient.as_deref(), Some("right@x.in"));
    a.call("demo.send", mail("right@x.in", "again")).await.unwrap();
    ask(mail("wrong@x.in", "again")).await;
    // Nobody named: it cannot be remembered, and the request stays open.
    let id = ask(mail("", "hi")).await;
    assert_eq!(approval::answer(&o, yes(&id, None)).await.unwrap_err().code, Code::InvalidInput);
    assert_eq!(k.db().read(|c| approval::get(c, &id)).unwrap().state, ApprovalState::Pending);
    ask(mail("b@x.in", "hi")).await;
}

/// Before a yes to an edited request, the owner sees what that one costs. Looking changes nothing.
#[tokio::test(flavor = "multi_thread")]
async fn an_edited_request_is_looked_at_before_it_is_answered() {
    let (k, n) = demo().await;
    let (a, o) = (agent(&k, "agt_1"), owner(&k));
    let pay =
        |to: &str, minor: i64| json!({"to": to, "text": "hi", "cost": {"minor": minor, "currency": "INR"}});
    let e = a.call("demo.send", pay("a@x.in", 500)).await.unwrap_err();
    let id = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
    let edited = json!({"id": id, "input": pay("b@x.in", 900)});
    let seen: Facts =
        serde_json::from_value(o.call("approvals.preview", edited.clone()).await.unwrap()).unwrap();
    assert_eq!(seen.amount, Some(Money::new(900, "INR").unwrap()));
    assert_eq!(seen.recipient.as_deref(), Some("b@x.in"));
    let still = k.db().read(|c| approval::get(c, &id)).unwrap();
    assert_eq!((still.state, still.input), (ApprovalState::Pending, pay("a@x.in", 500)));
    assert_eq!(n.sent.load(SeqCst), 0);
    assert!(a.call("approvals.preview", edited).await.is_err(), "only the owner's screen asks");
}

#[tokio::test(flavor = "multi_thread")]
async fn external_actions_are_not_repeated() {
    let (k, n) = demo().await;
    let o = owner(&k);
    o.call("demo.send", mail("a@x.in", "hi")).await.unwrap();
    o.call("demo.send", mail("a@x.in", "hi")).await.unwrap();
    assert_eq!(n.sent.load(SeqCst), 1, "a confirmed key is answered from its receipt");
    let lost = o.call("demo.send", mail("a@x.in", "lost")).await.unwrap_err();
    assert_eq!(lost.code, Code::Uncertain);
    assert_eq!(o.call("demo.send", mail("a@x.in", "lost")).await.unwrap_err().code, Code::Uncertain);
    assert_eq!(n.sent.load(SeqCst), 2, "an uncertain action is never repeated");
    let id = lost.data.unwrap()["receipt_id"].as_str().unwrap().to_string();
    o.call("receipts.settle", json!({"id": id, "happened": false})).await.unwrap();
    assert_eq!(o.call("demo.send", mail("a@x.in", "lost")).await.unwrap_err().code, Code::Uncertain);
    assert_eq!(n.sent.load(SeqCst), 3, "settled as not done, so it may be tried again");
    assert_eq!(o.call("demo.send", mail("a@x.in", "bad")).await.unwrap_err().code, Code::InvalidInput);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_manual_settlement_cannot_substitute_for_a_verified_receipt() {
    let (k, _) = demo().await;
    let o = owner(&k);
    let lost = o
        .external("demo.send", "verified:demo:one", "Example", json!({}), || async {
            Dispatch::Unknown("No answer".into())
        })
        .await
        .unwrap_err();
    let id = lost.data.unwrap()["receipt_id"].as_str().unwrap().to_string();
    for happened in [true, false] {
        let answer = o.call("receipts.settle", json!({"id":id,"happened":happened})).await;
        assert_eq!(answer.unwrap_err().code, Code::Conflict);
    }
    assert_eq!(k.db().read(|c| external::get(c, &id)).unwrap().state, ReceiptState::Uncertain);
}

/// A call we stopped listening to (a timeout, a cancelled run) is unknown at once, not at restart.
#[tokio::test(flavor = "multi_thread")]
async fn a_dropped_external_call_is_uncertain() {
    let (k, n) = demo().await;
    let o = owner(&k);
    let stop = o.cancel.child_token();
    let call = tokio::spawn({
        let n = n.clone();
        // The grant can end after the action leaves, but the receipt still needs an outcome.
        let c = o.clone().with_cancel(stop.clone()).with_write_check(move |_| {
            if n.sent.load(SeqCst) > 0 {
                return Err(Error::new(Code::Denied, "The grant ended."));
            }
            Ok(())
        });
        async move { c.call("demo.send", mail("a@x.in", "hangs")).await }
    });
    eventually("sending", || n.sent.load(SeqCst) == 1).await;
    stop.cancel();
    assert_eq!(call.await.unwrap().unwrap_err().code, Code::Cancelled);
    let ws = testkit::first_workspace(&k);
    let r = k.db().read(|c| external::list(c, &ws, None, 10)).unwrap();
    assert_eq!(r.iter().map(|r| r.state).collect::<Vec<_>>(), [external::ReceiptState::Uncertain]);
}
/// A preview knows what one particular call would do, and does nothing.
#[tokio::test(flavor = "multi_thread")]
async fn facts_describe_a_call_without_making_it() {
    let (k, n) = demo().await;
    let input = json!({"to": "a@x.in", "text": "hi", "cost": {"minor": 500, "currency": "INR"}});
    let (spec, facts) = owner(&k).facts("demo.send", &input).await.unwrap();
    assert_eq!((spec.effect, facts.effect), (Effect::Send, Some(Effect::Spend)));
    assert_eq!(facts.summary.as_deref(), Some("Send a message to a@x.in"));
    assert_eq!(n.sent.load(SeqCst), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn mandates_have_limits_and_deny_wins() {
    let (k, _) = demo().await;
    let (a, ws) = (agent(&k, "agt_1"), first_workspace(&k));
    let inr = |m| Money::new(m, "INR").unwrap();
    let save = |rule, scope: Scope, limits| {
        k.db()
            .write(|tx| {
                policy::save(
                    tx,
                    &ws,
                    None,
                    PolicyInput { title: "Ads".into(), rule, scope, limits, enabled: true },
                    "owner",
                )
            })
            .unwrap()
    };
    save(
        Rule::Allow,
        Scope { tools: vec!["demo.*".into()], ..Default::default() },
        Limits { max_each: Some(inr(500)), max_per_day: Some(inr(900)), ..Default::default() },
    );
    let buy =
        |m: i64, t: &str| json!({"to": "shop@x.in", "text": t, "cost": {"minor": m, "currency": "INR"}});
    a.call("demo.send", buy(500, "1")).await.unwrap();
    assert_eq!(a.call("demo.send", buy(501, "2")).await.unwrap_err().code, Code::ApprovalRequired);
    assert_eq!(
        a.call("demo.send", buy(500, "3")).await.unwrap_err().code,
        Code::ApprovalRequired,
        "over the daily total"
    );
    a.call("demo.send", buy(400, "4")).await.unwrap();
    assert_eq!(
        a.call("demo.send", json!({"to": "shop@x.in", "text": "5"})).await.unwrap_err().code,
        Code::ApprovalRequired,
        "unknown amount"
    );
    k.clock().advance(DAY + 1);
    a.call("demo.send", buy(500, "6")).await.unwrap();
    save(Rule::Deny, Scope { recipients: vec!["@x.in".into()], ..Default::default() }, Limits::default());
    assert_eq!(a.call("demo.send", buy(1, "7")).await.unwrap_err().code, Code::Denied);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_monthly_allowance_counts_any_thirty_days() {
    let (k, _) = demo().await;
    let (a, o, ws) = (agent(&k, "agt_1"), owner(&k), first_workspace(&k));
    let allow = json!({"title": "Search", "rule": "allow", "scope": {"tools": ["demo.*"]},
        "limits": {"max_per_month": {"minor": 1000, "currency": "INR"}}});
    o.call("permissions.save", json!({"policy": allow})).await.unwrap();
    let buy =
        |m: i64, t: &str| json!({"to": "shop@x.in", "text": t, "cost": {"minor": m, "currency": "INR"}});
    a.call("demo.send", buy(600, "1")).await.unwrap();
    k.clock().advance(20 * DAY);
    a.call("demo.send", buy(400, "2")).await.unwrap();
    let over = a.call("demo.send", buy(1, "3")).await.unwrap_err();
    assert_eq!(over.code, Code::ApprovalRequired, "the whole allowance is used");
    let dollars = json!({"to": "shop@x.in", "text": "4", "cost": {"minor": 1, "currency": "USD"}});
    assert_eq!(a.call("demo.send", dollars).await.unwrap_err().code, Code::ApprovalRequired);
    // Day 31: the first purchase no longer counts, the second still does.
    k.clock().advance(11 * DAY);
    assert_eq!(a.call("demo.send", buy(601, "5")).await.unwrap_err().code, Code::ApprovalRequired);
    a.call("demo.send", buy(600, "6")).await.unwrap();
    assert_eq!(k.db().read(|c| policy::list(c, &ws)).unwrap().len(), 1);
}

/// A name the engine does not know must never turn into "no limit" or "everyone".
#[tokio::test(flavor = "multi_thread")]
async fn a_misspelt_limit_or_scope_is_refused() {
    let (k, _) = demo().await;
    let (o, ws) = (owner(&k), first_workspace(&k));
    for policy in [
        json!({"title": "a", "rule": "allow", "limits": {"max_per_moth": {"minor": 1, "currency": "INR"}}}),
        json!({"title": "b", "rule": "allow", "scope": {"recipient": ["asha@x.in"]}}),
        json!({"title": "c", "rule": "allow", "limit": {"count_per_day": 1}}),
    ] {
        let e = o.call("permissions.save", json!({"policy": policy})).await.unwrap_err();
        assert_eq!(e.code, Code::InvalidInput, "{e:?}");
    }
    assert!(k.db().read(|c| policy::list(c, &ws)).unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn agents_cannot_grant_themselves_authority() {
    let (k, _) = demo().await;
    let a = agent(&k, "agt_1");
    let p = json!({"policy": {"title": "all", "rule": "allow", "scope": {"tools": ["*"]}}});
    assert_eq!(a.call("permissions.save", p.clone()).await.unwrap_err().code, Code::ApprovalRequired);
    assert_eq!(
        a.call(
            "approvals.answer",
            json!({"id": "x", "seen": chausar_kernel::testkit::seen("x"), "approve": true})
        )
        .await
        .unwrap_err()
        .code,
        Code::Denied
    );
    let e = a.call("tools.call", json!({"name": "permissions.save", "input": p})).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "the indirect route is checked too");
}

#[tokio::test(flavor = "multi_thread")]
async fn jobs_retry_keep_finished_steps_wait_and_cancel() {
    let (k, n) = demo().await;
    let ws = first_workspace(&k);
    let state = |id: &str| k.db().read(|c| job::get(c, id)).unwrap().state;
    let add = |kind: &str| k.db().write(|tx| tx.enqueue(NewJob::new(&ws, kind, json!({})))).unwrap();
    let id = add("demo.flaky");
    for _ in 0..2 {
        eventually("retry queued", || state(&id) == JobState::Queued && n.tries.load(SeqCst) > 0).await;
        k.clock().advance(MINUTE);
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    }
    eventually("flaky done", || {
        k.clock().advance(SECOND);
        state(&id) == JobState::Done
    })
    .await;
    assert_eq!(
        (n.step.load(SeqCst), n.tries.load(SeqCst)),
        (1, 3),
        "the finished step ran once across three tries"
    );

    let w = add("demo.waits");
    eventually("waiting", || state(&w) == JobState::Waiting).await;
    k.db()
        .write(|tx| {
            base::set_setting(tx, "door", &json!(true))?;
            tx.wake_jobs("door")
        })
        .unwrap();
    eventually("woken", || state(&w) == JobState::Done).await;

    let s = add("demo.slow");
    eventually("running", || state(&s) == JobState::Running).await;
    k.db().write(|tx| tx.cancel_job(&s, "stop")).unwrap();
    eventually("cancelled", || state(&s) == JobState::Cancelled).await;
    assert!(k.db().write(|tx| tx.cancel_job(&s, "again")).is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restart_resumes_jobs_and_marks_lost_actions_uncertain() {
    let (home, clock, n) = (testkit::temp_home(), Clock::manual(testkit::START), Arc::new(Counts::default()));
    let k = testkit::open(home.clone(), clock.clone(), vec![Box::new(Demo(n.clone()))]);
    let ws = first_workspace(&k);
    let id = k.db().write(|tx| {
        tx.execute("INSERT INTO receipts(id,workspace_id,tool,key,summary,request,state,attempts,created_at,updated_at) VALUES('rct_1',?1,'demo.send','k','a payment','{}','sending',1,0,0)", [&ws])?;
        let id = tx.enqueue(NewJob::new(&ws, "demo.waits", json!({})))?;
        tx.advance::<JobMachine>(&id, job::JobEvent::Claim, None)?;
        tx.execute("UPDATE jobs SET lease_until=?, lease_owner='dead' WHERE id=?", rusqlite::params![tx.now + HOUR, id])?;
        base::set_setting(tx, "door", &json!(true))?;
        Ok(id)
    }).unwrap();
    drop(k);
    let k = testkit::open(home, clock, vec![Box::new(Demo(n))]);
    k.start().await.unwrap();
    eventually("resumed", || k.db().read(|c| job::get(c, &id)).unwrap().state == JobState::Done).await;
    assert_eq!(k.db().read(|c| external::get(c, "rct_1")).unwrap().state, ReceiptState::Uncertain);
}

#[tokio::test(flavor = "multi_thread")]
async fn subscribers_and_audit_see_every_change() {
    let (k, n) = demo().await;
    let o = owner(&k);
    let w = o.call("workspaces.create", json!({"name": "Shop", "kind": "business"})).await.unwrap();
    eventually("subscriber", || n.seen.load(SeqCst) == 1).await;
    let id = w["id"].as_str().unwrap();
    o.call("workspaces.archive", json!({"id": id})).await.unwrap();
    assert_eq!(o.call("workspaces.archive", json!({"id": id})).await.unwrap_err().code, Code::NotAllowedNow);
    let h = o.call("activity.states", json!({"id": id})).await.unwrap();
    assert_eq!(h[0]["to"], "archived");
    let e = o.call("workspaces.create", json!({"name": "x", "kind": "shop"})).await.unwrap_err();
    assert_eq!(
        (e.code, e.data.unwrap()["field"].as_str().unwrap().to_string()),
        (Code::InvalidInput, "kind".into())
    );
    let hits = o.call("tools.search", json!({"query": "send a message"})).await.unwrap();
    assert_eq!(hits[0]["name"], "demo.send");
    let b = o.call("system.backup", json!({})).await.unwrap();
    assert!(b["bytes"].as_u64().unwrap() > 1000);
}

#[test]
fn changed_migrations_stop_startup() {
    let home = testkit::temp_home();
    let db = Db::open(&home.root().join("a.sqlite"), Clock::System).unwrap();
    let m = |sql| [Migration { module: "t", version: 1, sql }];
    assert_eq!(db.migrate(&m("CREATE TABLE a(x)")).unwrap(), 1);
    assert_eq!(db.migrate(&m("CREATE TABLE a(x)")).unwrap(), 0);
    assert!(db.migrate(&m("CREATE TABLE a(x, y)")).is_err());
}

#[test]
fn contracts_are_generated_for_every_operation() {
    let mut s = Setup::default();
    Demo(Arc::default()).register(&mut s);
    s.ops.add(
        Op::write("demo.review", "Review once").fixed_approval(),
        |_: Ctx, _: Mail| async move { Ok(DONE) },
    );
    let ts = s.ops.typescript();
    let fixed = ts.split_once("export const fixedApprovalTools:").unwrap().1.split_once("]);").unwrap().0;
    assert!(fixed.contains("\"demo.review\"") && !fixed.contains("\"demo.send\""));
    assert!(ts.contains("\"demo.send\": { input: Mail; output: Receipt };"), "{ts}");
    assert!(ts.contains("export type ReceiptState ="), "{ts}");
}
