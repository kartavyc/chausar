//! A review is specific to the owner, workspace, card and deadline on screen.
use chausar_kernel::approval::{self, Approval, ApprovalState};
use chausar_kernel::testkit::{self, START, agent, eventually, owner};
use chausar_kernel::{Actor, Clock, Code, Ctx, DAY, Empty, Error, Kernel, MINUTE, Module, Op, Role, Setup};
use serde_json::{Value, json};

struct Fixture;
impl Module for Fixture {
    fn name(&self) -> &'static str {
        "expiry_fixture"
    }
    fn register(&self, s: &mut Setup) {
        s.ops.add(
            Op::write("fixture.change", "Make a sample change").owners_yes("Needs review."),
            |_: Ctx, _: Empty| async { Ok::<_, Error>(true) },
        );
    }
}

fn read(k: &Kernel, id: &str) -> Approval {
    k.db().read(|db| approval::get(db, id)).unwrap()
}

async fn request(c: Ctx) -> Approval {
    let error = c.call("fixture.change", json!({})).await.unwrap_err();
    assert_eq!(error.code, Code::ApprovalRequired);
    read(&c.k, error.data.unwrap()["approval_id"].as_str().unwrap())
}

fn viewing(a: &Approval) -> Value {
    json!({"id":a.id, "seen":a.facts.bound, "expires_at":a.expires_at})
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_current_owner_review_renews_and_the_old_job_checks_the_saved_deadline() {
    let clock = Clock::manual(START);
    let k = testkit::open(testkit::temp_home(), clock.clone(), vec![Box::new(Fixture)]);
    let a = request(agent(&k, "sample").with_tool_call("first")).await;
    assert_eq!(a.expires_at, START + 30 * MINUTE);
    clock.advance(29 * MINUTE);
    let input = viewing(&a);
    for stale in [
        agent(&k, "sample"),
        k.ctx(Actor::Person { device_id: "sample".into(), role: Role::Member }, Some(&a.workspace_id)),
        owner(&k).with_device(Some("revoked"), true),
        owner(&k).with_local_script(),
    ] {
        assert_eq!(stale.call("approvals.watch", input.clone()).await.unwrap_err().code, Code::Denied);
    }
    let away = k.ctx(Actor::Owner, Some("other"));
    assert_eq!(away.call("approvals.watch", input.clone()).await.unwrap_err().code, Code::NotFound);
    let mut wrong = input.clone();
    wrong["seen"] = json!("old-version");
    assert_eq!(owner(&k).call("approvals.watch", wrong).await.unwrap(), false);
    assert_eq!(read(&k, &a.id).expires_at, a.expires_at);
    assert_eq!(owner(&k).call("approvals.watch", input.clone()).await.unwrap(), true);
    let next = read(&k, &a.id);
    assert_eq!(next.expires_at, START + 59 * MINUTE);
    clock.advance(MINUTE);
    assert_eq!(owner(&k).call("approvals.watch", input).await.unwrap(), false);
    k.start().await.unwrap();
    eventually("the original timer reschedules itself", || {
        k.db()
            .read(|db| {
                let sql =
                    "SELECT 1 FROM jobs WHERE kind='kernel.approval_expiry' AND state='queued' AND run_at=?";
                Ok(db.prepare(sql)?.exists([next.expires_at])?)
            })
            .unwrap()
    })
    .await;
    assert_eq!(read(&k, &a.id).state, ApprovalState::Pending);
    clock.advance(29 * MINUTE);
    eventually("no further presence", || read(&k, &a.id).state == ApprovalState::Expired).await;
    assert_eq!(owner(&k).call("approvals.watch", viewing(&next)).await.unwrap(), false);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn late_presence_and_a_late_yes_cannot_beat_the_clock_even_without_a_worker() {
    let clock = Clock::manual(START);
    let k = testkit::open(testkit::temp_home(), clock.clone(), vec![Box::new(Fixture)]);
    let durable = request(agent(&k, "detached")).await;
    let a = request(agent(&k, "sample").with_tool_call("first")).await;
    let b = request(agent(&k, "second").with_tool_call("other")).await;
    clock.advance(30 * MINUTE);
    assert_eq!(owner(&k).call("approvals.watch", viewing(&durable)).await.unwrap(), false);
    assert_eq!(read(&k, &durable.id).expires_at, START + 7 * DAY);
    assert_eq!(owner(&k).call("approvals.watch", viewing(&a)).await.unwrap(), false);
    let yes = json!({"id":b.id,"seen":b.facts.bound,"approve":true});
    assert_eq!(owner(&k).call("approvals.answer", yes).await.unwrap_err().code, Code::NotAllowedNow);
    for card in [a, b] {
        assert_eq!(read(&k, &card.id).state, ApprovalState::Expired);
    }
    let repeat = agent(&k, "sample").with_tool_call("again");
    assert_eq!(repeat.call("fixture.change", json!({})).await.unwrap_err().code, Code::Denied);
    assert_eq!(owner(&k).call("approvals.list", json!({})).await.unwrap().as_array().unwrap().len(), 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_watched_request_can_be_answered_after_the_first_timer_but_never_past_its_limit() {
    let clock = Clock::manual(START);
    let k = testkit::open(testkit::temp_home(), clock.clone(), vec![Box::new(Fixture)]);
    let limit = START + 40 * MINUTE;
    let a = request(agent(&k, "sample").with_approval_wait(Some(limit))).await;
    clock.advance(25 * MINUTE);
    assert_eq!(owner(&k).call("approvals.watch", viewing(&a)).await.unwrap(), true);
    let renewed = read(&k, &a.id);
    assert_eq!(renewed.expires_at, limit);
    clock.advance(10 * MINUTE);
    assert_eq!(owner(&k).call("approvals.watch", viewing(&renewed)).await.unwrap(), false);
    let yes = json!({"id":a.id,"seen":a.facts.bound,"approve":true});
    assert_eq!(owner(&k).call("approvals.answer", yes).await.unwrap()["state"], "approved");
    clock.advance(5 * MINUTE);
    k.start().await.unwrap();
    eventually("the recorded yes is still valid", || read(&k, &a.id).state == ApprovalState::Done).await;
    k.shutdown().await;
}

#[tokio::test]
async fn a_late_timer_cannot_keep_a_card_open_or_hide_it_from_expired_history() {
    let clock = Clock::manual(START);
    let k = testkit::open(testkit::temp_home(), clock.clone(), vec![Box::new(Fixture)]);
    let live = request(agent(&k, "detached")).await;
    let due = request(agent(&k, "sample").with_tool_call("first")).await;
    let c = owner(&k);
    let get = || c.call("approvals.get", json!({"id":due.id}));
    clock.advance(30 * MINUTE - 1);
    assert_eq!(get().await.unwrap()["state"], "pending");
    clock.advance(1);
    let view = get().await.unwrap();
    assert_eq!(view["state"], "expired");
    assert_eq!(view["updated_at"], due.expires_at);
    assert_eq!(c.call("approvals.list", json!({"state":"expired"})).await.unwrap(), json!([view]));
    let pending = c.call("approvals.list", json!({"state":"pending"})).await.unwrap();
    assert_eq!(pending.as_array().unwrap().len(), 1);
    assert_eq!(pending[0]["id"], live.id);
    assert!(c.call("approvals.list", json!({})).await.unwrap().as_array().unwrap().contains(&view));
    assert_eq!(read(&k, &due.id).state, ApprovalState::Pending);
    assert_eq!(
        c.call("approvals.answer", json!({"id":due.id,"approve":false})).await.unwrap_err().code,
        Code::NotAllowedNow
    );
    assert_eq!(read(&k, &due.id).state, ApprovalState::Expired);
}
