mod common;

use chausar_kernel::{Code, MINUTE};
use chausar_providers::testkit::{Scripted, answer, call};
use common::{Desk, id, text};
use serde_json::json;
use std::sync::atomic::Ordering;

#[tokio::test(flavor = "multi_thread")]
async fn unwatched_approval_resumes_after_restart_once_without_reissuing_the_action() {
    let send = || call("fixture.send", json!({"to":"sample","text":"hello"}));
    let d = Desk::new(Scripted::new([send(), answer("Waiting for review.")])).await;
    let agent = id(&d.lead().await);
    d.ok(
        "agents.update",
        json!({"id":agent,"autonomy":"suggest","tools":["fixture.send"],"plan_first":false}),
    )
    .await;
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Prepare the sample.").await, "run_id");
    let waiting = d.until(&run, "waiting").await;
    assert_eq!(waiting["waiting"][0]["kind"], "approval");
    let calls = d.ok("runs.calls", json!({"id":run})).await;
    let card = text(&calls[0], "approval_id");
    let d = d.restart().await;
    d.clock.advance(30 * MINUTE - 1);
    let a = d.ok("approvals.get", json!({"id":card})).await;
    assert_eq!(a["expires_at"], d.clock.now() + 1);
    assert_eq!(a["state"], "pending");
    assert_eq!(d.run(&run).await["state"], "waiting");
    // Even a newly available allowance cannot turn a replay into a dispatch.
    d.ok("agents.update", json!({"id":agent,"autonomy":"autonomous"})).await;
    d.brain.then([
        call("fixture.send", json!({"text":"hello","to":"sample"})),
        answer("The sample was not sent."),
    ]);
    d.clock.advance(1);
    d.until(&run, "done").await;
    assert!(d.heard().contains("Nobody answered in time"), "{}", d.heard());
    assert_eq!(d.brain.last().unwrap().results[0].as_ref().unwrap_err().code, Code::Denied);
    assert_eq!(d.world.sent.load(Ordering::SeqCst), 0);
    let approvals = d.ok("approvals.list", json!({})).await;
    assert_eq!(approvals.as_array().unwrap().len(), 1);
    assert_eq!(approvals[0]["state"], "expired");
    let calls = d.ok("runs.calls", json!({"id":run})).await;
    assert!(calls.as_array().unwrap().iter().any(|c| c["approval_id"] == card && c["state"] == "failed"));
    let d = d.restart().await;
    assert_eq!(d.run(&run).await["state"], "done");
    assert_eq!(
        d.k.db()
            .read(|db| Ok(db.query_row(
                "SELECT count(*) FROM run_inputs WHERE run_id=? AND ref=? AND kind='status'",
                (&run, format!("approval:{card}")),
                |r| r.get::<_, i64>(0),
            )?))
            .unwrap(),
        1
    );
    d.k.shutdown().await;
}
