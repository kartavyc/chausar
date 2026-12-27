//! A local stand-in accepts a message but drops the useful part of the reply.
//! Only a matching Gmail Sent header can establish acceptance later.
mod common;

use axum::{
    Json, Router,
    extract::{Query, State},
    http::StatusCode,
    routing::{get, post},
};
use chausar_kernel::{Actor, Code, Ctx, Kernel, Role, Secret, rusqlite::params, testkit};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};
use tokio::sync::Notify;
#[derive(Default)]
struct Gmail {
    posts: AtomicUsize,
    reads: AtomicUsize,
    mode: Mutex<&'static str>,
    mid: Mutex<String>,
    entered: Notify,
    release: Notify,
}
type Server = Arc<Gmail>;
async fn send(State(g): State<Server>, Json(body): Json<Value>) -> Json<Value> {
    use base64::Engine;
    let raw = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(body["raw"].as_str().unwrap()).unwrap();
    let text = String::from_utf8(raw).unwrap();
    *g.mid.lock().unwrap() = text.lines().find_map(|l| l.strip_prefix("Message-ID: ")).unwrap().to_string();
    g.posts.fetch_add(1, Ordering::SeqCst);
    Json(json!({}))
}
async fn profile(State(g): State<Server>) -> Json<Value> {
    g.reads.fetch_add(1, Ordering::SeqCst);
    Json(
        json!({"emailAddress":if *g.mode.lock().unwrap()=="other"{"new@example.test"}else{"sender@example.test"}}),
    )
}
type Params = Query<HashMap<String, String>>;
async fn search(State(g): State<Server>, Query(q): Params) -> Json<Value> {
    assert_eq!(q["labelIds"], "SENT");
    assert_eq!(q["q"], format!("in:sent rfc822msgid:{}", g.mid.lock().unwrap().trim_matches(['<', '>'])));
    let row = json!({"id":"found-1","threadId":"thread-1"});
    Json(match *g.mode.lock().unwrap() {
        "none" => json!({}),
        "many" => json!({"messages":[row,row]}),
        "more" => json!({"messages":[row],"nextPageToken":"more"}),
        _ => json!({"messages":[row]}),
    })
}
async fn metadata(State(g): State<Server>, Query(q): Params) -> (StatusCode, Json<Value>) {
    assert_eq!(q["format"], "metadata");
    assert_eq!(q["metadataHeaders"], "Message-ID");
    let mode = *g.mode.lock().unwrap();
    if mode == "slow" {
        g.entered.notify_one();
        g.release.notified().await;
    }
    if mode == "busy" {
        return (StatusCode::TOO_MANY_REQUESTS, Json(json!({"error":"private health details"})));
    }
    let mid = g.mid.lock().unwrap().clone();
    let mut item = json!({"id":"found-1","threadId":"thread-1","labelIds":["SENT"],"payload":{"headers":[{"name":"Message-Id","value":mid}]}});
    match mode {
        "wrong" => item["payload"]["headers"][0]["value"] = json!("<other@example.test>"),
        "incoming" => item["labelIds"] = json!(["INBOX"]),
        "duplicate" => {
            item["payload"]["headers"].as_array_mut().unwrap().push(json!({"name":"mESSage-ID","value":mid}))
        }
        "different" => item["id"] = json!("other"),
        "subject" => {
            item["payload"] = json!({"headers":[{"name":"Subject","value":"Schedule"},{"name":"To","value":"guest@example.test"}],"body":"See you then."})
        }
        _ => {}
    }
    (StatusCode::OK, Json(item))
}
fn draft() -> Value {
    json!({"to":"guest@example.test","channel":"gmail","subject":"Schedule","text":"See you then.","key":"one"})
}
async fn lost() -> (Kernel, Ctx, Server, Value) {
    let g = Server::default();
    let base = common::serve(
        Router::new()
            .route("/gmail/v1/users/me/messages/send", post(send))
            .route("/gmail/v1/users/me/profile", get(profile))
            .route("/gmail/v1/users/me/messages", get(search))
            .route("/gmail/v1/users/me/messages/found-1", get(metadata))
            .with_state(g.clone()),
    )
    .await;
    let k = common::kernel(Some(common::Outreach::default())).await;
    common::hub(&k).set_base("gmail", &base);
    let c = testkit::owner(&k);
    c.write(|tx|{
        tx.execute("INSERT INTO connections(id,workspace_id,connector,label,method,state,account,scopes,config,created_at,updated_at) VALUES('office',?,'gmail','Office','api_key','ready',?,'[]',?,?,?)",params![c.workspace()?,json!({"name":"Owner","id":"owner","email":"sender@example.test"}).to_string(),json!({"base_url":base}).to_string(),tx.now,tx.now])?;
        k.vault().put(tx,"connection:office:token",&Secret::new("fake"))
    }).unwrap();
    let error = c.call("inbox.send", draft()).await.unwrap_err();
    assert_eq!(error.code, Code::Uncertain, "{error:?}");
    let id = c
        .read(|db| {
            Ok(db.query_row("SELECT id FROM inbox_outbox WHERE state='uncertain'", [], |r| {
                r.get::<_, String>(0)
            })?)
        })
        .unwrap();
    assert_eq!(g.posts.load(Ordering::SeqCst), 1);
    (k, c, g, json!({"message_id":id}))
}
const OP: &str = "inbox.check_gmail";
fn assert_unknown(c: &Ctx) {
    c.read(|db|{
        let n:i64=db.query_row("SELECT count(*) FROM inbox_outbox o JOIN receipts r ON r.id=o.receipt_id WHERE o.state='uncertain' AND r.state='uncertain'",[],|r|r.get(0))?;
        assert_eq!(n,1);Ok(())
    }).unwrap();
}

