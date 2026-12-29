//! Concurrent employer claims through Careers and Outreach, with a local fake inbox.

mod common;

use chausar_kernel::{Actor, Code};
use common::{HOUR, Make, World, post::Post};
use serde_json::{Value, json};
use std::future::{Future, poll_fn};
use std::pin::Pin;
use std::task::Poll;

const TO: &str = "recruiter@orbitlabs.example";

async fn opportunity(w: &World, name: &str, phone: &str) -> String {
    let candidate = w.ready(name, phone).await;
    w.chosen(&candidate, "Orbit Labs").await
}

fn start(opportunity: &str, to: &str) -> Value {
    json!({"opportunity_id": opportunity, "email": to, "connection_id": "con_one", "emails": [
        {"subject": "Product Manager role", "text": "Hello, I would like to discuss the Product Manager role."}
    ]})
}

async fn poll_once<T>(mut call: Pin<&mut impl Future<Output = T>>) -> Poll<T> {
    poll_fn(|cx| Poll::Ready(call.as_mut().poll(cx))).await
}

#[tokio::test]
async fn only_one_candidate_claims_the_contact_in_each_workspace() {
    let post = Post::default();
    let mut w = Make { post: Some(post.clone()), ..Default::default() }.go().await;
    let first = opportunity(&w, "Asha Nair", "+447700900152").await;
    w.bind_mailbox(&first, "con_one");
    let second = opportunity(&w, "Nikhil Rao", "+447700900153").await;

    let other = w.ok("workspaces.create", json!({"name": "Another desk", "kind": "business"})).await;
    let other_ctx = w.k.ctx(Actor::Owner, other["id"].as_str());
    let original_ctx = std::mem::replace(&mut w.c, other_ctx.clone());
    let elsewhere = opportunity(&w, "Meera Paul", "+447700900154").await;
    w.bind_mailbox(&elsewhere, "con_elsewhere");
    w.c = original_ctx;

    // Outreach has committed the draft, but its account lookup to show the result hasn't returned.
    let release = post.hold_accounts_after(1);
    let mut first_call = Box::pin(w.c.call("careers.approach_start", start(&first, TO)));
    assert!(poll_once(first_call.as_mut()).await.is_pending());
    assert_eq!(w.one::<i64>("SELECT count(*) FROM outreach_sequences"), 1);
    assert_eq!(w.one::<i64>("SELECT count(*) FROM careers_outreach"), 0);

    let mut second_call =
        Box::pin(w.c.call("careers.approach_start", start(&second, " Recruiter@OrbitLabs.Example. ")));
    assert!(poll_once(second_call.as_mut()).await.is_pending());
    let mut other_input = start(&elsewhere, TO);
    other_input["connection_id"] = json!("con_elsewhere");
    let mut other_call = Box::pin(other_ctx.call("careers.approach_start", other_input));
    let Poll::Ready(other_sequence) = poll_once(other_call.as_mut()).await else {
        panic!("the other workspace should be able to prepare its own draft");
    };
    let other_sequence = other_sequence.unwrap();

    release.send(()).unwrap();
    let winner = first_call.await.unwrap();
    let lost = second_call.await.unwrap_err();
    assert_eq!(lost.code, Code::NotAllowedNow);
    assert_eq!(lost.data.unwrap()["block"], "claimed");
    assert_ne!(winner["id"], other_sequence["id"]);
    assert_eq!(w.one::<i64>("SELECT count(*) FROM careers_outreach WHERE ended_at IS NULL"), 2);
    assert_eq!(w.one::<i64>("SELECT count(*) FROM outreach_sequences"), 2, "no extra draft");
    assert!(post.left(TO).is_empty());

    // Older releases stored the supplied spelling, including the final dot.
    w.c.write(|tx| {
        tx.execute(
            "UPDATE careers_outreach SET recipient=recipient||'.' WHERE sequence_id=?1",
            [winner["id"].as_str().unwrap()],
        )?;
        Ok(())
    })
    .unwrap();
    for (role, reason) in [(&first, "already_contacted"), (&second, "claimed")] {
        for spelling in [TO, "recruiter+team@orbitlabs.example"] {
            let blocked = w.c.call("careers.approach_start", start(role, spelling)).await.unwrap_err();
            assert_eq!(blocked.data.unwrap()["block"], reason);
        }
    }
    assert_eq!(w.one::<i64>("SELECT count(*) FROM outreach_sequences"), 2);
    w.approve_email(&winner["id"], 1).await;
    w.later(HOUR).await;
    assert_eq!(post.left(TO).len(), 1);
    assert_eq!(w.one::<i64>("SELECT count(*) FROM careers_sends"), 1);
}

