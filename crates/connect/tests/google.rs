//! Gmail and Google Calendar against local fixtures of Google's OAuth and REST endpoints:
//! PKCE loopback sign-in, one refresh for many callers after the token is refused, our own
//! Message-ID on send, history polling, and calendar sync and booking.

mod common;

use base64::Engine;
use chausar_kernel::testkit;
use common::*;
use serde_json::{Value, json};
use std::sync::Arc;

use common::gmail::*;
#[tokio::test(flavor = "multi_thread")]
async fn gmail_signs_in_with_pkce_refreshes_once_and_files_replies() {
    let (g, url) = fixture().await;
    let out = Outreach::default();
    let k = kernel(Some(out.clone())).await;
    sign_in(&k, "gmail", &url).await;
    assert!(*g.verifier_ok.lock().unwrap(), "PKCE verifier matches the challenge");
    let ctx = testkit::owner(&k);

    // The token is refused: three callers at once share one refresh.
    *g.refuse.lock().unwrap() = true;
    let calls = (0..3).map(|_| ctx.call("gmail.find_sent", json!({ "message_id": "<x@y>" })));
    for r in futures::future::join_all(calls).await {
        r.unwrap();
    }
    assert_eq!(*g.refreshes.lock().unwrap(), 1);

    // Send a new email: our own Message-ID goes out in the raw message.
    let sent = ctx.call("inbox.send", json!({ "to": "asha@example.test", "channel": "gmail", "subject": "Quote", "text": "Here is the quote.\n.\nThanks", "key": "q-1" })).await.unwrap();
    assert_eq!(sent["state"], "sent", "{sent}");
    let raw = g.sent.lock().unwrap()[0]["raw"].as_str().unwrap().to_string();
    let raw =
        String::from_utf8(base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(raw).unwrap()).unwrap();
    let mid = sent["message"]["meta"]["message_id"].as_str().unwrap().to_string();
    assert!(raw.contains(&format!("Message-ID: {mid}")), "{raw}");
    assert!(mid.ends_with("@example.test>"), "{mid}");
    assert_eq!(out.named("outreach.preflight")[0]["to"], "asha@example.test");

    // An automatic reply arrives in the same Gmail thread, with headers for outreach.
    g.history.lock().unwrap().push("m-in-1".into());
    k.clock().advance(120_000);
    let mut ev = None;
    for _ in 0..300 {
        let found: Vec<Value> = k
            .db()
            .read(|c| {
                let mut q = c.prepare("SELECT data FROM events WHERE topic='inbox' AND kind='received'")?;
                Ok(q.query_map([], |r| r.get::<_, String>(0))?
                    .filter_map(|s| s.ok())
                    .filter_map(|s| serde_json::from_str(&s).ok())
                    .collect())
            })
            .unwrap();
        if let Some(e) = found.into_iter().next() {
            ev = Some(e);
            break;
        }
        // The first poll records where to start; the next one reads.
        k.clock().advance(61_000);
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let ev = ev.expect("received event");
    assert_eq!(ev["in_reply_to"], "<ours-1@example.test>");
    assert_eq!(ev["auto_submitted"], "auto-replied");
    assert_eq!(ev["untrusted"], true);
    let threads = ctx.call("inbox.threads", json!({})).await.unwrap();
    assert_eq!(threads.as_array().unwrap().len(), 1, "the reply joined the thread we started: {threads}");
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn google_calendar_syncs_pages_and_books_with_conflict_checks() {
    let (g, url) = fixture().await;
    let k = kernel(Some(Outreach::default())).await;
    sign_in(&k, "gcal", &url).await;
    let ctx = testkit::owner(&k);
    let cals = ctx.call("calendar.sync", json!({})).await.unwrap();
    let work = cals.as_array().unwrap().iter().find(|c| c["name"] == "Work").unwrap().clone();
    let day = json!({ "from": testkit::START, "to": testkit::START + 8 * 3_600_000 });
    let events = ctx.call("calendar.events", day.clone()).await.unwrap();
    assert_eq!(events.as_array().unwrap().len(), 2, "both pages: {events}");
    // 11:00 Kolkata is taken.
    let e = ctx.call("calendar.book", json!({ "calendar_id": work["id"], "title": "Call", "start_at": testkit::START + 3_600_000, "duration_minutes": 30, "key": "b-1" })).await.unwrap_err();
    assert_eq!(e.code, chausar_kernel::Code::Conflict);
    let ok = ctx.call("calendar.book", json!({ "calendar_id": work["id"], "title": "Call", "start_at": testkit::START + 2 * 3_600_000, "duration_minutes": 30, "attendees": ["asha@example.test"], "key": "b-2" })).await.unwrap();
    assert_eq!(ok["external_id"], "e-new");
    let again = ctx.call("calendar.book", json!({ "calendar_id": work["id"], "title": "Call", "start_at": testkit::START + 2 * 3_600_000, "duration_minutes": 30, "attendees": ["asha@example.test"], "key": "b-2" })).await.unwrap();
    assert_eq!(again["id"], ok["id"]);
    let posted = g.events.lock().unwrap().clone();
    assert_eq!(posted.len(), 1);
    assert_eq!(posted[0]["send_updates"], "all");
    assert_eq!(posted[0]["body"]["start"]["timeZone"], "Asia/Kolkata");

    // What a person reads before an agent's booking, its moving and its cancelling.
    let agent = testkit::agent(&k, "agent_desk");
    let asked = async |op: &str, input: Value| -> Vec<String> {
        let e = agent.call(op, input).await.expect_err("it asks first");
        assert_eq!(e.code, chausar_kernel::Code::ApprovalRequired, "{e:?}");
        let id = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
        let facts: String = k
            .db()
            .read(|c| Ok(c.query_row("SELECT facts FROM approvals WHERE id=?", [&id], |r| r.get(0))?))
            .unwrap();
        let facts: Value = serde_json::from_str(&facts).unwrap();
        let line = |s: &Value| match s["before"].as_str() {
            Some(was) => {
                format!("{}: {was} -> {}", s["label"].as_str().unwrap(), s["text"].as_str().unwrap())
            }
            None => format!("{}: {}", s["label"].as_str().unwrap(), s["text"].as_str().unwrap()),
        };
        facts["shown"].as_array().expect("something is shown").iter().map(line).collect()
    };
    let has = |q: &[String], line: &str| assert!(q.iter().any(|l| l.starts_with(line)), "{line} in {q:#?}");
    let q = asked(
        "calendar.book",
        json!({ "calendar_id": work["id"], "title": "Fitting", "start_at": testkit::START + 3_600_000,
                "duration_minutes": 45, "description": "Bring the old frame.", "location": "Shop 4",
                "attendees": ["asha@example.test", "x@example.test"], "allow_conflict": true, "key": "b-3" }),
    )
    .await;
    has(&q, "Event: Fitting");
    has(&q, "Calendar: Work, ");
    has(&q, "Where: Shop 4");
    has(&q, "Description: Bring the old frame.");
    has(&q, "Guests: asha@example.test");
    assert!(q.iter().any(|l| l.contains("x@example.test")), "every guest: {q:#?}");
    has(&q, "Who is told: The calendar's service writes to every guest.");
    has(&q, "At the same time: ");
    assert!(q.iter().any(|l| l.starts_with("When: ") && l.ends_with(" IST")), "{q:#?}");
    let q =
        asked("calendar.move", json!({ "id": ok["id"], "start_at": testkit::START + 5 * 3_600_000 })).await;
    has(&q, "Event: Call");
    assert!(q.iter().any(|l| l.starts_with("When: ") && l.contains(" -> ")), "from when to when: {q:#?}");
    has(&q, "Guests: asha@example.test");
    let q = asked("calendar.cancel", json!({ "id": ok["id"] })).await;
    has(&q, "Event: Call");
    has(&q, "Guests: asha@example.test");
    assert_eq!(g.events.lock().unwrap().len(), 1, "asking changed nothing");
    k.shutdown().await;
}

// ---- Files that go with a message ---------------------------------------------------------------

async fn with_files() -> (chausar_kernel::Kernel, Arc<G>, chausar_kernel::Ctx) {
    let (g, url) = fixture().await;
    let k = testkit::kernel(vec![
        Box::new(chausar_connect::Connect::default()),
        Box::new(Outreach::default()),
        Box::new(chausar_files::FilesModule::default()),
    ])
    .await;
    sign_in(&k, "gmail", &url).await;
    let owner = testkit::owner(&k);
    (k, g, owner)
}
async fn file(owner: &chausar_kernel::Ctx, path: &str, text: &str) -> (Value, Value) {
    let w = owner.call("files.write", json!({ "path": path, "text": text })).await.unwrap();
    let f = owner.call("files.get", json!({ "path": path })).await.unwrap();
    let expect = json!([{ "id": f["id"], "name": f["name"], "sha256": f["sha256"] }]);
    let _ = w;
    (f, expect)
}
fn mime_of(g: &G) -> String {
    let raw = g.sent.lock().unwrap()[0]["raw"].as_str().unwrap().to_string();
    String::from_utf8_lossy(&base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(raw).unwrap())
        .to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_workspace_file_goes_as_it_was_read_and_the_receipt_and_the_conversation_list_it() {
    let (k, g, owner) = with_files().await;
    let (f, expect) = file(&owner, "quotes/quote.pdf", "price 100").await;
    let sent = owner
        .call("inbox.send", json!({ "to": "asha@example.test", "channel": "gmail", "subject": "Quote", "text": "The quote is attached.", "files": [f["id"]], "expect": expect, "key": "f-1" }))
        .await
        .unwrap();
    assert_eq!(sent["state"], "sent", "{sent}");
    let raw = mime_of(&g);
    assert!(raw.contains("quote.pdf"), "{raw}");
    let want = base64::engine::general_purpose::STANDARD.encode("price 100");
    assert!(
        raw.replace("\r\n", "").replace(['\r', '\n'], "").contains(&want),
        "the bytes that were read are the bytes sent: {raw}"
    );
    // The conversation lists what went, and the receipt says so.
    let thread = owner.call("inbox.thread", json!({ "id": sent["message"]["thread_id"] })).await.unwrap();
    let m = thread["messages"].as_array().unwrap().iter().find(|m| m["direction"] == "out").unwrap().clone();
    assert_eq!(m["attachments"][0]["name"], "quote.pdf", "{m}");
    assert_eq!(m["attachments"][0]["size"], 9, "{m}");
    let summaries: Vec<String> = k
        .db()
        .read(|c| {
            let mut q = c.prepare("SELECT summary FROM receipts WHERE tool LIKE 'gmail.%'")?;
            Ok(q.query_map([], |r| r.get::<_, String>(0))?.filter_map(|s| s.ok()).collect())
        })
        .unwrap();
    assert!(summaries.iter().any(|s| s.contains("with the files quote.pdf")), "{summaries:?}");
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_changed_renamed_or_deleted_after_the_yes_stops_the_send_and_names_the_file() {
    let (k, g, owner) = with_files().await;
    let say = |expect: &Value, f: &Value, key: &str| json!({ "to": "asha@example.test", "channel": "gmail", "subject": "Quote", "text": "The quote is attached.", "files": [f["id"]], "expect": expect, "key": key });
    // Changed after it was agreed.
    let (f, expect) = file(&owner, "quote.pdf", "price 100").await;
    owner.call("files.write", json!({ "path": "quote.pdf", "text": "price 900" })).await.unwrap();
    let e = owner.call("inbox.send", say(&expect, &f, "c-1")).await.unwrap_err();
    assert_eq!(e.code, chausar_kernel::Code::Conflict, "{e:?}");
    assert!(e.message.contains("quote.pdf") && e.message.contains("changed"), "{e:?}");
    // Moved to another name.
    let (f, expect) = file(&owner, "offer.pdf", "price 100").await;
    owner.call("files.move", json!({ "from": "offer.pdf", "to": "other-offer.pdf" })).await.unwrap();
    let e = owner.call("inbox.send", say(&expect, &f, "c-2")).await.unwrap_err();
    assert!(e.message.contains("offer.pdf") && e.message.contains("renamed"), "{e:?}");
    // Deleted.
    let (f, expect) = file(&owner, "gone.pdf", "price 100").await;
    owner.call("files.remove", json!({ "path": "gone.pdf" })).await.unwrap();
    let e = owner.call("inbox.send", say(&expect, &f, "c-3")).await.unwrap_err();
    assert!(e.message.contains("gone.pdf") && e.message.contains("deleted"), "{e:?}");
    // Moved into another folder: the place it was approved in is checked when it is given.
    let (f, mut expect) = file(&owner, "a.pdf", "price 100").await;
    expect[0]["path"] = json!("a.pdf");
    owner.call("files.move", json!({ "from": "a.pdf", "to": "elsewhere/a.pdf" })).await.unwrap();
    let e = owner.call("inbox.send", say(&expect, &f, "c-4")).await.unwrap_err();
    assert!(e.message.contains("a.pdf") && e.message.contains("moved"), "{e:?}");
    assert!(g.sent.lock().unwrap().is_empty(), "nothing left");
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_channel_that_cannot_carry_a_file_refuses_before_a_letter_goes_without_it() {
    let (k, _g, owner) = with_files().await;
    let (f, _) = file(&owner, "quote.pdf", "price 100").await;
    common::ready_connection(&k, "telegram", "bot@example.test");
    let e = owner
        .call("inbox.send", json!({ "to": "777", "channel": "telegram", "text": "The quote is attached.", "files": [f["id"]], "key": "t-1" }))
        .await
        .unwrap_err();
    assert!(e.message.contains("cannot carry a file"), "{e:?}");
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn stale_browser_tabs_cannot_finish_a_newer_or_removed_sign_in() {
    let (_g, url) = fixture().await;
    let k = kernel(None).await;
    let ctx = testkit::owner(&k);
    let id = sign_in(&k, "gmail", &url).await;
    let attempt = async || {
        let next = ctx.call("connections.repair", json!({"id":id})).await.unwrap();
        assert_eq!(next["step"], "open_url");
        next["url"].as_str().unwrap().to_string()
    };
    let in_progress =
        async || ctx.call("system.health", json!({})).await.unwrap()["restart"]["signing_in"].clone();
    assert_eq!(in_progress().await, false);
    let first = attempt().await;
    assert_eq!(in_progress().await, true);
    let second = attempt().await;
    assert_ne!(first, second);
    let stale = reqwest::get(first).await.unwrap().text().await.unwrap();
    assert!(stale.contains("Sign-in did not finish"));
    assert_eq!(ctx.call("connections.get", json!({"id":id})).await.unwrap()["state"], "signing_in");
    let request = url::Url::parse(&second).unwrap();
    let field = |name: &str| request.query_pairs().find(|(k, _)| k == name).unwrap().1.to_string();
    let mut cancel = url::Url::parse(&field("redirect_uri")).unwrap();
    cancel
        .query_pairs_mut()
        .append_pair("state", &field("state"))
        .append_pair("error", "access_denied")
        .append_pair("error_description", "should-never-appear");
    let canceled = reqwest::get(cancel).await.unwrap().text().await.unwrap();
    assert!(canceled.contains("Sign-in was cancelled"));
    let offline = ctx.call("connections.get", json!({"id":id})).await.unwrap();
    assert_eq!(offline["state"], "expired");
    assert!(!offline.to_string().contains("should-never-appear"));
    let again = attempt().await;
    assert!(reqwest::get(again).await.unwrap().text().await.unwrap().contains("Connected"));
    assert_eq!(in_progress().await, false);
    let final_tab = attempt().await;
    ctx.call("connections.remove", json!({"id":id})).await.unwrap();
    assert!(reqwest::get(final_tab).await.unwrap().text().await.unwrap().contains("Sign-in did not finish"));
    assert_eq!(ctx.call("connections.list", json!({"connector":"gmail"})).await.unwrap(), json!([]));
    for field in ["access_token", "refresh_token", "client_secret"] {
        assert!(k.vault().get(&format!("connection:{id}:{field}")).unwrap().is_none());
    }
    k.shutdown().await;
}

async fn reviewed_file_reply(owner: &chausar_kernel::Ctx) -> Value {
    let seed=owner.call("inbox.draft",json!({"to":"asha@example.test","channel":"gmail","subject":"Price","text":"Estimate","key":"letter"})).await.unwrap();
    let view = owner.call("inbox.thread", json!({"id":seed["thread_id"]})).await.unwrap();
    assert_eq!(view["can_attach_files"], true);
    let (f, _) = file(owner, "quotes/fees.pdf", "price 125").await;
    json!({
        "thread_id":view["thread"]["id"], "route":view["route"],"reply_revision":view["reply_revision"],
        "text":"The reviewed quote.", "key":"reviewed-fees", "files":[f["id"]],
        "expect":[{"id":f["id"],"name":f["name"],"path":f["path"],"sha256":f["sha256"],"version":f["version"]}]
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reviewed_mail_reply_sends_only_its_exact_file_once() {
    let (k, g, owner) = with_files().await;
    let input = reviewed_file_reply(&owner).await;
    let draft = owner.call("inbox.draft", input.clone()).await.unwrap();
    let check = json!({"draft_id":draft["id"],"key":input["key"]});
    let (_, before) = owner.facts("inbox.send", &input).await.unwrap();
    let (_, after) = owner.facts("inbox.send", &check).await.unwrap();
    assert_eq!(before.content, after.content);
    assert!(after.shown.iter().any(|s| s.text.contains("fees.pdf · v1")));
    for mut altered in [input.clone(), check.clone()] {
        altered["expect"] = input["expect"].clone();
        altered["expect"][0]["version"] = json!(2);
        assert!(owner.call("inbox.send", altered).await.is_err());
    }
    let mut old = input.clone();
    old["expect"] = json!([]);
    assert!(owner.call("inbox.send", old).await.is_err());
    assert!(g.sent.lock().unwrap().is_empty());
    for _ in 0..2 {
        assert_eq!(owner.call("inbox.send", check.clone()).await.unwrap()["state"], "sent");
    }
    assert_eq!(g.sent.lock().unwrap().len(), 1);
    let mime = mime_of(&g);
    assert!(mime.contains("fees.pdf"));
    assert!(
        mime.replace("\r\n", "").contains(&base64::engine::general_purpose::STANDARD.encode("price 125"))
    );
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn reply_files_reject_changed_versions_even_when_the_original_bytes_return() {
    let (k, g, owner) = with_files().await;
    let input = reviewed_file_reply(&owner).await;
    let draft = owner.call("inbox.draft", input.clone()).await.unwrap();
    let check = json!({"draft_id":draft["id"],"key":input["key"]});
    for fields in [json!({"withheld":"Private"}), json!({"draft":true}), json!({"missing":["contact"]})] {
        let mut mark = fields;
        mark["id"] = input["files"][0].clone();
        owner.call("files.mark", mark).await.unwrap();
        assert!(owner.call("inbox.send", check.clone()).await.is_err());
    }
    owner.call("files.mark", json!({"id":input["files"][0]})).await.unwrap();
    file(&owner, "quotes/fees.pdf", "not agreed").await;
    let (restored, _) = file(&owner, "quotes/fees.pdf", "price 125").await;
    assert_eq!(restored["sha256"], input["expect"][0]["sha256"]);
    assert_ne!(restored["version"], input["expect"][0]["version"]);
    assert!(owner.call("inbox.send", check.clone()).await.is_err());
    k.db()
        .write(|tx| {
            tx.execute(
                "UPDATE inbox_messages SET meta=json_remove(meta,'$.expect') WHERE id=?",
                [draft["id"].as_str().unwrap()],
            )?;
            Ok(())
        })
        .unwrap();
    assert!(owner.call("inbox.send", check).await.is_err());
    assert!(g.sent.lock().unwrap().is_empty());
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_incomplete_or_wrongly_addressed_file_selection_does_not_create_a_draft() {
    let (k, g, owner) = with_files().await;
    let input = reviewed_file_reply(&owner).await;
    let other = owner.call("workspaces.create", json!({"kind":"business","name":"Other"})).await.unwrap();
    let (foreign, _) =
        file(&k.ctx(chausar_kernel::Actor::Owner, other["id"].as_str()), "quotes/fees.pdf", "private").await;
    let foreign = json!({"id":foreign["id"],"name":foreign["name"],"path":foreign["path"],"sha256":foreign["sha256"],"version":foreign["version"]});
    let pin = &input["expect"][0];
    for change in [
        json!({"route":null}),
        json!({"to":"other@example.test"}),
        json!({"route":"different"}),
        json!({"reply_revision":null}),
        json!({"files":[pin["id"],pin["id"]],"expect":[pin,pin]}),
        json!({"files":[pin["id"],foreign["id"]]}),
        json!({"files":[foreign["id"]],"expect":[foreign]}),
        json!({"files":[foreign["id"],pin["id"]],"expect":[pin,foreign]}),
        json!({"attachments":[{"name":"unknown","mime":"text/plain","base64":"eA=="}]}),
    ] {
        let mut altered = input.clone();
        altered.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
        for op in ["inbox.draft", "inbox.send"] {
            assert!(owner.call(op, altered.clone()).await.is_err(), "{op} {altered:?}");
        }
    }
    let view = owner.call("inbox.thread", json!({"id":input["thread_id"]})).await.unwrap();
    assert_eq!(view["messages"].as_array().unwrap().len(), 1);
    k.db()
        .write(|tx| {
            tx.execute(
                "UPDATE inbox_threads SET group_chat=1 WHERE id=?",
                [input["thread_id"].as_str().unwrap()],
            )?;
            Ok(())
        })
        .unwrap();
    assert_eq!(
        owner.call("inbox.thread", json!({"id":input["thread_id"]})).await.unwrap()["can_attach_files"],
        false
    );
    assert!(owner.call("inbox.send", input).await.is_err());
    assert!(g.sent.lock().unwrap().is_empty());
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn quiet_hours_recheck_file_eligibility_before_sending() {
    for blocked in [true, false] {
        let (k, g, owner) = with_files().await;
        owner
            .call("inbox.settings_save", json!({"quiet_from":0,"quiet_to":23,"active_minutes":1}))
            .await
            .unwrap();
        k.clock().advance(3 * 3_600_000);
        let input = reviewed_file_reply(&owner).await;
        let held = owner.call("inbox.send", input.clone()).await.unwrap();
        assert_eq!(held["state"], "queued");
        if blocked {
            owner.call("files.mark", json!({"id":input["files"][0],"withheld":"Private"})).await.unwrap();
        }
        let due = held["scheduled_for"].as_i64().unwrap();
        k.clock().advance(due - k.now() + 1);
        testkit::eventually("queued reply reviewed", || {
            let state: String = k
                .db()
                .read(|db| {
                    Ok(db.query_row(
                        "SELECT state FROM inbox_outbox WHERE id=?",
                        [held["message"]["id"].as_str().unwrap()],
                        |r| r.get(0),
                    )?)
                })
                .unwrap();
            state == if blocked { "discarded" } else { "sent" }
        })
        .await;
        assert_eq!(g.sent.lock().unwrap().len(), usize::from(!blocked));
        k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_queued_file_reply_cannot_use_a_replaced_members_grant() {
    use chausar_kernel::{Actor, Role};
    let (g, url) = fixture().await;
    let k = testkit::kernel(vec![
        Box::new(chausar_server::ServerModule::default()),
        Box::new(chausar_connect::Connect::default()),
        Box::new(Outreach::default()),
        Box::new(chausar_files::FilesModule::default()),
    ])
    .await;
    sign_in(&k, "gmail", &url).await;
    let ws = testkit::first_workspace(&k);
    let owner = testkit::owner(&k);
    k.db().write(|tx|{
        tx.execute("INSERT INTO devices(id,name,role,token_hash,created_at,workspaces) VALUES('member','Mira','member','test',0,?)",[json!([ws]).to_string()])?;
        Ok(())
    }).unwrap();
    let teammate = k.ctx(Actor::Person { device_id: "member".into(), role: Role::Member }, Some(&ws));
    owner
        .call("inbox.settings_save", json!({"quiet_from":0,"quiet_to":23,"active_minutes":1}))
        .await
        .unwrap();
    k.clock().advance(3 * 3_600_000);
    let input = reviewed_file_reply(&owner).await;
    let held = teammate.call("inbox.send", input.clone()).await.unwrap();
    assert_eq!(held["state"], "queued");
    for role in ["viewer", "member"] {
        owner.call("devices.set_role", json!({"id":"member","role":role,"workspaces":[ws]})).await.unwrap();
    }
    k.clock().advance(held["scheduled_for"].as_i64().unwrap() - k.now() + 1);
    testkit::eventually("held attachment rejected", || {
        let state: String = k
            .db()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT state FROM inbox_outbox WHERE id=?",
                    [held["message"]["id"].as_str().unwrap()],
                    |r| r.get(0),
                )?)
            })
            .unwrap();
        state == "discarded"
    })
    .await;
    assert!(g.sent.lock().unwrap().is_empty());
    k.shutdown().await;
}