#[tokio::test]
async fn indexing_delay_ambiguity_and_other_messages_never_release_a_retry() {
    let (k, c, g, input) = lost().await;
    for mode in
        ["none", "many", "more", "wrong", "different", "duplicate", "incoming", "subject", "other", "busy"]
    {
        *g.mode.lock().unwrap() = mode;
        for op in [OP, "inbox.check_sent"] {
            let err = c.call(op, input.clone()).await.unwrap_err();
            assert!(
                matches!(err.code, Code::Uncertain | Code::RateLimited | Code::Conflict),
                "{mode}: {err:?}"
            );
            assert!(!err.message.contains("private health details"));
            assert_unknown(&c);
        }
    }
    assert_eq!(c.call("inbox.send", draft()).await.unwrap_err().code, Code::Uncertain);
    *g.mode.lock().unwrap() = "ok";
    let found = c.call(OP, input.clone()).await.unwrap();
    assert_eq!(found["delivery"], "sent");
    assert_eq!(found["external_id"], "found-1");
    let thread = c.call("inbox.thread", json!({"id":found["thread_id"]})).await.unwrap();
    assert_eq!(thread["thread"]["external_thread"], "thread-1");
    assert_eq!(thread["thread"]["state"], "waiting");
    assert_eq!(c.call("inbox.send", draft()).await.unwrap()["state"], "sent");
    assert_eq!(g.posts.load(Ordering::SeqCst), 1);
    k.shutdown().await;
}

#[tokio::test]
async fn concurrent_legacy_and_current_checks_settle_once_and_do_not_hide_a_later_reply() {
    let (k, c, g, input) = lost().await;
    *g.mode.lock().unwrap() = "slow";
    let check = c.call("inbox.check_sent", input.clone());
    let other = async {
        g.entered.notified().await;
        assert!(c.call(OP, input.clone()).await.is_err());
        c.write(|tx| {
            tx.execute(
                "UPDATE inbox_threads SET last_message_at=?,last_inbound_at=?,unread=1",
                params![tx.now + 100, tx.now + 100],
            )?;
            Ok(())
        })
        .unwrap();
        g.release.notify_one();
    };
    let result = tokio::time::timeout(std::time::Duration::from_secs(8), async {
        let (done, ()) = tokio::join!(check, other);
        done
    })
    .await
    .unwrap()
    .unwrap();
    assert_eq!(result["delivery"], "sent");
    assert_eq!(c.call(OP, input).await.unwrap()["delivery"], "sent");
    assert_eq!(g.reads.load(Ordering::SeqCst), 1);
    assert_eq!(g.posts.load(Ordering::SeqCst), 1);
    for sql in [
        "SELECT count(*) FROM receipts WHERE state='confirmed' AND attempts=1 AND json_extract(response,'$.id')='found-1'",
        "SELECT count(*) FROM events WHERE topic='inbox' AND kind='sent'",
        "SELECT count(*) FROM inbox_threads WHERE state='open' AND unread=1",
    ] {
        let n: i64 = c.read(|db| Ok(db.query_row(sql, [], |r| r.get(0))?)).unwrap();
        assert_eq!(n, 1, "{sql}");
    }
    k.shutdown().await;
}