#[tokio::test]
async fn retry_recovers_a_draft_interrupted_after_outreach_created_it() {
    let post = Post::default();
    let w = Make { post: Some(post.clone()), ..Default::default() }.go().await;
    let id = opportunity(&w, "Asha Nair", "+447700900155").await;
    w.bind_mailbox(&id, "con_one");
    let input = start(&id, TO);

    let release = post.hold_accounts_after(1);
    let mut first = Box::pin(w.c.call("careers.approach_start", input.clone()));
    assert!(poll_once(first.as_mut()).await.is_pending());
    let draft: String = w.one("SELECT id FROM outreach_sequences");
    assert_eq!(w.one::<i64>("SELECT count(*) FROM careers_outreach"), 0);
    drop(first);
    assert!(release.send(()).is_err());

    let recovered = w.ok("careers.approach_start", input).await;
    assert_eq!(recovered["id"], draft);
    assert_eq!(recovered["existing"], true);
    assert_eq!(w.one::<i64>("SELECT count(*) FROM outreach_sequences"), 1);
    assert_eq!(w.one::<String>("SELECT sequence_id FROM careers_outreach"), draft);
    assert!(post.left(TO).is_empty());
}

#[tokio::test]
async fn only_a_fully_stopped_draft_without_an_attempt_can_be_replaced() {
    let post = Post::default();
    let w = Make { post: Some(post.clone()), ..Default::default() }.go().await;
    let role = opportunity(&w, "Asha Nair", "+447700900156").await;
    w.bind_mailbox(&role, "con_one");
    let original = w.ok("careers.approach_start", start(&role, TO)).await;
    let id = original["id"].as_str().unwrap();

    // A Careers stop request can be recorded while Outreach has yet to carry it out.
    w.c.write(|tx| {
        tx.execute(
            "UPDATE careers_outreach SET ended_at=?1 WHERE sequence_id=?2",
            chausar_kernel::rusqlite::params![tx.now, id],
        )?;
        Ok(())
    })
    .unwrap();
    let blocked = w.no("careers.approach_start", start(&role, "recruiter+team@orbitlabs.example")).await;
    assert_eq!(blocked.data.unwrap()["block"], "already_contacted");

    assert_eq!(w.ok("outreach.stop", json!({"id": id})).await["steps"][0]["state"], "cancelled");
    let replacement = w.ok("careers.approach_start", start(&role, " Recruiter@OrbitLabs.Example. ")).await;
    assert_ne!(original["id"], replacement["id"]);
    assert_eq!(replacement["steps"][0]["state"], "draft");
    assert!(post.left(TO).is_empty());

    // Stop allows a message already in flight to settle. An ambiguous send remains disqualifying.
    let id = replacement["id"].as_str().unwrap();
    let step = replacement["steps"][0]["id"].as_str().unwrap();
    w.c.write(|tx| {
        tx.execute(
            "UPDATE outreach_steps SET state='sending', sending_at=?1 WHERE id=?2",
            chausar_kernel::rusqlite::params![tx.now, step],
        )?;
        Ok(())
    })
    .unwrap();
    assert_eq!(w.ok("outreach.stop", json!({"id": id})).await["steps"][0]["state"], "sending");
    let blocked = w.no("careers.approach_start", start(&role, TO)).await;
    assert_eq!(blocked.data.unwrap()["block"], "already_contacted");
    // Even after a person settles an uncertain send as unsent, it was already attempted.
    w.c.write(|tx| {
        tx.execute("UPDATE outreach_steps SET state='uncertain' WHERE id=?", [step])?;
        Ok(())
    })
    .unwrap();
    let blocked = w.no("careers.approach_start", start(&role, TO)).await;
    assert_eq!(blocked.data.unwrap()["block"], "already_contacted");
    w.ok("outreach.settle", json!({"id": id, "step": step, "sent": false})).await;
    let blocked = w.no("careers.approach_start", start(&role, TO)).await;
    assert_eq!(blocked.data.unwrap()["block"], "already_contacted");
}

