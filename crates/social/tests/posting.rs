//! A month is one yes that shows every post; each post is posted once, exactly as said yes to; a
//! change takes that post's yes back and says so; nothing whose outcome is unknown is posted again.

mod common;

use common::*;
use serde_json::{Value, json};

fn post(w: &World, file: Option<&str>, text: &str, at: i64) -> Value {
    let mut v = json!({ "channel": "facebook_page", "connection_id": w.page, "text": text, "due_at": at });
    if let Some(f) = file {
        v["file_id"] = json!(f);
        v["alt_text"] = json!("A bright flat with a balcony");
    }
    v
}

async fn schedule(w: &World, v: Value) -> Value {
    w.owner.call("social.schedule", v).await.unwrap()
}

fn seen(posts: &[&Value]) -> Value {
    json!(
        posts
            .iter()
            .map(|p| (p["id"].as_str().unwrap().to_string(), p["seen"].clone()))
            .collect::<serde_json::Map<_, _>>()
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn a_month_is_one_yes_and_each_post_goes_once() {
    let w = world(chausar_kernel::Autonomy::Prepare).await;
    let pic = picture(&w.owner, "Posts/flat.png", b"\x89PNG not really a picture, but bytes").await;
    let now = w.k.now();
    let a =
        schedule(&w, post(&w, Some(&pic), "Open house on Saturday. Made with AI? No.", now + 2 * HOUR)).await;
    let b = schedule(&w, post(&w, None, "New listing on Link Road", now + 5 * HOUR)).await;
    assert_eq!(a["state"], "draft");
    assert_eq!(a["platform"], "Facebook Page");
    // Nothing goes before the yes, however long we wait.
    w.k.clock().advance(10 * HOUR);
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(w.meta.up().is_empty(), "no yes, no post");

    // The question shows every post in full.
    let ids = json!([a["id"], b["id"]]);
    let out =
        w.owner.call("social.approve", json!({ "post_ids": ids, "seen": seen(&[&a, &b]) })).await.unwrap();
    assert_eq!(out.as_array().unwrap().len(), 2);
    advance_until(&w.k, "both posted", || w.meta.up().len() == 2).await;
    // Once each, with the file's bytes and the description as said yes to.
    let up = w.meta.up();
    let photo = up.iter().find(|p| p["kind"] == "photo").unwrap();
    assert_eq!(photo["alt"], "A bright flat with a balcony");
    assert_eq!(
        photo["sha256"],
        hex::encode(<sha2::Sha256 as sha2::Digest>::digest(b"\x89PNG not really a picture, but bytes"))
    );
    assert_eq!(up.iter().filter(|p| p["kind"] == "feed").count(), 1);
    for _ in 0..30 {
        w.k.clock().advance(60_000);
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(w.meta.up().len(), 2, "nothing is posted twice");
    for id in [&a["id"], &b["id"]] {
        let p = state_of(&w.owner, id.as_str().unwrap()).await;
        assert_eq!(p["state"], "posted", "{p}");
        assert!(p["link"].as_str().unwrap().starts_with("https://"), "{p}");
        assert_eq!(p["done_how"], "the platform accepted it");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_takes_that_posts_yes_back_and_says_so() {
    let w = world(chausar_kernel::Autonomy::Prepare).await;
    let pic = picture(&w.owner, "Posts/flat.png", b"original bytes").await;
    let now = w.k.now();
    let a = schedule(&w, post(&w, Some(&pic), "Open house on Saturday", now + 3 * HOUR)).await;
    let b = schedule(&w, post(&w, None, "Second post", now + 3 * HOUR)).await;
    let c = schedule(&w, post(&w, None, "Third post", now + 3 * HOUR)).await;
    let d = schedule(&w, post(&w, None, "Fourth post", now + 3 * HOUR)).await;
    w.owner
        .call(
            "social.approve",
            json!({ "post_ids": [a["id"], b["id"], c["id"], d["id"]], "seen": seen(&[&a, &b, &c, &d]) }),
        )
        .await
        .unwrap();
    // After the yes: the words of one, the time of another, the file's bytes under the third.
    let ch = w
        .owner
        .call("social.change", json!({ "id": b["id"], "text": "Second post, with another offer" }))
        .await
        .unwrap();
    assert_eq!(ch["state"], "needs_yes");
    assert!(ch["note"].as_str().unwrap().contains("the words"), "{ch}");
    let mv = w.owner.call("social.move", json!({ "id": c["id"], "due_at": now + 9 * HOUR })).await.unwrap();
    assert_eq!(mv["state"], "needs_yes");
    assert!(mv["note"].as_str().unwrap().contains("the time"), "{mv}");
    picture(&w.owner, "Posts/flat.png", b"someone swapped the picture").await;

    advance_until(&w.k, "the one that still holds", || {
        w.meta.up().iter().any(|p| p["text"] == "Fourth post")
    })
    .await;
    for _ in 0..30 {
        w.k.clock().advance(60_000);
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let texts: Vec<String> =
        w.meta.up().iter().filter_map(|p| p["text"].as_str().map(str::to_string)).collect();
    assert_eq!(texts, vec!["Fourth post".to_string()], "only the post nobody touched went: {texts:?}");
    let a2 = state_of(&w.owner, a["id"].as_str().unwrap()).await;
    assert_eq!(a2["state"], "needs_yes", "{a2}");
    assert!(a2["note"].as_str().unwrap().contains("flat.png was changed"), "{a2}");
    assert_eq!(state_of(&w.owner, d["id"].as_str().unwrap()).await["state"], "posted");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_post_that_may_have_gone_is_never_posted_again_by_itself() {
    let w = world(chausar_kernel::Autonomy::Prepare).await;
    w.meta.set(Mode::DropAnswer);
    let now = w.k.now();
    let a = schedule(&w, post(&w, None, "Diwali offer: 10 percent off", now + HOUR)).await;
    w.owner.call("social.approve", json!({ "post_ids": [a["id"]], "seen": seen(&[&a]) })).await.unwrap();
    let id = a["id"].as_str().unwrap().to_string();
    advance_until(&w.k, "unknown", || w.meta.up().len() == 1).await;
    let mut p = Value::Null;
    for _ in 0..100 {
        w.k.clock().advance(30_000);
        tokio::time::sleep(std::time::Duration::from_millis(60)).await;
        p = state_of(&w.owner, &id).await;
        if p["state"] == "unknown" {
            break;
        }
    }
    assert_eq!(p["state"], "unknown", "{p}");
    assert!(p["note"].as_str().unwrap().contains("will not be posted again by itself"), "{p}");
    w.meta.set(Mode::Normal);
    for _ in 0..40 {
        w.k.clock().advance(60_000);
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(w.meta.up().len(), 1, "waiting does not post it again");
    // Saying yes again is refused while the outcome is unknown.
    let e =
        w.owner.call("social.approve", json!({ "post_ids": [id], "seen": seen(&[&p]) })).await.unwrap_err();
    assert_eq!(e.code, chausar_kernel::Code::NotAllowedNow, "{e:?}");
    // Looking at the account finds it: it was up all along.
    let found = w.owner.call("social.look_up", json!({ "id": id })).await.unwrap();
    assert_eq!(found["found"], true);
    let p = state_of(&w.owner, &id).await;
    assert_eq!(p["state"], "posted");
    assert_eq!(p["done_how"], "found on the account");
    assert_eq!(w.meta.up().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn saying_it_is_not_up_does_not_repost_without_checking_the_receipt() {
    let w = world(chausar_kernel::Autonomy::Prepare).await;
    w.meta.set(Mode::Slow);
    let now = w.k.now();
    let a = schedule(&w, post(&w, None, "Slow one", now + HOUR)).await;
    let id = a["id"].as_str().unwrap().to_string();
    w.owner.call("social.approve", json!({ "post_ids": [a["id"]], "seen": seen(&[&a]) })).await.unwrap();
    advance_until(&w.k, "unknown", || w.meta.up().len() == 1).await;
    let mut p = Value::Null;
    for _ in 0..100 {
        w.k.clock().advance(30_000);
        tokio::time::sleep(std::time::Duration::from_millis(60)).await;
        p = state_of(&w.owner, &id).await;
        if p["state"] == "unknown" {
            break;
        }
    }
    assert_eq!(p["state"], "unknown", "{p}");
    // The person says it is not up. A new yes follows; the receipt is still uncertain, so the same
    // post is not sent again either.
    w.meta.set(Mode::Normal);
    let n = w.owner.call("social.not_posted", json!({ "id": id })).await.unwrap();
    assert_eq!(n["state"], "needs_yes");
    w.owner.call("social.approve", json!({ "post_ids": [id], "seen": seen(&[&n]) })).await.unwrap();
    for _ in 0..40 {
        w.k.clock().advance(60_000);
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    }
    assert_eq!(
        w.meta.up().len(),
        1,
        "the earlier attempt's receipt is still uncertain: nothing is sent again"
    );
    assert_eq!(state_of(&w.owner, &id).await["state"], "unknown");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_posts_nothing_and_says_so() {
    let w = world(chausar_kernel::Autonomy::Prepare).await;
    w.meta.set(Mode::Refuse);
    let now = w.k.now();
    let a = schedule(&w, post(&w, None, "Refused one", now + HOUR)).await;
    let id = a["id"].as_str().unwrap().to_string();
    w.owner.call("social.approve", json!({ "post_ids": [a["id"]], "seen": seen(&[&a]) })).await.unwrap();
    // Reach the due time once. Advancing the scheduler by a minute every
    // 40 ms during the request can expire a worker's lease before the reply.
    w.k.clock().advance(HOUR);
    let p = tokio::time::timeout(std::time::Duration::from_secs(15), async {
        loop {
            let current = state_of(&w.owner, &id).await;
            if !matches!(current["state"].as_str(), Some("ready" | "sending")) {
                return current;
            }
            tokio::time::sleep(std::time::Duration::from_millis(40)).await;
        }
    })
    .await
    .expect("the refusal must reach the post");
    assert_eq!(p["state"], "failed", "{p}");
    assert_eq!(p["note_code"], "refused", "{p}");
    let requests = w.meta.log.lock().unwrap();
    assert_eq!(requests.iter().filter(|line| line.starts_with("POST ")).count(), 1);
    drop(requests);
    assert!(p["note"].as_str().unwrap().starts_with("It was not posted"), "{p}");
    assert!(w.meta.up().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_person_says_yes_to_the_version_they_read() {
    let w = world(chausar_kernel::Autonomy::Prepare).await;
    let now = w.k.now();
    let a = schedule(&w, post(&w, None, "As read", now + HOUR)).await;
    let id = a["id"].as_str().unwrap().to_string();
    // No version named: refused, not guessed.
    let e = w.owner.call("social.approve", json!({ "post_ids": [id] })).await.unwrap_err();
    assert_eq!(e.code, chausar_kernel::Code::InvalidInput, "{e:?}");
    // Changed after reading: refused, and nothing is approved.
    w.owner.call("social.change", json!({ "id": id, "text": "As changed" })).await.unwrap();
    let e =
        w.owner.call("social.approve", json!({ "post_ids": [id], "seen": seen(&[&a]) })).await.unwrap_err();
    assert_eq!(e.code, chausar_kernel::Code::Conflict, "{e:?}");
    assert_eq!(state_of(&w.owner, &id).await["state"], "draft");
    w.k.clock().advance(3 * HOUR);
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(w.meta.up().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_rules_are_looked_at_again_at_the_moment_of_posting() {
    use chausar_social::post;
    let w = world(chausar_kernel::Autonomy::Prepare).await;
    let now = w.k.now();
    let a = schedule(&w, post(&w, None, "Open house", now + HOUR)).await;
    let id = a["id"].as_str().unwrap().to_string();
    w.owner.call("social.approve", json!({ "post_ids": [id], "seen": seen(&[&a]) })).await.unwrap();
    // Somebody makes it an advert straight in the table and even fixes the fingerprint: the words
    // still do not say so, and that is looked at once more before it goes.
    let ws = a["workspace_id"].as_str().unwrap().to_string();
    w.k.db()
        .write(|tx| {
            tx.execute("UPDATE social_posts SET ad=1 WHERE id=?", [&id])?;
            let p = post::get(tx, &ws, &id)?;
            tx.execute("UPDATE social_posts SET bound=? WHERE id=?", [post::fingerprint(&p), id.clone()])?;
            Ok(())
        })
        .unwrap();
    w.k.clock().advance(3 * HOUR);
    for _ in 0..40 {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        if state_of(&w.owner, &id).await["state"] != "ready" {
            break;
        }
    }
    assert!(w.meta.up().is_empty(), "an advert that does not say so is not posted");
    let p = state_of(&w.owner, &id).await;
    assert_eq!(p["state"], "failed", "{p}");
    assert!(p["note"].as_str().unwrap().contains("advert"), "{p}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_copy_that_arrives_posts_nothing() {
    use chausar_kernel::Module;
    let w = world(chausar_kernel::Autonomy::Prepare).await;
    let now = w.k.now();
    let a = schedule(&w, post(&w, None, "From the other engine", now + HOUR)).await;
    let b = schedule(&w, post(&w, None, "Kept by the owner", now + HOUR)).await;
    w.owner
        .call("social.approve", json!({ "post_ids": [a["id"], b["id"]], "seen": seen(&[&a, &b]) }))
        .await
        .unwrap();
    let ws = a["workspace_id"].as_str().unwrap().to_string();
    let keep = chausar_kernel::hold::Keep {
        all: false,
        ids: vec![format!("social:post:{}", b["id"].as_str().unwrap())],
    };
    let listed = w.k.db().read(|c| chausar_social::Social.waking(c, &ws)).unwrap().unwrap();
    assert_eq!(listed.len(), 2, "both are listed for the owner to see");
    w.k.db().write(|tx| chausar_social::Social.wake(tx, &ws, &keep)).unwrap();
    let a2 = state_of(&w.owner, a["id"].as_str().unwrap()).await;
    assert_eq!(a2["state"], "needs_yes", "{a2}");
    assert!(a2["note"].as_str().unwrap().contains("another engine"), "{a2}");
    advance_until(&w.k, "the kept one", || w.meta.up().len() == 1).await;
    for _ in 0..20 {
        w.k.clock().advance(60_000);
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let up = w.meta.up();
    assert_eq!(up.len(), 1, "{up:?}");
    assert_eq!(up[0]["text"], "Kept by the owner");
}