#[tokio::test]
async fn no_member_other_workspace_missing_sender_or_changed_receipt_can_query_the_account() {
    let (k, c, g, input) = lost().await;
    let member =
        k.ctx(Actor::Person { device_id: "pair".into(), role: Role::Member }, Some(c.workspace().unwrap()));
    let other = k.ctx(Actor::Owner, Some("elsewhere"));
    for op in [OP, "inbox.check_sent"] {
        assert!(member.call(op, input.clone()).await.is_err());
        assert!(other.call(op, input.clone()).await.is_err());
    }
    common::ready_connection(&k, "gmail", "another@example.test");
    for sql in [
        "UPDATE inbox_threads SET connection_id=NULL",
        "UPDATE inbox_threads SET connection_id=(SELECT id FROM connections WHERE id!='office')",
        "UPDATE inbox_threads SET connection_id='office'; UPDATE connections SET account=json_set(account,'$.id','replacement') WHERE id='office'",
        "UPDATE connections SET account=json_set(account,'$.id','owner') WHERE id='office'; UPDATE receipts SET request=json_set(request,'$.message_id','<wrong@example.test>')",
    ] {
        c.write(|tx| {
            tx.execute_batch(sql)?;
            Ok(())
        })
        .unwrap();
        for op in [OP, "inbox.check_sent"] {
            assert!(c.call(op, input.clone()).await.is_err());
        }
        assert_unknown(&c);
    }
    assert_eq!(g.reads.load(Ordering::SeqCst), 0);
    k.shutdown().await;
}

#[tokio::test]
async fn revoked_during_lookup_never_updates_the_receipt() {
    let (k, c, g, input) = lost().await;
    *g.mode.lock().unwrap() = "slow";
    let revoke = async {
        g.entered.notified().await;
        c.write(|tx| {
            tx.execute("UPDATE connections SET orphaned=1", [])?;
            Ok(())
        })
        .unwrap();
        g.release.notify_one();
    };
    tokio::time::timeout(std::time::Duration::from_secs(8), async {
        let (r, ()) = tokio::join!(c.call(OP, input), revoke);
        assert!(r.is_err());
    })
    .await
    .unwrap();
    assert_unknown(&c);
    k.shutdown().await;
}

#[tokio::test]
async fn an_explicit_owner_decision_updates_only_that_email_without_another_send() {
    for happened in [true, false] {
        let (k, c, g, input) = lost().await;
        let (receipt, tid) = c
            .read(|db| {
                Ok(db.query_row(
                    "SELECT receipt_id, thread_id FROM inbox_outbox WHERE id=?",
                    [input["message_id"].as_str().unwrap()],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
                )?)
            })
            .unwrap();
        let other = k.ctx(
            Actor::Person { device_id: "review".into(), role: Role::Viewer },
            Some(c.workspace().unwrap()),
        );
        let what = json!({"id":receipt,"happened":happened});
        assert!(other.call("receipts.settle", what.clone()).await.is_err());
        assert_unknown(&c);
        c.call("receipts.settle", what).await.unwrap();
        testkit::eventually("recorded owner's finding", || {
            c.read(|db| {
                Ok(db.query_row("SELECT state FROM inbox_outbox WHERE receipt_id=?", [&receipt], |r| {
                    r.get::<_, String>(0)
                })?)
            })
            .unwrap()
                == if happened { "sent" } else { "failed" }
        })
        .await;
        let thread = c.call("inbox.thread", json!({"id":tid})).await.unwrap();
        assert_eq!(thread["sent_checks"], json!([]));
        assert_eq!(thread["messages"][0]["error"], Value::Null);
        assert_eq!(g.reads.load(Ordering::SeqCst), 0);
        assert_eq!(g.posts.load(Ordering::SeqCst), 1);
        k.shutdown().await;
    }
}