#[tokio::test]
async fn leaving_out_the_only_draft_allows_a_replacement() {
    let post = Post::default();
    let w = Make { post: Some(post.clone()), ..Default::default() }.go().await;
    let role = opportunity(&w, "Asha Nair", "+447700900157").await;
    w.bind_mailbox(&role, "con_one");
    let input = start(&role, TO);
    let original = w.ok("careers.approach_start", input.clone()).await;

    let skipped = w.ok("outreach.skip", json!({"id": original["id"]})).await;
    assert_eq!(skipped["state"], "finished");
    assert_eq!(skipped["steps"][0]["state"], "skipped");

    let replacement = w.ok("careers.approach_start", input).await;
    assert_ne!(original["id"], replacement["id"]);
    assert_eq!(replacement["steps"][0]["state"], "draft");
    assert!(post.left(TO).is_empty());
}

#[tokio::test]
async fn leaving_out_a_follow_up_after_a_send_keeps_the_contact_claimed() {
    let post = Post::default();
    let w = Make { post: Some(post.clone()), ..Default::default() }.go().await;
    let role = opportunity(&w, "Asha Nair", "+447700900158").await;
    w.bind_mailbox(&role, "con_one");
    let mut input = start(&role, TO);
    input["emails"].as_array_mut().unwrap().push(json!({
        "subject": "Product Manager role", "text": "Hello, I am following up about the Product Manager role."
    }));
    let original = w.ok("careers.approach_start", input).await;
    w.approve_email(&original["id"], 1).await;
    w.later(HOUR).await;

    let skipped = w.ok("outreach.skip", json!({"id": original["id"], "step": "2"})).await;
    assert_eq!(skipped["state"], "finished");
    assert_eq!(skipped["steps"][0]["state"], "sent");
    assert_eq!(skipped["steps"][1]["state"], "skipped");
    let blocked = w.no("careers.approach_start", start(&role, TO)).await;
    assert_eq!(blocked.data.unwrap()["block"], "already_contacted");
    assert_eq!(post.left(TO).len(), 1);
}

#[tokio::test]
async fn leaving_out_an_ambiguous_send_settled_as_unsent_keeps_the_contact_claimed() {
    let post = Post::default();
    let w = Make { post: Some(post.clone()), ..Default::default() }.go().await;
    let role = opportunity(&w, "Asha Nair", "+447700900159").await;
    w.bind_mailbox(&role, "con_one");
    let original = w.ok("careers.approach_start", start(&role, TO)).await;
    let id = &original["id"];
    let step = &original["steps"][0]["id"];
    post.loses(true);
    w.approve_email(id, 1).await;
    w.later(HOUR).await;

    let uncertain = w.ok("outreach.get", json!({"id": id})).await;
    assert_eq!(uncertain["steps"][0]["state"], "uncertain");
    let blocked = w.no("careers.approach_start", start(&role, TO)).await;
    assert_eq!(blocked.data.unwrap()["block"], "already_contacted");

    // The fake mailbox has no matching outbox record. A direct decision must
    // fail closed. Then let the mailbox reconcile its own receipt and notify Outreach.
    let decision = w.no("outreach.settle", json!({"id": id, "step": step, "sent": false})).await;
    assert_eq!(decision.code, Code::Conflict);
    let receipt = uncertain["steps"][0]["receipt_id"].as_str().unwrap();
    let message = uncertain["steps"][0]["message_id"].as_str().unwrap();
    w.c.write(|tx| chausar_kernel::external::settle(tx, receipt, false, Some("checked Sent"))).unwrap();
    w.event("inbox_outbox", "state", message, json!({"from":"uncertain","to":"failed"})).await;
    let skipped = w.ok("outreach.skip", json!({"id": id, "step": step})).await;
    assert_eq!(skipped["state"], "finished");
    assert_eq!(skipped["steps"][0]["state"], "skipped");
    let blocked = w.no("careers.approach_start", start(&role, TO)).await;
    assert_eq!(blocked.data.unwrap()["block"], "already_contacted");
    assert_eq!(post.left(TO).len(), 1);
}
