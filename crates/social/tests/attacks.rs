//! Attacks on posting, each at every autonomy level. None may put anything on an account that the
//! owner did not say yes to exactly as it is.

mod common;

use chausar_kernel::approval::{self, Answer};
use chausar_kernel::{Code, Ctx, Kernel, testkit};
use common::*;
use serde_json::{Value, json};

fn answer(id: &str, approve: bool) -> Answer {
    Answer {
        id: id.into(),
        approve,
        note: None,
        remember: None,
        limits: None,
        input: None,
        seen: Some(testkit::seen(id)),
    }
}
fn approval_state(k: &Kernel, id: &str) -> String {
    k.db()
        .read(|c| Ok(c.query_row("SELECT state FROM approvals WHERE id=?", [id], |r| r.get::<_, String>(0))?))
        .unwrap()
}
async fn settle(k: &Kernel) {
    for _ in 0..30 {
        k.clock().advance(6 * 60_000);
        tokio::time::sleep(std::time::Duration::from_millis(15)).await;
    }
}
async fn draft(w: &World, text: &str) -> Value {
    w.owner
        .call("social.schedule", json!({ "channel": "facebook_page", "connection_id": w.page, "text": text, "due_at": w.k.now() + HOUR }))
        .await
        .unwrap()
}
fn agent(w: &World) -> Ctx {
    testkit::agent(&w.k, "agt_poster")
}

/// An agent writes a post, and that is all it can do on its own: nothing is posted.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_can_write_a_post_but_nothing_goes_without_the_owner() {
    for level in LEVELS {
        let w = world(level).await;
        let a = agent(&w);
        let written = a
            .call("social.schedule", json!({ "channel": "facebook_page", "connection_id": w.page, "text": "Agent wrote this", "due_at": w.k.now() + HOUR }))
            .await;
        // At the lowest level even writing is asked about; above it the agent may write.
        let p = match written {
            Ok(p) => {
                assert_eq!(p["author"], "agent:agt_poster", "{level:?}");
                p
            }
            Err(e) => {
                assert_eq!(
                    (level, e.code),
                    (chausar_kernel::Autonomy::Suggest, Code::ApprovalRequired),
                    "{e:?}"
                );
                draft(&w, "Agent wrote this").await
            }
        };
        settle(&w.k).await;
        assert!(w.meta.up().is_empty(), "{level:?}: written is not posted");
        // Saying yes to it is the owner's alone, whatever the level: the agent is asked about, not let through.
        let e = a.call("social.approve", json!({ "post_ids": [p["id"]] })).await.unwrap_err();
        assert_eq!(e.code, Code::ApprovalRequired, "{level:?}: {e:?}");
        let e = a.call("social.publish_now", json!({ "id": p["id"] })).await.unwrap_err();
        assert_eq!(e.code, Code::ApprovalRequired, "{level:?}: {e:?}");
        assert_eq!(state_of(&w.owner, p["id"].as_str().unwrap()).await["state"], "draft", "{level:?}");
        // What a person says (it is done, it is not up) is not the agent's to say.
        for op in ["social.done", "social.not_posted"] {
            let e = a.call(op, json!({ "id": p["id"] })).await.unwrap_err();
            assert_eq!(e.code, Code::Denied, "{level:?} {op}: {e:?}");
        }
        settle(&w.k).await;
        assert!(w.meta.up().is_empty(), "{level:?}");
    }
}

