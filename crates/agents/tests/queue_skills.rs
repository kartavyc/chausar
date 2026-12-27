//! A skill picked for one message is not permission to use a different procedure.
mod common;
use chausar_kernel::{Actor, Code};
use chausar_providers::testkit::Scripted;
use common::*;
use serde_json::{Value, json};

async fn save(d: &Desk, name: &str, body: &str) -> Value {
    d.ok("skills.save", json!({"name":name,"description":"Summarise","body":body})).await
}
#[tokio::test(flavor = "multi_thread")]
async fn explicit_requests_must_match_the_ordered_skills_and_each_recipient() {
    let d = Desk::new(Scripted::echo()).await;
    let a = save(&d, "recap", "Read notes.").await;
    let b = save(&d, "summary", "Draft a summary.").await;
    let allowed = d.agent("Reva").await;
    let denied = d.agent("Nav").await;
    d.ok("agents.update", json!({"id":denied,"skills":["@none"]})).await;
    let chat = id(&d.ok("conversations.create", json!({"agent_ids":[allowed,denied]})).await);
    let base = json!({"conversation_id":chat,"to":[allowed],"text":"Monday","skills":[a["id"],b["id"]],"expect_skills":[a["current"]["id"],b["current"]["id"]]});
    for bad in [
        json!({"expect_skills":[]}),
        json!({"expect_skills":[a["current"]["id"]]}),
        json!({"expect_skills":[b["current"]["id"],a["current"]["id"]]}),
        json!({"skills":[a["id"],a["id"]],"expect_skills":[a["current"]["id"],a["current"]["id"]]}),
        json!({"skills":["recap",b["id"]]}),
        json!({"to":[allowed,denied]}),
        json!({"to":[denied]}),
    ] {
        let mut i = base.clone();
        i.as_object_mut().unwrap().extend(bad.as_object().unwrap().clone());
        assert_eq!(d.call("messages.send", i).await.unwrap_err().code, Code::Conflict);
    }
    assert_eq!(d.ok("messages.list", json!({"conversation_id":chat})).await, json!([]));
    let sent = d.ok("messages.send", base).await;
    d.turns(1).await;
    assert!(d.heard().contains("use the skill recap"));
    assert!(d.heard().contains("use the skill summary"));
    let caller = d.k.ctx(
        Actor::Agent { agent_id: allowed.clone(), run_id: text(&sent, "run_id") },
        d.owner().workspace().ok(),
    );
    save(&d, "recap", "New unrelated instructions.").await;
    assert_eq!(caller.call("skills.read", json!({"name":"recap"})).await.unwrap_err().code, Code::Conflict);
    assert_eq!(caller.call("skills.get", json!({"id":a["id"]})).await.unwrap_err().code, Code::Conflict);
    assert!(
        !caller
            .call("skills.list", json!({}))
            .await
            .unwrap()
            .to_string()
            .contains("New unrelated instructions.")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn changed_skills_and_lost_permission_do_not_block_the_following_request() {
    let d = Desk::new(Scripted::echo()).await;
    let a = save(&d, "recap", "Read notes.").await;
    let b = save(&d, "summary", "Draft a summary.").await;
    let agent = id(&d.lead().await);
    let chat = d.chat().await;
    let info = json!({"conversation_id":chat});
    d.ok("conversations.pause", json!({"id":chat})).await;
    let first=d.ok("messages.send",json!({"conversation_id":chat,"text":"Monday","skills":[a["id"]],"expect_skills":[a["current"]["id"]]})).await;
    // Older callers omit expectations. Capture the active revision at send time.
    let next =
        d.ok("messages.send", json!({"conversation_id":chat,"text":"Tuesday","skills":[b["id"]]})).await;
    d.say(&chat, "Plain request").await;
    d.ok("agents.update", json!({"id":agent,"skills":[a["id"]]})).await;
    save(&d, "recap", "Updated.").await;
    d.ok("conversations.resume", json!({"id":chat})).await;
    d.turns(1).await;
    assert!(d.heard().contains("Plain request"));
    assert!(!d.heard().contains("wants you to use"));
    let waiting = d.ok("messages.queue", info).await;
    assert_eq!(waiting.as_array().unwrap().len(), 2);
    for (i, key) in [first, next].iter().enumerate() {
        assert_eq!(waiting[i]["state"], "after_stop");
        assert_eq!(waiting[i]["reason"], "skill_unavailable");
        assert_eq!(waiting[i]["id"], key["message_id"]);
        assert_eq!(
            d.call("messages.queue_continue", json!({"id":key["message_id"]})).await.unwrap_err().code,
            Code::Conflict
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn legacy_queued_skill_arrays_still_deliver_to_an_authorised_agent() {
    let d = Desk::new(Scripted::echo()).await;
    let skill = save(&d, "recap", "Review the notes.").await;
    let chat = d.chat().await;
    d.ok("conversations.pause", json!({"id":chat})).await;
    let m = d.say(&chat, "Summarise").await;
    // Before revision checks, this column was always an array of skill ids.
    d.k.db()
        .write(|tx| {
            tx.execute(
                "UPDATE queued_messages SET skills=? WHERE id=?",
                [json!([skill["id"]]).to_string(), text(&m, "message_id")],
            )?;
            Ok(())
        })
        .unwrap();
    d.ok("conversations.resume", json!({"id":chat})).await;
    d.turns(1).await;
    assert!(d.heard().contains("use the skill recap"));
    assert_eq!(d.ok("messages.queue", json!({"conversation_id":chat})).await, json!([]));
}
