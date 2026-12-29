//! Real inbox operations against the loopback IMAP and SMTP servers.
use super::{Box_, Outreach, connect, imap, kernel, smtp};
use chausar_connect::connection;
use chausar_kernel::{Ctx, Kernel, Ms, testkit};
use serde_json::{Value, json};
use std::sync::Arc;

struct Mailbox {
    id: String,
    server: Arc<Box_>,
}

impl Mailbox {
    async fn connect(ctx: &Ctx, address: &str) -> Self {
        let server = Arc::new(Box_::default());
        let (smtp_port, imap_port) = (smtp(server.clone()).await, imap(server.clone()).await);
        let id = connect(
            ctx,
            "mail",
            json!({
                "address": address, "imap_host": "127.0.0.1", "imap_port": imap_port.to_string(),
                "smtp_host": "127.0.0.1", "smtp_port": smtp_port.to_string(), "password": "app-pass",
            }),
            json!({"plain":true,"poll_seconds":5}),
        )
        .await;
        let mailbox = Self { id, server };
        mailbox.wait(ctx, 0).await;
        mailbox
    }

    async fn wait(&self, ctx: &Ctx, uid: usize) {
        testkit::eventually("the inbox cursor passed the fixture messages", || {
            ctx.read(|db| Ok(connection::cursor(db, &self.id)?.is_some_and(|v| v["last"] == json!(uid))))
                .unwrap()
        })
        .await;
    }

    fn stage(&self, raw: String, date: Option<String>) -> usize {
        let mut inbox = self.server.inbox.lock().unwrap();
        let uid = inbox.len() + 1;
        if let Some(date) = date {
            self.server.inbox_dates.lock().unwrap().insert(uid, date);
        }
        inbox.push(raw);
        uid
    }

    async fn poll(&self, k: &Kernel) {
        let uid = self.server.inbox.lock().unwrap().len();
        k.clock().advance(6_000);
        self.wait(&testkit::owner(k), uid).await;
    }
}

fn time(at: Ms) -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::from_timestamp_millis(at).unwrap()
}

fn date(at: Ms) -> String {
    format!("\"{}\"", time(at).format("%e-%b-%Y %H:%M:%S +0000"))
}

fn raw(parent: &str, id: &str, written: Ms, words: &str) -> String {
    format!(
        "From: Meera <meera@example.test>\r\nTo: shop@example.test\r\nSubject: Re: Quote\r\n\
         Message-ID: <{id}@example.test>\r\nIn-Reply-To: {parent}\r\nReferences: {parent}\r\n\
         Date: {}\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{words}\r\n",
        time(written).to_rfc2822()
    )
}

async fn send(ctx: &Ctx, input: Value) -> Value {
    let r = ctx.call("inbox.send", input).await.unwrap();
    assert_eq!(r["state"], "sent", "{r}");
    r["message"].clone()
}

async fn start(ctx: &Ctx, sent: &Value, kind: &str) -> Value {
    let view = view(ctx, sent).await;
    let offer = &view["watch_offer"];
    assert_eq!(offer["mailbox"], "shop@example.test", "{view}");
    assert_eq!(offer["recipient"], "meera@example.test", "{view}");
    assert_eq!(offer["subject"], "Quote", "{view}");
    ctx.call(
        "inbox.watch_reply",
        json!({
            "thread_id":sent["thread_id"],"waiting_on":sent["id"],"version":offer["version"],
            "kind":kind,"deadline":ctx.k.now()+60_000,
        }),
    )
    .await
    .unwrap()
}