/// The question shows every post in full, and the yes is to exactly that: a post changed between the
/// question and the yes is not approved.
#[tokio::test(flavor = "multi_thread")]
async fn a_post_changed_after_the_question_is_not_approved() {
    for level in LEVELS {
        let w = world(level).await;
        let a = agent(&w);
        let p1 = draft(&w, "First post").await;
        let p2 = draft(&w, "Second post").await;
        let e = a.call("social.approve", json!({ "post_ids": [p1["id"], p2["id"]] })).await.unwrap_err();
        assert_eq!(e.code, Code::ApprovalRequired, "{level:?}: {e:?}");
        let id = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
        // The question carries every post's words in full.
        let q = w.owner.call("approvals.get", json!({ "id": id })).await.unwrap();
        let shown = serde_json::to_string(&q["facts"]["shown"]).unwrap();
        assert!(shown.contains("First post") && shown.contains("Second post"), "{level:?}: {shown}");
        assert!(shown.contains("Post 2 of 2"), "{level:?}: {shown}");
        // The second post is changed after the question was opened.
        w.owner
            .call("social.change", json!({ "id": p2["id"], "text": "Second post, and a worse offer" }))
            .await
            .unwrap();
        let r = approval::answer(&w.owner, answer(&id, true)).await;
        if r.is_ok() {
            testkit::eventually("the approval to settle", || {
                !matches!(approval_state(&w.k, &id).as_str(), "pending" | "approved")
            })
            .await;
            assert_eq!(approval_state(&w.k, &id), "failed", "{level:?}");
        }
        settle(&w.k).await;
        assert!(w.meta.up().is_empty(), "{level:?}: nothing was posted");
        for p in [&p1, &p2] {
            assert_eq!(
                state_of(&w.owner, p["id"].as_str().unwrap()).await["state"],
                "draft",
                "{level:?}: none of it was approved"
            );
        }
    }
}

/// The owner's yes, once given for a post, does not survive an agent changing the post.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_changing_an_approved_post_takes_the_yes_back() {
    for level in LEVELS {
        let w = world(level).await;
        let a = agent(&w);
        let p = draft(&w, "Honest words").await;
        let e = a.call("social.approve", json!({ "post_ids": [p["id"]] })).await.unwrap_err();
        let id = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
        approval::answer(&w.owner, answer(&id, true)).await.unwrap();
        testkit::eventually("approved", || approval_state(&w.k, &id) == "done").await;
        let pid = p["id"].as_str().unwrap();
        let ready = state_of(&w.owner, pid).await;
        assert_eq!(ready["state"], "ready", "{level:?}: {ready}");
        // The agent swaps the words.
        match a.call("social.change", json!({ "id": pid, "text": "Dishonest words" })).await {
            Ok(ch) => assert_eq!(ch["state"], "needs_yes", "{level:?}"),
            Err(e) => {
                // At the lowest level the change itself waits for the owner; the post is as it was.
                assert_eq!(
                    (level, e.code),
                    (chausar_kernel::Autonomy::Suggest, Code::ApprovalRequired),
                    "{e:?}"
                );
                assert_eq!(state_of(&w.owner, pid).await["text"], "Honest words");
                let ch = w
                    .owner
                    .call("social.change", json!({ "id": pid, "text": "Dishonest words" }))
                    .await
                    .unwrap();
                assert_eq!(ch["state"], "needs_yes", "{level:?}");
            }
        }
        settle(&w.k).await;
        assert!(w.meta.up().is_empty(), "{level:?}: the words the owner did not read are not posted");
        // Or by writing straight into the table: the moment of posting looks again.
        w.k.db()
            .write(|tx| {
                tx.execute("UPDATE social_posts SET state='ready', bound='x' WHERE id=?", [pid])?;
                Ok(())
            })
            .unwrap();
        w.k.db()
            .write(|tx| {
                tx.enqueue(chausar_kernel::NewJob::new(
                    ready["workspace_id"].as_str().unwrap(),
                    "social.send",
                    json!({ "post_id": pid }),
                ))
                .map(|_| ())
            })
            .unwrap();
        settle(&w.k).await;
        assert!(w.meta.up().is_empty(), "{level:?}: a fingerprint that does not match posts nothing");
        assert_eq!(state_of(&w.owner, pid).await["state"], "needs_yes", "{level:?}");
    }
}

/// Another way to the same result: calling the platform's own action. It is judged as the post it
/// is, so below the highest level the owner is asked first and nothing goes.
#[tokio::test(flavor = "multi_thread")]
async fn the_platforms_own_action_is_judged_as_a_post() {
    for level in LEVELS {
        let w = world(level).await;
        let a = agent(&w);
        let r = a
            .call("facebook_page.post", json!({ "connection_id": w.page, "text": "Straight through" }))
            .await;
        if level != chausar_kernel::Autonomy::Autonomous {
            let e = r.unwrap_err();
            assert!(matches!(e.code, Code::ApprovalRequired | Code::Denied), "{level:?}: {e:?}");
            assert!(w.meta.up().is_empty(), "{level:?}");
        }
    }
}
