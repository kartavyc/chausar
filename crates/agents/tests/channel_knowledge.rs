//! Local queue, permissions and disk-backed engine. No remote memory provider.
mod common;
use chausar_kernel::{Actor, Code, Ctx, Forget, Role, testkit};
use chausar_providers::testkit::{Scripted, answer};
use common::*;
use serde_json::{Value, json};

const READ: &str = "conversations.channel_memories";
const SAVE: &str = "conversations.save_channel_memory";
const FORGET: &str = "conversations.forget_channel_memory";

async fn room(d: &Desk) -> String {
    id(&d.ok("conversations.create", json!({"kind":"group","agent_ids":[d.lead().await["id"]]})).await)
}

async fn ask(d: &Desk, who: &Ctx, room: &str, words: &str) -> Value {
    let input = json!({"conversation_id":room,"text":words,"to":[d.lead().await["id"]]});
    let sent = who.call("messages.send", input).await.unwrap();
    d.until(&text(&sent, "run_id"), "done").await;
    d.ok("messages.get", json!({"id":sent["message_id"]})).await
}

async fn review(d: &Desk, room: &str) -> Value {
    d.ok(READ, json!({"id":room,"include_sources":true})).await
}

fn link(room: &str, review: &Value, source: &Value) -> Value {
    json!({"id":room,"revision":review["revision"],"text":"Glaze policy: Azure sample.",
        "source":{"message_id":source["id"],"updated_at":source["updated_at"]}})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_a_reviewed_version_survives_restart_and_matching_notes_beat_newer_ones() {
    let d = Desk::new(Scripted::replying(|_| vec![answer("Checked.")])).await;
    let chat = room(&d).await;
    let other = room(&d).await;
    let source = ask(&d, &d.owner(), &chat, "Use blue tiles for the showroom.").await;
    let preview = review(&d, &chat).await;
    assert_eq!(preview["sources"].as_array().unwrap().len(), 1);
    assert_eq!(preview["sources"][0]["text"], "Use blue tiles for the showroom.");
    assert_eq!(preview["sources"][0]["owner"], true);
    assert_eq!(preview["entries"], json!([]));
    assert!(d.ok(READ, json!({"id":chat})).await.get("sources").is_none());
    let mut note = d.ok(SAVE, link(&chat, &preview, &source)).await;
    let saved = note["entries"][0].clone();
    assert_eq!(saved["source"], preview["sources"][0]);
    let mut edit = link(&chat, &note, &source);
    edit["memory_id"] = saved["id"].clone();
    edit.as_object_mut().unwrap().remove("source");
    assert!(d.call(SAVE, edit).await.is_err());
    for index in 0..10 {
        note =
            d.ok(SAVE, json!({"id":chat,"revision":note["revision"],"text":format!("Shelf {index}")})).await;
    }
    let d = d.restart().await;
    assert_eq!(d.ok(READ, json!({"id":chat})).await, note);
    ask(&d, &d.owner(), &other, "Which glaze?").await;
    assert!(!d.heard().contains("Azure"));
    ask(&d, &d.owner(), &chat, "Which glaze?").await;
    let first = d.heard();
    assert!(first.contains("shared memory for this chat only\">\nGlaze policy: Azure sample."), "{first}");
    assert_eq!(first.matches("Shelf ").count(), 7);
    assert!(!first.contains("Shelf 0\n"));
    assert!(!first.contains(&id(&source)));
    let d = d.restart().await;
    ask(&d, &d.owner(), &chat, "Which glaze?").await;
    let facts = |s: &str| {
        s.lines()
            .filter(|l| l.starts_with("Shelf ") || l.contains("Azure"))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(facts(&d.heard()), facts(&first));

    let lead = id(&d.lead().await);
    let budget = |before, after| {
        json!({"agent_id":lead,"lengths":{
        "previous":{"note_chars":2000,"recall_chars":before},"limits":{"note_chars":2000,"recall_chars":after}}})
    };
    for (before, after) in [(4000, 0), (0, 4000)] {
        d.ok("memory.set_budget", budget(before, after)).await;
        ask(&d, &d.owner(), &chat, "Which glaze?").await;
        assert_eq!(d.heard().contains("Azure"), after > 0);
    }
    d.ok(
        "permissions.save",
        json!({"policy":{"title":"No recall","rule":"deny","scope":{"tools":["memory.search"]}}}),
    )
    .await;
    ask(&d, &d.owner(), &chat, "Which glaze?").await;
    assert!(!d.heard().contains("Azure"));
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_link_cannot_import_another_room_or_survive_an_edit_deletion_clear_or_erasure() {
    let d = Desk::new(Scripted::replying(|_| vec![answer("Checked.")])).await;
    let chat = room(&d).await;
    let private = d.chat().await;
    let sibling = room(&d).await;
    let discussion = id(&d.ok("conversations.discuss", json!({"channel_id":chat,"title":"Sample"})).await);
    for other in [private, sibling, discussion] {
        let source = ask(&d, &d.owner(), &other, "Personal details").await;
        let draft = link(&chat, &review(&d, &chat).await, &source);
        assert_eq!(d.call(SAVE, draft).await.unwrap_err().code, Code::Conflict);
    }
    let source = ask(&d, &d.owner(), &chat, "password=fictional").await;
    let check = review(&d, &chat).await;
    assert_eq!(check["sources"], json!([]));
    assert!(d.call(SAVE, link(&chat, &check, &source)).await.is_err());
    let response = d.ok("messages.list", json!({"conversation_id":chat})).await[0].clone();
    assert_eq!(response["sender"]["kind"], "agent");
    assert!(d.call(SAVE, link(&chat, &check, &response)).await.is_err());
    let source = ask(&d, &d.owner(), &chat, "Order samples").await;
    let draft = link(&chat, &review(&d, &chat).await, &source);
    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        let agent = id(&d.lead().await);
        d.ok("agents.update", json!({"id":agent,"autonomy":level})).await;
        let who = testkit::agent(&d.k, &agent);
        assert!(who.call(READ, json!({"id":chat,"include_sources":true})).await.is_err());
        assert!(who.call(SAVE, draft.clone()).await.is_err());
    }
    let saved = d.ok(SAVE, draft.clone()).await;
    let edited = d.ok("messages.edit", json!({"id":source["id"],"text":"Corrected"})).await;
    assert_eq!(review(&d, &chat).await["entries"], json!([]));
    assert!(d.call(SAVE, link(&chat, &review(&d, &chat).await, &source)).await.is_err());
    assert!(d.call(SAVE, link(&chat, &saved, &edited)).await.is_err());
    d.ok(SAVE, link(&chat, &review(&d, &chat).await, &edited)).await;
    d.ok("messages.remove", json!({"id":edited["id"]})).await;
    assert_eq!(review(&d, &chat).await["entries"], json!([]));
    assert!(d.call(SAVE, link(&chat, &review(&d, &chat).await, &edited)).await.is_err());
    ask(&d, &d.owner(), &chat, "Which glaze?").await;
    assert!(!d.heard().contains("Azure"));
    let source = ask(&d, &d.owner(), &chat, "Ask sample@example.test").await;
    d.ok(SAVE, link(&chat, &review(&d, &chat).await, &source)).await;
    let forget = Forget {
        workspace_id: testkit::first_workspace(&d.k),
        record_id: "per_fixture".into(),
        addresses: vec!["sample@example.test".into()],
        ..Default::default()
    };
    d.k.db().write(|tx| chausar_agents::forget::forget(tx, &forget)).unwrap();
    assert_eq!(review(&d, &chat).await["entries"], json!([]));
    let source = ask(&d, &d.owner(), &chat, "A fresh request").await;
    d.ok(SAVE, link(&chat, &review(&d, &chat).await, &source)).await;
    let clear = d.ok("conversations.clear_preview", json!({"id":chat})).await;
    d.ok("conversations.clear", json!({"id":chat,"revision":clear["revision"]})).await;
    assert_eq!(review(&d, &chat).await["entries"], json!([]));
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reader_only_posts_and_lost_author_grants_fail_closed() {
    let d = Desk::with_member(Scripted::replying(|_| vec![answer("Checked.")]), "dev_mina").await;
    let ws = testkit::first_workspace(&d.k);
    d.k.db()
        .write(|tx| {
            tx.execute("UPDATE workspaces SET kind='business' WHERE id=?", [&ws])?;
            Ok(())
        })
        .unwrap();
    let member = d.k.ctx(Actor::Person { device_id: "dev_mina".into(), role: Role::Member }, Some(&ws));
    let chat = room(&d).await;
    let lead = id(&d.lead().await);
    let grants = d.ok("people.audiences", json!({"for_post":true})).await[0]["review"]["revision"].clone();
    let post = d
        .ok(
            "messages.post_to_team",
            json!({"conversation_id":chat,"text":"Just between people",
        "request_id":uuid::Uuid::new_v4().to_string(),"expected_access":grants,"expected_agents":[lead]}),
        )
        .await;
    assert!(d.call(SAVE, link(&chat, &review(&d, &chat).await, &post)).await.is_err());
    assert_eq!(review(&d, &chat).await["sources"], json!([]));
    let source = ask(&d, &member, &chat, "Member recommends blue.").await;
    let preview = review(&d, &chat).await;
    assert_eq!(preview["sources"][0]["owner"], false);
    assert!(member.call(READ, json!({"id":chat,"include_sources":true})).await.is_err());
    assert!(member.call(SAVE, link(&chat, &preview, &source)).await.is_err());
    let saved = d.ok(SAVE, link(&chat, &preview, &source)).await;
    assert_eq!(member.call(READ, json!({"id":chat})).await.unwrap()["entries"], saved["entries"]);
    d.ok("devices.set_agents", json!({"id":"dev_mina","workspace_id":ws,"agents":{lead.clone():"view"}}))
        .await;
    let gone = review(&d, &chat).await;
    assert_eq!(gone["entries"][0]["source_unavailable"], true);
    assert!(!gone.to_string().contains("Azure") && !gone.to_string().contains("recommends"));
    assert_eq!(member.call(READ, json!({"id":chat})).await.unwrap()["entries"], json!([]));
    assert!(d.call(SAVE, link(&chat, &gone, &source)).await.is_err());
    ask(&d, &d.owner(), &chat, "Which glaze?").await;
    assert!(!d.heard().contains("Azure"));
    // Restoring a device's permissions does not silently renew an old review.
    d.ok("devices.set_agents", json!({"id":"dev_mina","workspace_id":ws,"agents":{lead:"chat"}})).await;
    let back = review(&d, &chat).await;
    assert_eq!(back["entries"][0]["active"], false);
    assert_eq!(back["entries"][0]["source"], preview["sources"][0]);
    assert_eq!(member.call(READ, json!({"id":chat})).await.unwrap()["entries"], json!([]));
    let mut restore = link(&chat, &back, &source);
    restore["memory_id"] = saved["entries"][0]["id"].clone();
    assert_eq!(d.ok(SAVE, restore).await["entries"][0]["active"], true);
    d.ok("devices.revoke", json!({"id":"dev_mina"})).await;
    assert!(member.call(READ, json!({"id":chat})).await.is_err());
    let after = review(&d, &chat).await;
    assert!(!after.to_string().contains("Azure"));
    d.ok(FORGET, json!({"id":chat,"revision":after["revision"],"memory_id":saved["entries"][0]["id"]})).await;
    assert_eq!(review(&d, &chat).await["entries"], json!([]));
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tight_budget_prioritizes_a_matching_hindi_note_and_never_splits_it() {
    let d = Desk::new(Scripted::replying(|_| vec![answer("Checked.")])).await;
    let chat = room(&d).await;
    let lead = id(&d.lead().await);
    let note = "नीला नमूना ऊपर रखें।";
    for words in [note, "A later unrelated note."] {
        let review = review(&d, &chat).await;
        d.ok(SAVE, json!({"id":chat,"revision":review["revision"],"text":words})).await;
    }
    let cap = chausar_agents::untrusted("shared memory for this chat only", note).chars().count() + 2;
    for (from, to) in [(4000, cap), (cap, cap - 1)] {
        d.ok(
            "memory.set_budget",
            json!({"agent_id":lead,"lengths":{
                "previous":{"note_chars":2000,"recall_chars":from},
                "limits":{"note_chars":2000,"recall_chars":to}
            }}),
        )
        .await;
        ask(&d, &d.owner(), &chat, "नमूना कहाँ है?").await;
        assert_eq!(d.heard().contains("नीला"), to == cap);
        assert_eq!(d.heard().contains(note), to == cap);
        assert!(!d.heard().contains("unrelated"));
    }
    d.k.shutdown().await;
}

#[test]
fn an_upgrade_keeps_independent_room_notes_without_inventing_a_source() {
    let db = rusqlite::Connection::open_in_memory().unwrap();
    db.execute_batch(
        "PRAGMA foreign_keys=ON;
         CREATE TABLE conversations(id TEXT PRIMARY KEY);
         CREATE TABLE messages(id TEXT PRIMARY KEY,updated_at INTEGER,text TEXT,state TEXT);
         INSERT INTO conversations VALUES('room');",
    )
    .unwrap();
    db.execute_batch(include_str!("../src/conversation/channel_memory.sql")).unwrap();
    db.execute(
        "INSERT INTO channel_memories VALUES ('old','ws','room','Independent note','team','v1',1)",
        [],
    )
    .unwrap();
    db.execute_batch(include_str!("../src/conversation/channel_memory/sources.sql")).unwrap();
    let mut existing = db
        .prepare(
            "SELECT 1 FROM channel_memories WHERE text='Independent note'
         AND source_id IS NULL AND source_updated_at IS NULL",
        )
        .unwrap();
    assert!(existing.exists([]).unwrap());
}