async fn view(ctx: &Ctx, sent: &Value) -> Value {
    ctx.call("inbox.thread", json!({"id":sent["thread_id"]})).await.unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn approval_requires_the_exact_imap_reply_and_never_grants_permission() {
    let outreach = Outreach::default();
    let k = kernel(Some(outreach.clone())).await;
    let ctx = testkit::owner(&k);
    let office = Mailbox::connect(&ctx, "shop@example.test").await;
    let sent = send(
        &ctx,
        json!({"channel":"mail","to":"meera@example.test","subject":"Quote","text":"Please review","key":"first"}),
    )
    .await;
    let watch = start(&ctx, &sent, "approval").await;
    let parent = sent["external_id"].as_str().unwrap();
    let at = k.now() + 2_000;
    let good = raw(parent, "reply", at, "Approved.");
    let dated = Some(date(at));
    let other = Mailbox::connect(&ctx, "other@example.test").await;
    other.stage(good.replace("To: shop@", "To: other@"), dated.clone());
    let mut ambiguous = vec![
        good.replace("meera@example.test", "someone@example.test"),
        good.replace("To: shop@", "To: other@"),
        good.replace("Re: Quote", "Re: Different quote"),
        good.replace("Re: Quote", "Fwd: Quote"),
        good.replace("In-Reply-To: <", "In-Reply-To: <other-"),
        good.replace("References: <", "References: <other-"),
        good.replace("References: <", "References: unexpected words <"),
        good.replace("text/plain", "text/html"),
        raw(parent, "reply", at, "No, I don’t approve"),
        raw(parent, "reply", at, "Yes."),
        raw(parent, "reply", at, "Approved if you lower the price"),
        raw(parent, "reply", at, "Approved\r\n> Earlier words"),
        raw(parent, "reply", at, "---------- Forwarded message ----------\r\nApproved"),
        good.replace(
            "text/plain; charset=utf-8\r\n\r\nApproved.\r\n",
            "multipart/alternative; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\nApproved.\r\n\
             --b\r\nContent-Type: text/html\r\n\r\n<p>I do not approve</p>\r\n--b--\r\n",
        ),
        raw(parent, "reply", testkit::START - 1_000, "Approved"),
        raw(parent, "reply", at + 1_000, "Approved"),
    ];
    for header in [
        "From: Someone <someone@example.test>",
        "To: shop@example.test",
        "Cc: other@example.test",
        "Auto-Submitted: auto-replied",
        "Precedence: bulk",
        "X-Autoreply: yes",
        "Delivered-To: other@example.test",
        "X-Original-To: other@example.test",
        "Resent-From: meera@example.test",
        "X-Forwarded-For: meera@example.test",
        "X-Estimated-Size: yes",
        "X-Large: yes",
    ] {
        ambiguous.push(format!("{header}\r\n{good}"));
    }
    for (i, raw) in ambiguous.into_iter().enumerate() {
        office.stage(raw.replace("<reply@", &format!("<bad{i}@")), dated.clone());
    }
    office.stage(good.replace("<reply@", "<missing-date@"), None);
    office.stage(good.replace("<reply@", "<invalid-date@"), Some("\"unavailable\"".into()));
    office.stage(
        good.replace("<reply@", "<duplicate-date@"),
        Some(format!("{} INTERNALDATE {}", date(at), date(at))),
    );
    office.stage(good.replace("<reply@", "<old@"), Some(date(testkit::START - 1_000)));
    office.stage(good.replace("<reply@", "<future@"), Some(date(k.now() + 80_000)));
    let repeated = good.replace("<reply@", "<batch-copy@");
    office.stage(repeated.clone(), dated.clone());
    office.stage(repeated, dated.clone());
    let replay = good.replace("<reply@", "<later-copy@");
    office.stage(replay.replace("References: <", "References: <unrelated-"), dated.clone());
    office.poll(&k).await;
    other.wait(&ctx, 1).await;
    let waiting = view(&ctx, &sent).await;
    assert_eq!(waiting["reply_watches"][0]["state"], "watching", "{waiting}");
    assert_eq!(waiting["thread"]["remind_at"], watch["deadline"]);

    office.stage(replay, dated.clone());
    office.poll(&k).await;
    assert_eq!(view(&ctx, &sent).await["reply_watches"][0]["state"], "watching");

    let apparent_reply = raw(parent, "decisive", at, "मंज़ूर है।");
    let uid = office.stage(
        format!("Authentication-Results: mailbox.example.test; spf=pass smtp.mailfrom=meera@example.test; dmarc=pass header.from=example.test\r\n{apparent_reply}"),
        dated,
    );
    office.poll(&k).await;
    let matched = view(&ctx, &sent).await;
    assert_eq!(matched["reply_watches"][0]["state"], "matched", "{matched}");
    assert!(matched["thread"]["remind_at"].is_null());
    assert!(matched["messages"].as_array().unwrap().iter().any(|m| {
        m["external_id"] == format!("7:{uid}") && m["id"] == matched["reply_watches"][0]["matched_id"]
    }));
    crate::common::assert_sender_unverified(
        &k,
        &sent["thread_id"],
        &matched["reply_watches"][0]["matched_id"],
        "meera@example.test",
    );
    assert_eq!(office.server.sent.lock().unwrap().len(), 1);
    assert!(outreach.named("consent.record").is_empty());
    let approvals: i64 =
        ctx.read(|db| Ok(db.query_row("SELECT count(*) FROM approvals", [], |r| r.get(0))?)).unwrap();
    assert_eq!(approvals, 0);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn plain_imap_reply_links_to_the_watched_send_without_references() {
    let k = kernel(Some(Outreach::default())).await;
    let ctx = testkit::owner(&k);
    let office = Mailbox::connect(&ctx, "shop@example.test").await;
    let first = send(
        &ctx,
        json!({"channel":"mail","to":"meera@example.test","subject":"Quote","text":"First version","key":"first"}),
    )
    .await;
    k.clock().advance(1_000);
    let sent = send(&ctx, json!({"thread_id":first["thread_id"],"text":"New version","key":"second"})).await;
    let watch = start(&ctx, &sent, "reply").await;
    let at = k.now() + 2_000;
    let parent = sent["external_id"].as_str().unwrap();
    let direct =
        raw(parent, "direct", at, "No, please revise.").replace(&format!("References: {parent}\r\n"), "");
    let old = first["external_id"].as_str().unwrap();
    let previous = raw(old, "old-reply", at, "Thanks");
    office.stage(previous, Some(date(at)));
    office.poll(&k).await;
    assert_eq!(view(&ctx, &sent).await["thread"]["remind_at"], watch["deadline"]);

    let uid = office.stage(direct, Some(date(at)));
    office.poll(&k).await;
    let matched = view(&ctx, &sent).await;
    assert_eq!(matched["reply_watches"][0]["state"], "matched", "{matched}");
    assert!(matched["thread"]["remind_at"].is_null());
    assert!(matched["messages"].as_array().unwrap().iter().any(|m| {
        m["external_id"] == format!("7:{uid}") && m["id"] == matched["reply_watches"][0]["matched_id"]
    }));
    k.shutdown().await;
}

#[path = "refresh.rs"]
mod refresh;
