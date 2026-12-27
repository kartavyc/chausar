//! Forgetting a person in connect: their conversations, drafts, attachments on disk, follow-ups,
//! calendar entries and remembered web addresses go; a bystander's data does not change.

mod common;

use axum::extract::{Path, State};
use axum::routing::post;
use base64::Engine;
use chausar_kernel::{Kernel, testkit};
use common::*;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const NAME: &str = "Zéphyrine Ødegård";
const EMAIL: &str = "zephyrine.odegard@example.test";
const CHAT: &str = "telegram:7020001";
const NEEDLES: &[&str] = &[NAME, "Zéphyrine", "Ødegård", EMAIL, "7020001", "98123 45670", "9812345670"];
const LINK: &str = "https://shop.example/track?who=zephyrine";

#[derive(Default)]
struct Bot {
    updates: Mutex<Vec<Value>>,
    sent: Mutex<Vec<Value>>,
}
async fn method(
    State(b): State<Arc<Bot>>,
    Path((_, m)): Path<(String, String)>,
    body: axum::Json<Value>,
) -> axum::Json<Value> {
    let ok = |v: Value| axum::Json(json!({ "ok": true, "result": v }));
    match m.as_str() {
        "getMe" => ok(json!({ "id": 42, "is_bot": true, "first_name": "Shop bot", "username": "shop_bot" })),
        "getUpdates" => {
            let offset = body["offset"].as_i64().unwrap_or(0);
            let all = b.updates.lock().unwrap().clone();
            ok(Value::Array(all.into_iter().filter(|u| u["update_id"].as_i64().unwrap() >= offset).collect()))
        }
        "sendMessage" => {
            b.sent.lock().unwrap().push(body.0.clone());
            ok(json!({ "message_id": 1000, "chat": { "id": 1 }, "date": 1 }))
        }
        _ => ok(json!(true)),
    }
}

