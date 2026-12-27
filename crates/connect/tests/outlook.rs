//! Outlook mail and calendar through a stand-in of Microsoft Graph and the Microsoft identity
//! platform: device-code sign-in (pending answered as HTTP 400, unlike GitHub), refresh after a
//! refused token, delta polling that files nothing old, sending as raw MIME, and calendar writes.

mod common;

use axum::body::Bytes;
use axum::extract::{Form, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use base64::Engine;
use chausar_kernel::{Code, Kernel, testkit};
use common::*;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Ms {
    url: Mutex<String>,
    polls: Mutex<u32>,
    refreshes: Mutex<u32>,
    token: Mutex<String>,
    sent: Mutex<Vec<String>>,
    mode: Mutex<&'static str>,
    reads: Mutex<u32>,
    entered: tokio::sync::Notify,
    release: tokio::sync::Notify,
    delta_calls: Mutex<u32>,
    staged_reply: Mutex<Option<(String, String)>>,
    created: Mutex<Vec<Value>>,
    prefer: Mutex<Vec<String>>,
}
type S = State<Arc<Ms>>;
type R = (StatusCode, axum::Json<Value>);

fn ok(m: &Ms, h: &HeaderMap) -> bool {
    let t = h.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or_default();
    t == format!("Bearer {}", m.token.lock().unwrap())
}
fn refused() -> R {
    (
        StatusCode::UNAUTHORIZED,
        axum::Json(
            json!({ "error": { "code": "InvalidAuthenticationToken", "message": "Lifetime validation failed, the token is expired." } }),
        ),
    )
}

async fn devicecode(Form(f): Form<HashMap<String, String>>) -> axum::Json<Value> {
    assert_eq!(f["client_id"], "11111111-2222-3333-4444-555555555555");
    assert!(f["scope"].contains("offline_access"), "stays signed in: {f:?}");
    axum::Json(
        json!({ "device_code": "ms-dev", "user_code": "F7KQ9XLM", "verification_uri": "https://microsoft.com/devicelogin", "expires_in": 900, "interval": 5, "message": "To sign in, use a web browser..." }),
    )
}
async fn token(State(m): S, Form(f): Form<HashMap<String, String>>) -> R {
    match f["grant_type"].as_str() {
        "urn:ietf:params:oauth:grant-type:device_code" => {
            let mut n = m.polls.lock().unwrap();
            *n += 1;
            if *n == 1 {
                // Microsoft says "not yet" with a 400.
                return (
                    StatusCode::BAD_REQUEST,
                    axum::Json(
                        json!({ "error": "authorization_pending", "error_description": "AADSTS70016: OAuth 2.0 device flow error. Authorization is pending." }),
                    ),
                );
            }
            *m.token.lock().unwrap() = "ms-at-1".into();
            (
                StatusCode::OK,
                axum::Json(
                    json!({ "token_type": "Bearer", "scope": "Mail.ReadWrite Mail.Send User.Read", "expires_in": 3599, "access_token": "ms-at-1", "refresh_token": "ms-rt-1" }),
                ),
            )
        }
        "refresh_token" => {
            assert_eq!(f["refresh_token"], "ms-rt-1");
            let mut n = m.refreshes.lock().unwrap();
            *n += 1;
            let t = format!("ms-at-r{n}");
            *m.token.lock().unwrap() = t.clone();
            (
                StatusCode::OK,
                axum::Json(
                    json!({ "token_type": "Bearer", "expires_in": 3599, "access_token": t, "refresh_token": "ms-rt-1" }),
                ),
            )
        }
        g => panic!("unexpected grant {g}"),
    }
}
async fn me(State(m): S, h: HeaderMap) -> R {
    if !ok(&m, &h) {
        return refused();
    }
    (
        StatusCode::OK,
        axum::Json(
            json!({ "id": if *m.mode.lock().unwrap()=="other"{"another"}else{"u-1"}, "displayName": "Asha Kumar", "mail": null, "userPrincipalName": "asha@looms.example.test" }),
        ),
    )
}
async fn delta(State(m): S, h: HeaderMap, Query(q): Query<HashMap<String, String>>) -> R {
    if !ok(&m, &h) {
        return refused();
    }
    let base = m.url.lock().unwrap().clone();
    *m.delta_calls.lock().unwrap() += 1;
    let link = |k: &str, v: &str| format!("{base}/me/mailFolders/inbox/messages/delta?{k}={v}");
    let item = |id: &str| json!({ "id": id, "conversationId": format!("conv-{id}"), "parentFolderId":"opaque-ID", "receivedDateTime": "2026-01-05T04:00:00Z" });
    (
        StatusCode::OK,
        axum::Json(match (q.get("$skiptoken"), q.get("$deltatoken")) {
            // The first pass spans two pages of old mail.
            (None, None) => json!({ "value": [item("old-1")], "@odata.nextLink": link("$skiptoken", "p2") }),
            (Some(_), _) => {
                json!({ "value": [item("old-2"), { "id": "gone", "@removed": { "reason": "deleted" } }], "@odata.deltaLink": link("$deltatoken", "d1") })
            }
            (_, Some(t)) if t == "d1" => {
                json!({ "value": [item("new-1"), { "id": "old-3", "@removed": { "reason": "changed" } }], "@odata.deltaLink": link("$deltatoken", "d2") })
            }
            (_, Some(t)) if t == "d2" => {
                let staged = m.staged_reply.lock().unwrap();
                let found = staged
                    .as_ref()
                    .map(|(_, date)| {
                        let mut reply = item("threaded");
                        reply["receivedDateTime"] = json!(date);
                        reply
                    })
                    .into_iter()
                    .collect::<Vec<_>>();
                json!({ "value": found, "@odata.deltaLink": link("$deltatoken", "d2") })
            }
            _ => json!({ "value": [], "@odata.deltaLink": link("$deltatoken", "d2") }),
        }),
    )
}
async fn raw(State(m): S, h: HeaderMap, Path((id, v)): Path<(String, String)>) -> Response {
    assert_eq!(v, "$value");
    if !ok(&m, &h) {
        return refused().into_response();
    }
    if id == "threaded" {
        let (message, _) = m.staged_reply.lock().unwrap().clone().unwrap();
        return (StatusCode::OK, message).into_response();
    }
    let mime = format!(
        "From: Ravi <ravi@example.test>\r\nTo: asha@looms.example.test\r\nSubject: Bulk order\r\nMessage-ID: <{id}@example.test>\r\nDate: Mon, 05 Jan 2026 09:30:00 +0530\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nCan you do forty sarees by March?\r\n"
    );
    (StatusCode::OK, mime).into_response()
}
async fn send_mail(State(m): S, h: HeaderMap, body: Bytes) -> Response {
    if !ok(&m, &h) {
        return refused().into_response();
    }
    assert_eq!(h.get("content-type").and_then(|v| v.to_str().ok()), Some("text/plain"));
    let mime = base64::engine::general_purpose::STANDARD.decode(&body).expect("base64 MIME");
    m.sent.lock().unwrap().push(String::from_utf8(mime).unwrap());
    if *m.mode.lock().unwrap() == "lost" {
        return StatusCode::BAD_GATEWAY.into_response();
    }
    StatusCode::ACCEPTED.into_response()
}
async fn sent_items(State(m): S, h: HeaderMap, Query(q): Query<HashMap<String, String>>) -> R {
    if !ok(&m, &h) {
        return refused();
    }
    let f = &q["$filter"];
    assert!(f.starts_with("internetMessageId eq '<"), "{f}");
    let mid = f.trim_start_matches("internetMessageId eq '").trim_end_matches('\'');
    assert_eq!(q["$top"], "2");
    assert_eq!(q["$select"], "id,conversationId,isDraft,internetMessageId,internetMessageHeaders");
    *m.reads.lock().unwrap() += 1;
    let mode = *m.mode.lock().unwrap();
    if mode == "slow" {
        m.entered.notify_one();
        m.release.notified().await;
    }
    if mode == "busy" {
        return (StatusCode::TOO_MANY_REQUESTS, axum::Json(json!({"error":"private detail"})));
    }
    let found = m.sent.lock().unwrap().iter().any(|s| s.contains(mid));
    let mut item = json!({"id":"sent-1","conversationId":"conv-new-1","isDraft":false,"internetMessageId":mid,"internetMessageHeaders":[{"name":"mEsSaGe-Id","value":mid},{"name":"Subject","value":"private detail"}]});
    match mode {
        "rewrite" => item["internetMessageId"] = json!("<new@example.test>"),
        "other_header" => item["internetMessageHeaders"][0]["value"] = json!("<new@example.test>"),
        "missing_header" => item["internetMessageHeaders"] = json!([]),
        "two_headers" => item["internetMessageHeaders"][1] = json!({"name":"Message-ID","value":mid}),
        "draft" => item["isDraft"] = json!(true),
        "gone" => item["@removed"] = json!({}),
        "empty_id" => item["id"] = json!(""),
        _ => {}
    }
    let data = match mode {
        "missing" => json!({"value":[]}),
        "more" => json!({"value":[item],"@odata.nextLink":"redacted"}),
        "many" => json!({"value":[item,item]}),
        _ if !found => json!({"value":[]}),
        _ => json!({"value":[item]}),
    };
    (StatusCode::OK, axum::Json(data))
}
async fn calendars(State(m): S, h: HeaderMap) -> R {
    if !ok(&m, &h) {
        return refused();
    }
    (
        StatusCode::OK,
        axum::Json(json!({ "value": [
        { "id": "cal-1", "name": "Calendar", "isDefaultCalendar": true, "canEdit": true, "hexColor": "" },
        { "id": "cal-2", "name": "Holidays", "isDefaultCalendar": false, "canEdit": false, "hexColor": "#ff8c00" },
    ] })),
    )
}
async fn view(
    State(m): S,
    h: HeaderMap,
    Path(cal): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> R {
    if !ok(&m, &h) {
        return refused();
    }
    if cal == "cal-x" {
        return (
            StatusCode::NOT_FOUND,
            axum::Json(
                json!({"error":{"code":"ErrorItemNotFound","message":"The specified object was not found in the store."}}),
            ),
        );
    }
    assert_eq!(cal, "cal-1");
    assert!(q.contains_key("startDateTime") && q.contains_key("endDateTime"));
    m.prefer.lock().unwrap().push(h.get("prefer").and_then(|v| v.to_str().ok()).unwrap_or_default().into());
    (
        StatusCode::OK,
        axum::Json(json!({ "value": [{
        "id": "ev-1", "subject": "Dye supplier", "bodyPreview": "Bring swatches", "isAllDay": false, "isCancelled": false, "showAs": "busy",
        "start": { "dateTime": "2026-01-05T05:30:00.0000000", "timeZone": "UTC" }, "end": { "dateTime": "2026-01-05T06:30:00.0000000", "timeZone": "UTC" },
        "location": { "displayName": "" }, "originalStartTimeZone": "India Standard Time",
        "attendees": [{ "emailAddress": { "address": "meera@example.test" }, "type": "required" }]
    }] })),
    )
}
async fn create_event(State(m): S, h: HeaderMap, Path(cal): Path<String>, b: axum::Json<Value>) -> R {
    if !ok(&m, &h) {
        return refused();
    }
    assert_eq!(cal, "cal-1");
    m.created.lock().unwrap().push(b.0.clone());
    (
        StatusCode::CREATED,
        axum::Json(json!({ "id": "ev-new", "webLink": "https://outlook.office365.com/owa/?itemid=ev-new" })),
    )
}
async fn event(State(m): S, h: HeaderMap, Path(id): Path<String>) -> Response {
    if !ok(&m, &h) {
        return refused().into_response();
    }
    if id == "ev-gone" {
        return (StatusCode::NOT_FOUND, axum::Json(json!({ "error": { "code": "ErrorItemNotFound", "message": "The specified object was not found in the store." } }))).into_response();
    }
    StatusCode::NO_CONTENT.into_response()
}

async fn fixture() -> (Kernel, Arc<Ms>, String) {
    let m = Arc::new(Ms::default());
    let url = serve(
        axum::Router::new()
            .route("/oauth/devicecode", post(devicecode))
            .route("/oauth/token", post(token))
            .route("/me", get(me))
            .route("/me/mailFolders/inbox/messages/delta", get(delta))
            .route("/me/messages/{id}/{v}", get(raw))
            .route("/me/sendMail", post(send_mail))
            .route("/me/mailFolders/sentitems/messages", get(sent_items))
            .route("/me/calendars", get(calendars))
            .route("/me/calendars/{cal}/calendarView", get(view))
            .route("/me/calendars/{cal}/events", post(create_event))
            .route("/me/events/{id}", axum::routing::delete(event).patch(event))
            .with_state(m.clone()),
    )
    .await;
    *m.url.lock().unwrap() = url.clone();
    (kernel(Some(Outreach::default())).await, m, url)
}

async fn sign_in(k: &Kernel, m: &Ms, url: &str, connector: &str) -> String {
    let owner = testkit::owner(k);
    let config = json!({
        "base_url": url, "poll_seconds": 5,
        "oauth": { "device_url": format!("{url}/oauth/devicecode"), "token_url": format!("{url}/oauth/token") },
    });
    let step = owner
        .call(
            "connections.start",
            json!({ "connector": connector, "method": "device_code", "config": config }),
        )
        .await
        .unwrap();
    let id = step["connection_id"].as_str().unwrap().to_string();
    let step = owner
        .call(
            "connections.finish",
            json!({ "connection_id": id, "values": { "client_id": "11111111-2222-3333-4444-555555555555" } }),
        )
        .await
        .unwrap();
    assert_eq!(step["step"], "device", "{step}");
    assert_eq!(step["user_code"], "F7KQ9XLM");
    let start = *m.polls.lock().unwrap();
    k.clock().advance(5_000);
    testkit::eventually("pending", || *m.polls.lock().unwrap() == start + 1).await;
    k.clock().advance(5_000);
    testkit::eventually("ready", || {
        futures::executor::block_on(owner.call("connections.get", json!({ "id": id }))).unwrap()["state"]
            == "ready"
    })
    .await;
    id
}

fn inbox(k: &Kernel) -> Vec<String> {
    k.db()
        .read(|c| {
            let mut q = c.prepare("SELECT text FROM inbox_messages ORDER BY rowid")?;
            let rows = q.query_map([], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn outlook_mail_signs_in_with_a_code_files_only_new_mail_and_sends_mime() {
    let (k, m, url) = fixture().await;
    let owner = testkit::owner(&k);
    let id = sign_in(&k, &m, &url, "outlook").await;
    let c = owner.call("connections.get", json!({ "id": id })).await.unwrap();
    assert_eq!(c["account"]["email"], "asha@looms.example.test", "falls back to the sign-in name: {c}");

    // Priming walks both pages of old mail and files none of it; the next look files the new one.
    for _ in 0..4 {
        k.clock().advance(10_000);
        tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
    }
    testkit::eventually("new mail", || !inbox(&k).is_empty()).await;
    assert!(*m.delta_calls.lock().unwrap() >= 3);
    let texts = inbox(&k);
    assert_eq!(texts.len(), 1, "old mail is never filed: {texts:?}");
    assert!(texts[0].contains("forty sarees"));
    let threads = owner.call("inbox.threads", json!({})).await.unwrap();
    let view = owner.call("inbox.thread", json!({"id":threads[0]["id"]})).await.unwrap();
    assert_eq!(view["messages"][0]["meta"]["folder_ids"], json!(["inbox", "opaque-ID"]));

    // Sending: raw MIME, base64, as the connected address; found again by Message-ID.
    owner
        .call("outlook.send", json!({ "to": "ravi@example.test", "bcc": "private@example.test", "subject": "Re: Bulk order", "text": "Yes, by the 10th.", "message_id": "<c-1@chausar.local>" }))
        .await
        .unwrap();
    let mime = m.sent.lock().unwrap()[0].clone();
    assert!(mime.contains("To: <ravi@example.test>"), "{mime}");
    assert!(mime.contains("Bcc: <private@example.test>"), "{mime}");
    assert_eq!(mime.matches("private@example.test").count(), 1);
    assert!(mime.contains("asha@looms.example.test"), "{mime}");
    assert!(mime.contains("Message-ID: <c-1@chausar.local>"), "{mime}");
    let f = owner.call("outlook.find_sent", json!({ "message_id": "c-1@chausar.local" })).await.unwrap();
    assert_eq!(f["id"], "sent-1");

    // The token is refused: one refresh, then the call goes through.
    *m.token.lock().unwrap() = "rotated-elsewhere".into();
    let f = owner.call("outlook.find_sent", json!({ "message_id": "c-1@chausar.local" })).await;
    assert!(f.is_ok(), "{f:?}");
    assert_eq!(*m.refreshes.lock().unwrap(), 1);
    let sent = owner
        .call(
            "inbox.send",
            json!({
                "channel": "outlook", "to": "ravi@example.test", "subject": "Quote", "text": "Please review",
                "key": "threaded-reply",
            }),
        )
        .await
        .unwrap();
    assert_eq!(sent["state"], "sent");
    let parent = sent["message"]["meta"]["message_id"].as_str().unwrap();
    let at = chrono::DateTime::from_timestamp_millis(k.now() + 2000).unwrap();
    let message = format!(
        "Authentication-Results: protection.outlook.com; spf=pass smtp.mailfrom=ravi@example.test; dmarc=pass header.from=example.test\r\n\
         From: Ravi <ravi@example.test>\r\nTo: asha@looms.example.test\r\nSubject: Re: Quote\r\n\
         Message-ID: <threaded@example.test>\r\nIn-Reply-To: {parent}\r\nReferences: {parent}\r\nDate: {}\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\r\nYes\r\n",
        at.to_rfc2822(),
    );
    *m.staged_reply.lock().unwrap() = Some((message, at.to_rfc3339()));
    k.clock().advance(10_000);
    testkit::eventually("the threaded reply arrived", || inbox(&k).iter().any(|t| t.trim() == "Yes")).await;
    let (thread, reply): (String, String) = owner
        .read(|db| {
            Ok(db.query_row(
                "SELECT thread_id, id FROM inbox_messages WHERE external_id='threaded'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?)
        })
        .unwrap();
    let opened = owner.call("inbox.thread", json!({"id":thread})).await.unwrap();
    let incoming = &opened["messages"][0];
    assert_eq!(incoming["meta"]["in_reply_to"], parent);
    assert!(incoming["meta"]["outlook_received_at"].is_null());
    assert_sender_unverified(&k, &json!(thread), &json!(reply), "ravi@example.test");
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn outlook_calendar_reads_in_utc_and_writes_wall_time_with_zone() {
    let (k, m, url) = fixture().await;
    let owner = testkit::owner(&k);
    sign_in(&k, &m, &url, "outlook_calendar").await;
    let cals = owner.call("outlook_calendar.calendars", json!({})).await.unwrap();
    assert_eq!(cals["calendars"][0]["primary"], true);
    assert_eq!(cals["calendars"][1]["writable"], false);
    assert_eq!(cals["calendars"][0]["color"], Value::Null, "an empty colour is no colour");

    let ev = owner
        .call(
            "outlook_calendar.events",
            json!({ "calendar_id": "cal-1", "from": testkit::START, "to": testkit::START + 86_400_000 }),
        )
        .await
        .unwrap();
    assert_eq!(m.prefer.lock().unwrap()[0], "outlook.timezone=\"UTC\"");
    let e = &ev["events"][0];
    assert_eq!(e["title"], "Dye supplier");
    // 05:30 UTC on 5 January 2026.
    assert_eq!(e["start_at"], 1_767_591_000_000i64);
    assert_eq!(e["attendees"], json!(["meera@example.test"]));
    assert_eq!(e["location"], Value::Null);

    let event = json!({ "external_id": "", "title": "Fitting", "start_at": 1_767_591_000_000i64, "end_at": 1_767_592_800_000i64, "timezone": "Asia/Kolkata", "attendees": ["meera@example.test"] });
    let r = owner
        .call("outlook_calendar.create_event", json!({ "calendar_id": "cal-1", "event": event }))
        .await
        .unwrap();
    assert_eq!(r["external_id"], "ev-new");
    let body = m.created.lock().unwrap()[0].clone();
    // Graph takes local wall time plus the zone: 05:30 UTC is 11:00 in Kolkata.
    assert_eq!(body["start"], json!({ "dateTime": "2026-01-05T11:00:00", "timeZone": "Asia/Kolkata" }));
    assert_eq!(
        body["attendees"][0],
        json!({ "emailAddress": { "address": "meera@example.test" }, "type": "required" })
    );

    let r = owner
        .call("outlook_calendar.delete_event", json!({ "calendar_id": "cal-1", "external_id": "ev-gone" }))
        .await
        .unwrap();
    assert_eq!(r["already"], true, "cancelling something already gone is done, not an error");
    owner
        .call("outlook_calendar.delete_event", json!({ "calendar_id": "cal-1", "external_id": "ev-1" }))
        .await
        .unwrap();
    let e =
        owner.call("outlook_calendar.events", json!({ "calendar_id": "cal-x", "from": 0, "to": 1 })).await;
    let error = e.unwrap_err();
    assert_eq!(error.code, Code::NotFound);
    assert_eq!(
        error.message,
        "Outlook calendar could not find that. Outlook calendar said: The specified object was not found in the store."
    );
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn sent_items_proves_one_attempt_only_and_keeps_unknown_results_open() {
    let (k, m, url) = fixture().await;
    let c = testkit::owner(&k);
    sign_in(&k, &m, &url, "outlook").await;
    *m.mode.lock().unwrap() = "lost";
    let draft = json!({"to":"guest@example.test","channel":"outlook","subject":"Planning","text":"See you then.","key":"one"});
    let err = c.call("inbox.send", draft.clone()).await.unwrap_err();
    assert_eq!(err.code, Code::Uncertain, "{err:?}");
    let t = c.call("inbox.threads", json!({"channel":"outlook","delivery_issue":true})).await.unwrap();
    let thread = json!({"id":t[0]["id"]});
    let view = c.call("inbox.thread", thread.clone()).await.unwrap();
    let offered = &view["sent_checks"][0];
    assert_eq!(offered["account"], "asha@looms.example.test");
    let input = json!({"message_id":offered["message_id"],"version":offered["version"]});
    let op = "inbox.check_sent";
    assert_eq!(c.call("inbox.check_gmail", input.clone()).await.unwrap_err().code, Code::Conflict);
    *m.mode.lock().unwrap() = "other";
    assert_eq!(c.call(op, input.clone()).await.unwrap_err().code, Code::Conflict);
    assert_eq!(*m.reads.lock().unwrap(), 0);
    for mode in [
        "missing",
        "more",
        "many",
        "rewrite",
        "other_header",
        "missing_header",
        "two_headers",
        "draft",
        "gone",
        "empty_id",
        "busy",
    ] {
        *m.mode.lock().unwrap() = mode;
        let err = c.call(op, input.clone()).await.unwrap_err();
        assert_eq!(
            err.code,
            if mode == "busy" { Code::RateLimited } else { Code::Uncertain },
            "{mode} {err:?}"
        );
        assert!(!err.message.contains("private detail"));
        let next = c.call("inbox.thread", thread.clone()).await.unwrap();
        assert_eq!(next["sent_checks"], view["sent_checks"], "{mode}");
        assert_eq!(c.call("inbox.send", draft.clone()).await.unwrap_err().code, Code::Uncertain);
    }
    *m.mode.lock().unwrap() = "slow";
    let alter = async {
        m.entered.notified().await;
        assert_eq!(c.call(op, input.clone()).await.unwrap_err().code, Code::Conflict);
        c.write(|tx| {
            tx.execute("UPDATE receipts SET attempts=attempts+1 WHERE tool='outlook.send'", [])?;
            Ok(())
        })
        .unwrap();
        m.release.notify_one();
    };
    let stale = tokio::time::timeout(std::time::Duration::from_secs(8), async {
        tokio::join!(c.call(op, input.clone()), alter).0
    })
    .await
    .unwrap();
    assert_eq!(stale.unwrap_err().code, Code::Conflict);
    *m.mode.lock().unwrap() = "ok";
    assert_eq!(c.call(op, input.clone()).await.unwrap_err().code, Code::Conflict);
    let now = c.call("inbox.thread", thread).await.unwrap();
    let result = c
        .call(op, json!({"message_id":offered["message_id"],"version":now["sent_checks"][0]["version"]}))
        .await
        .unwrap();
    assert_eq!(result["delivery"], "sent");
    assert_eq!(result["external_id"], "sent-1");
    let r = c.call("receipts.get", json!({"id":result["receipt_id"]})).await.unwrap();
    assert_eq!(r["state"], "confirmed");
    assert_eq!(r["response"], json!({"id":"sent-1","thread":"conv-new-1"}));
    assert_eq!(c.call("inbox.send", draft).await.unwrap()["state"], "sent");
    assert_eq!(m.sent.lock().unwrap().len(), 1);
    k.shutdown().await;
}