fn hits(k: &Kernel) -> Vec<String> {
    k.db()
        .read(|c| {
            let tables: Vec<String> = c
                .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'")?
                .query_map([], |r| r.get(0))?
                .collect::<Result<_, _>>()?;
            let mut out = vec![];
            for t in tables {
                let cols: Vec<String> = match c.prepare(&format!("SELECT name FROM pragma_table_info('{t}')"))
                {
                    Ok(mut s) => s.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?,
                    Err(_) => continue,
                };
                for col in cols {
                    let Ok(mut s) = c.prepare(&format!("SELECT CAST(\"{col}\" AS TEXT) FROM \"{t}\"")) else {
                        continue;
                    };
                    let vals: Vec<Option<String>> =
                        s.query_map([], |r| r.get(0))?.filter_map(Result::ok).collect();
                    for n in NEEDLES {
                        if vals.iter().flatten().any(|v| v.to_lowercase().contains(&n.to_lowercase())) {
                            out.push(format!("{t}.{col} has {n}"));
                        }
                    }
                }
            }
            Ok(out)
        })
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_person_leaves_connect_and_nobody_else_changes() {
    let bot = Arc::new(Bot::default());
    let url = serve(axum::Router::new().route("/{bot}/{method}", post(method)).with_state(bot.clone())).await;
    let k = kernel(Some(Outreach::default())).await;
    let owner = testkit::owner(&k);
    ready_connection(&k, "gmail", "desk@studio.example");
    connect(
        &owner,
        "telegram",
        json!({ "token": "123:t" }),
        json!({ "base_url": url, "long_poll_seconds": 0, "poll_seconds": 5, "timeout_seconds": 2 }),
    )
    .await;
    let msg = |id: i64, chat: i64, name: &str, text: &str| {
        json!({ "update_id": id, "message": { "message_id": id * 10, "date": 1_767_587_000, "text": text,
        "chat": { "id": chat, "type": "private" }, "from": { "id": chat, "first_name": name } } })
    };
    bot.updates.lock().unwrap().push(msg(
        1,
        7_020_001,
        NAME,
        &format!("Hello, I am {NAME}. Call 98123 45670. Track {LINK} and read https://shop.example/pricing"),
    ));
    bot.updates.lock().unwrap().push(msg(
        2,
        778,
        "Ravi Menon",
        "Budget with Ann Kowalczyk, see https://shop.example/menu",
    ));
    let thread_of = |who: &str| {
        let owner = owner.clone();
        let who = who.to_string();
        async move {
            for _ in 0..300 {
                k_advance(&owner).await;
                let ts = owner.call("inbox.threads", json!({})).await.unwrap();
                if let Some(t) = ts.as_array().unwrap().iter().find(|t| t["person_name"] == who.as_str()) {
                    return t["id"].as_str().unwrap().to_string();
                }
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            panic!("no thread for {who}");
        }
    };
    let (t_zeph, t_ravi) = (thread_of(NAME).await, thread_of("Ravi Menon").await);

    // The same person by email: merged into the chat person, with a draft carrying a file.
    let draft = owner
        .call("inbox.draft", json!({ "to": EMAIL, "channel": "gmail", "subject": "Quote", "text": format!("Dear {NAME}, quote attached."),
            "attachments": [{ "name": "quote for Zephyrine.pdf", "mime": "application/pdf", "base64": base64::engine::general_purpose::STANDARD.encode("price 100") }], "key": "f1" }))
        .await
        .unwrap();
    let t_mail = draft["thread_id"].as_str().unwrap().to_string();
    let people = |t: &str| {
        let t = t.to_string();
        let owner = owner.clone();
        async move {
            owner.call("inbox.thread", json!({ "id": t })).await.unwrap()["thread"]["person_id"]
                .as_str()
                .unwrap()
                .to_string()
        }
    };
    let (p_mail, p_chat) = (people(&t_mail).await, people(&t_zeph).await);
    owner.call("inbox.merge", json!({ "person_id": p_mail, "into": p_chat })).await.unwrap();
    // Waiting follow-ups to them, and one to Ravi.
    owner
        .call("inbox.follow_up", json!({ "thread_id": t_zeph, "text": "Any news?", "after_hours": 1 }))
        .await
        .unwrap();
    owner
        .call("inbox.follow_up", json!({ "thread_id": t_ravi, "text": "Any news, Ravi?", "after_hours": 1 }))
        .await
        .unwrap();
    // Calendar: one entry theirs alone, one shared with another guest.
    let start = testkit::START + 3_600_000;
    owner.call("calendar.book", json!({ "title": "Fitting", "start_at": start, "duration_minutes": 30, "attendees": [EMAIL], "key": "c1" })).await.unwrap();
    owner.call("calendar.book", json!({ "title": "Group fitting", "start_at": start + 7_200_000, "duration_minutes": 30, "attendees": [EMAIL, "meera@example.test"], "key": "c2" })).await.unwrap();
    let dir = k.home().root().join(format!("inbox/{}", draft["id"].as_str().unwrap()));
    assert!(dir.exists());
    let known = |u: &str| {
        let ws = testkit::first_workspace(&k);
        let u = url::Url::parse(u).unwrap();
        k.db().read(|c| chausar_net::seen::judge(c, &ws, &u, k.now())).unwrap()
    };
    assert_eq!(known(LINK), chausar_net::seen::Verdict::Seen, "their link was remembered");
    assert!(!hits(&k).is_empty(), "the person is in connect before");

    let start = chausar_kernel::Forget {
        workspace_id: testkit::first_workspace(&k),
        addresses: vec![EMAIL.into()],
        ..Default::default()
    };
    let out = k.forget("owner", &start).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(!out.not_covered.iter().any(|m| m == "connect"), "connect has a hook: {:?}", out.not_covered);
    assert!(
        out.recognised.addresses.iter().any(|a| a == CHAT),
        "the chat account was recognised: {:?}",
        out.recognised.addresses
    );

    let left: Vec<String> = hits(&k).into_iter().filter(|h| !h.starts_with("approvals")).collect();
    assert!(left.is_empty(), "left behind: {left:#?}");
    assert!(!dir.exists(), "the attachment is gone from disk");
    assert_ne!(known(LINK), chausar_net::seen::Verdict::Seen, "their link is no longer remembered");
    assert_eq!(known("https://shop.example/menu"), chausar_net::seen::Verdict::Seen, "Ravi's link stays");

    // Ravi is untouched: thread, message, follow-up; the shared entry stays without them.
    let ravi = owner.call("inbox.thread", json!({ "id": t_ravi })).await.unwrap();
    assert_eq!(ravi["messages"][0]["text"], "Budget with Ann Kowalczyk, see https://shop.example/menu");
    assert_eq!(ravi["follow_ups"][0]["state"], "waiting");
    assert!(owner.call("inbox.thread", json!({ "id": t_zeph })).await.is_err(), "their conversation is gone");
    let events = owner
        .call("calendar.events", json!({ "from": testkit::START, "to": testkit::START + 86_400_000 }))
        .await
        .unwrap();
    let titles: Vec<&str> = events.as_array().unwrap().iter().filter_map(|e| e["title"].as_str()).collect();
    assert_eq!(titles, vec!["Group fitting"], "{events}");
    assert_eq!(events[0]["attendees"], json!(["meera@example.test"]));

    // Their waiting follow-up never wakes: time passes, only Ravi's goes.
    for _ in 0..30 {
        k.clock().advance(180_000);
        tokio::time::sleep(std::time::Duration::from_millis(60)).await;
    }
    testkit::eventually("Ravi's follow-up", || !bot.sent.lock().unwrap().is_empty()).await;
    let sent = bot.sent.lock().unwrap().clone();
    assert!(sent.iter().all(|m| m["chat_id"] == "778"), "{sent:?}");
    let jobs: i64 = k
        .db()
        .read(|c| Ok(c.query_row("SELECT count(*) FROM jobs WHERE kind LIKE 'inbox.%' AND state IN ('queued','waiting','failed') AND payload LIKE '%7020001%'", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(jobs, 0);
    k.shutdown().await;
}

async fn k_advance(owner: &chausar_kernel::Ctx) {
    owner.k.clock().advance(6_000);
}

// ---- Somebody who asked to be forgotten writes again --------------------------------------

fn events(k: &Kernel, kind: &str, entity: &str) -> i64 {
    k.db()
        .read(|c| {
            Ok(c.query_row(
                "SELECT count(*) FROM events WHERE topic='inbox' AND kind=? AND entity_id=?",
                [kind, entity],
                |r| r.get(0),
            )?)
        })
        .unwrap()
}

/// File one inbound message the way the pollers do.
fn arrive(k: &Kernel, connection: &str, connector: &str, from: &str, id: &str, text: &str) -> String {
    use chausar_connect::connection;
    use chausar_connect::connector::Inbound;
    let ws = testkit::first_workspace(k);
    let it: Inbound = serde_json::from_value(json!({
        "external_id": id, "thread": "", "from": from, "from_name": "Ananya Rao", "text": text, "sent_at": k.now(),
    }))
    .unwrap();
    let _ = connector;
    k.db()
        .write(|tx| {
            let c = connection::get(tx, &ws, connection)?;
            let f = chausar_connect::inbox::ingest::file(tx, &c, &[it])?;
            Ok(f.new_messages.first().cloned().unwrap_or_default())
        })
        .unwrap()
}

async fn writes_again(channel: &str, address: &str, other_channel: &str) {
    let k = kernel(Some(Outreach::default())).await;
    let owner = testkit::owner(&k);
    let conn = ready_connection(&k, channel, "desk@studio.example");
    let _ = other_channel;
    arrive(&k, &conn, channel, address, "m1", "Hello, I would like a quote for the long coat.");
    let before = owner.call("inbox.threads", json!({})).await.unwrap();
    let old_thread = before[0]["id"].as_str().unwrap().to_string();
    let old_person = before[0]["person_id"].as_str().unwrap_or_default().to_string();
    assert!(!old_person.is_empty() || before[0]["person_name"].is_string());

    let start = chausar_kernel::Forget {
        workspace_id: testkit::first_workspace(&k),
        addresses: vec![address.into()],
        ..Default::default()
    };
    k.forget("owner", &start).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(owner.call("inbox.thread", json!({ "id": old_thread })).await.is_err(), "nothing old remains");

    // They write again.
    let msg = arrive(&k, &conn, channel, address, "m2", "Hi, it is me again. Is the coat still available?");
    assert!(!msg.is_empty(), "the message is kept");
    let after = owner.call("inbox.threads", json!({})).await.unwrap();
    assert_eq!(after.as_array().unwrap().len(), 1, "{after}");
    let thread = after[0]["id"].as_str().unwrap().to_string();
    assert_ne!(thread, old_thread, "a new conversation, linked to nothing old");
    let view = owner.call("inbox.thread", json!({ "id": thread })).await.unwrap();
    assert_eq!(view["messages"].as_array().unwrap().len(), 1);
    assert_eq!(view["messages"][0]["text"], "Hi, it is me again. Is the coat still available?");
    let person = &view["person"];
    assert_eq!(person["asked_forgotten"], true, "{person}");
    assert!(person["object_id"].is_null(), "no record in the business, nothing linked");
    let person_id = person["id"].as_str().unwrap().to_string();

    // Nothing is woken: no `received` event for workflows or agents, a plain `held` one for the owner.
    assert_eq!(events(&k, "received", &thread), 0, "workflows and agents are not triggered");
    assert_eq!(events(&k, "held", &thread), 1);

    // No agent may answer, draft or follow up on its own.
    let agent = testkit::agent(&k, "agent_n");
    for (op, input) in [
        ("inbox.draft", json!({ "thread_id": thread, "text": "Yes, it is.", "key": "a1" })),
        ("inbox.send", json!({ "thread_id": thread, "text": "Yes, it is.", "key": "a2" })),
        ("inbox.follow_up", json!({ "thread_id": thread, "text": "Still there?", "after_hours": 1 })),
    ] {
        let e = agent.call(op, input).await.unwrap_err();
        assert_eq!(e.code, chausar_kernel::Code::Denied, "{op}: {e:?}");
    }
    // The kernel's own refusal to write to them still holds, for the owner too.
    let e = owner
        .call("inbox.send", json!({ "thread_id": thread, "text": "Yes, it is.", "key": "o1" }))
        .await
        .unwrap_err();
    assert_eq!(e.code, chausar_kernel::Code::Denied, "{e:?}");
    assert!(e.message.to_lowercase().contains("forgotten"), "{}", e.message);

    // Lifting: only the owner, with a reason, once.
    assert!(
        agent
            .call("inbox.lift_forgotten", json!({ "person_id": person_id, "reason": "they asked" }))
            .await
            .is_err()
    );
    let e = owner
        .call("inbox.lift_forgotten", json!({ "person_id": person_id, "reason": " " }))
        .await
        .unwrap_err();
    assert_eq!(e.code, chausar_kernel::Code::InvalidInput, "{e:?}");
    let ws = testkit::first_workspace(&k);
    let marked = if channel == "telegram" { format!("telegram:{address}") } else { address.to_string() };
    assert!(k.is_forgotten(&ws, std::slice::from_ref(&marked), None).unwrap()[0], "still marked before");
    let p = owner
        .call("inbox.lift_forgotten", json!({ "person_id": person_id, "reason": "Wrote on 3 Dec: please get back to me about the coat." }))
        .await
        .unwrap();
    assert_eq!(p["asked_forgotten"], false);
    assert_eq!(p["lift_reason"], "Wrote on 3 Dec: please get back to me about the coat.");
    assert!(!k.is_forgotten(&ws, &[marked], None).unwrap()[0], "no longer marked");
    assert_eq!(events(&k, "forgotten_lifted", &person_id), 1);
    let e = owner
        .call("inbox.lift_forgotten", json!({ "person_id": person_id, "reason": "again" }))
        .await
        .unwrap_err();
    assert_eq!(e.code, chausar_kernel::Code::NotAllowedNow);
    // Their next message is an ordinary one again.
    let msg = arrive(&k, &conn, channel, address, "m3", "Yes please, send the quote.");
    assert!(!msg.is_empty());
    assert_eq!(events(&k, "received", &thread), 1);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn somebody_who_asked_to_be_forgotten_writes_again_by_email() {
    writes_again("gmail", "ananya.rao@example.test", "").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn somebody_who_asked_to_be_forgotten_writes_again_on_telegram() {
    writes_again("telegram", "9100123", "").await;
}
