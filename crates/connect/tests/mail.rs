//! IMAP and SMTP against tiny local servers speaking the wire protocol: sign-in, a new message
//! filed once across polls, a reply with dot-stuffing and our Message-ID, and a connection that
//! drops after the end of DATA reported as unclear and found later in Sent.

mod common;

use chausar_kernel::{Code, testkit};
use common::*;
use serde_json::json;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

#[derive(Default)]
struct Box_ {
    inbox: Mutex<Vec<String>>,
    sent: Mutex<Vec<String>>,
    received: Mutex<Vec<String>>,
    drop_after_data: Mutex<bool>,
}

async fn smtp(b: Arc<Box_>) -> u16 {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let (s, _) = l.accept().await.unwrap();
            let b = b.clone();
            tokio::spawn(async move {
                let (r, mut w) = s.into_split();
                let mut r = BufReader::new(r);
                w.write_all(b"220 fixture ESMTP\r\n").await.unwrap();
                let mut line = String::new();
                loop {
                    line.clear();
                    if r.read_line(&mut line).await.unwrap_or(0) == 0 {
                        return;
                    }
                    let cmd = line.trim_end().to_string();
                    let reply: &[u8] = if cmd.starts_with("EHLO") {
                        b"250-fixture\r\n250 AUTH PLAIN\r\n"
                    } else if cmd.starts_with("AUTH PLAIN") {
                        use base64::Engine;
                        let t = base64::engine::general_purpose::STANDARD.decode(cmd[11..].trim()).unwrap();
                        if t == b"\0shop@example.test\0app-pass" { b"235 ok\r\n" } else { b"535 no\r\n" }
                    } else if cmd == "DATA" {
                        w.write_all(b"354 go\r\n").await.unwrap();
                        let mut data = String::new();
                        loop {
                            let mut l2 = String::new();
                            r.read_line(&mut l2).await.unwrap();
                            if l2 == ".\r\n" {
                                break;
                            }
                            data.push_str(&l2);
                        }
                        b.received.lock().unwrap().push(data.clone());
                        b.sent.lock().unwrap().push(data);
                        if *b.drop_after_data.lock().unwrap() {
                            return;
                        }
                        b"250 queued\r\n"
                    } else if cmd == "QUIT" {
                        b"221 bye\r\n"
                    } else {
                        b"250 ok\r\n"
                    };
                    w.write_all(reply).await.unwrap();
                }
            });
        }
    });
    port
}

async fn imap(b: Arc<Box_>) -> u16 {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let (s, _) = l.accept().await.unwrap();
            let b = b.clone();
            tokio::spawn(async move {
                let (r, mut w) = s.into_split();
                let mut r = BufReader::new(r);
                w.write_all(b"* OK fixture ready\r\n").await.unwrap();
                let mut folder = String::new();
                loop {
                    let mut line = String::new();
                    if r.read_line(&mut line).await.unwrap_or(0) == 0 {
                        return;
                    }
                    let (tag, cmd) = line.trim_end().split_once(' ').unwrap();
                    let mut out = String::new();
                    if cmd.starts_with("LOGIN") {
                        if !cmd.contains("\"app-pass\"") {
                            w.write_all(format!("{tag} NO [AUTHENTICATIONFAILED] bad\r\n").as_bytes())
                                .await
                                .unwrap();
                            continue;
                        }
                    } else if cmd.starts_with("LIST") {
                        out.push_str("* LIST (\\HasNoChildren) \"/\" INBOX\r\n* LIST (\\HasNoChildren \\Sent) \"/\" \"Sent Mail\"\r\n");
                    } else if let Some(f) = cmd.strip_prefix("EXAMINE ") {
                        folder = f.trim_matches('"').to_string();
                        let n = b.inbox.lock().unwrap().len();
                        out.push_str(&format!(
                            "* {n} EXISTS\r\n* OK [UIDVALIDITY 7] ok\r\n* OK [UIDNEXT {}] ok\r\n",
                            n + 1
                        ));
                    } else if cmd.starts_with("UID SEARCH HEADER Message-ID") {
                        let id = cmd.rsplit(' ').next().unwrap().trim_matches('"');
                        let hit =
                            folder == "Sent Mail" && b.sent.lock().unwrap().iter().any(|m| m.contains(id));
                        out.push_str(if hit { "* SEARCH 9\r\n" } else { "* SEARCH\r\n" });
                    } else if let Some(range) = cmd.strip_prefix("UID FETCH ") {
                        let (from, to) = range.split(' ').next().unwrap().split_once(':').unwrap();
                        let (from, to): (usize, usize) = (from.parse().unwrap(), to.parse().unwrap());
                        let inbox = b.inbox.lock().unwrap().clone();
                        for uid in from..=to.min(inbox.len()) {
                            let m = &inbox[uid - 1];
                            out.push_str(&format!(
                                "* {uid} FETCH (UID {uid} BODY[] {{{}}}\r\n{m})\r\n",
                                m.len()
                            ));
                        }
                    }
                    out.push_str(&format!("{tag} OK done\r\n"));
                    w.write_all(out.as_bytes()).await.unwrap();
                    if cmd == "LOGOUT" {
                        return;
                    }
                }
            });
        }
    });
    port
}

#[tokio::test(flavor = "multi_thread")]
async fn imap_and_smtp_read_reply_and_never_send_twice() {
    let b = Arc::new(Box_::default());
    let (sp, ip) = (smtp(b.clone()).await, imap(b.clone()).await);
    let k = kernel(Some(Outreach::default())).await;
    let ctx = testkit::owner(&k);
    let values = json!({ "address": "shop@example.test", "imap_host": "127.0.0.1", "imap_port": ip.to_string(), "smtp_host": "127.0.0.1", "smtp_port": sp.to_string(), "password": "app-pass" });
    connect(&ctx, "mail", values, json!({ "plain": true, "poll_seconds": 5 })).await;

    // First poll records the starting point; mail arriving after it is filed, once.
    testkit::eventually("first poll", || {
        k.db()
            .read(|c| {
                Ok(c.query_row(
                    "SELECT cursor IS NOT NULL FROM connections WHERE connector='mail'",
                    [],
                    |r| r.get::<_, bool>(0),
                )?)
            })
            .unwrap()
    })
    .await;
    b.inbox.lock().unwrap().push("From: Meera <meera@example.test>\r\nTo: shop@example.test\r\nSubject: Cake order\r\nMessage-ID: <m1@example.test>\r\nDate: Mon, 05 Jan 2026 04:00:00 +0000\r\n\r\nCan I order a cake for Friday?\r\n".into());
    let mut threads = json!([]);
    for _ in 0..40 {
        k.clock().advance(6_000);
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        threads = ctx.call("inbox.threads", json!({ "channel": "mail" })).await.unwrap();
        if !threads.as_array().unwrap().is_empty() {
            // One more poll: the same message must not be filed again.
            k.clock().advance(6_000);
            tokio::time::sleep(std::time::Duration::from_millis(1_200)).await;
            break;
        }
    }
    assert_eq!(threads.as_array().unwrap().len(), 1, "{threads}");
    let t = threads[0]["id"].as_str().unwrap().to_string();
    let view = ctx.call("inbox.thread", json!({ "id": t })).await.unwrap();
    assert_eq!(view["messages"].as_array().unwrap().len(), 1);
    assert_eq!(view["person"]["name"], "Meera");

    // Reply: threaded headers, dot-stuffed body.
    let r = ctx
        .call("inbox.send", json!({ "thread_id": t, "text": "Yes.\n.\nWhich flavour?", "key": "r1" }))
        .await
        .unwrap();
    assert_eq!(r["state"], "sent", "{r}");
    let data = b.received.lock().unwrap()[0].clone();
    assert!(data.contains("In-Reply-To: <m1@example.test>"), "{data}");
    assert!(data.contains("\r\n..\r\n"), "a lone dot is doubled: {data}");
    assert!(data.contains("Subject: Re: Cake order"), "{data}");

    // The server takes the message and then the line drops: unclear, not repeated.
    *b.drop_after_data.lock().unwrap() = true;
    let e = ctx
        .call("inbox.send", json!({ "thread_id": t, "text": "Chocolate is ready.", "key": "r2" }))
        .await
        .unwrap_err();
    assert_eq!(e.code, Code::Uncertain, "{e:?}");
    let again = ctx
        .call("inbox.send", json!({ "thread_id": t, "text": "Chocolate is ready.", "key": "r2" }))
        .await
        .unwrap_err();
    assert_eq!(again.code, Code::Uncertain);
    assert_eq!(b.received.lock().unwrap().len(), 2);
    // Look in Sent by Message-ID and settle it.
    let view = ctx.call("inbox.thread", json!({ "id": t })).await.unwrap();
    let unclear = view["messages"].as_array().unwrap().iter().find(|m| m["delivery"] == "uncertain").unwrap()
        ["id"]
        .as_str()
        .unwrap()
        .to_string();
    let m = ctx.call("inbox.check_sent", json!({ "message_id": unclear })).await.unwrap();
    assert_eq!(m["delivery"], "sent", "{m}");

    // A wrong password is a repair, not a crash.
    let bad = json!({ "address": "shop@example.test", "imap_host": "127.0.0.1", "imap_port": ip.to_string(), "smtp_host": "127.0.0.1", "smtp_port": sp.to_string(), "password": "nope" });
    let step = ctx
        .call("connections.start", json!({ "connector": "mail", "config": { "plain": true } }))
        .await
        .unwrap();
    let done = ctx
        .call("connections.finish", json!({ "connection_id": step["connection_id"], "values": bad }))
        .await;
    let state = match done {
        Ok(v) => v["connection"]["state"].clone(),
        Err(e) => json!(format!("{:?}", e.code)),
    };
    assert!(state == "needs_attention" || state == "AuthRequired", "{state}");
    k.shutdown().await;
}

/// A mail server on a port that is not encrypted from the first byte, which keeps all it hears.
async fn unwrapped(
    greeting: &'static str,
    capability: &'static str,
    starttls: &'static str,
) -> (u16, Arc<Mutex<String>>) {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    let heard = Arc::new(Mutex::new(String::new()));
    let h = heard.clone();
    tokio::spawn(async move {
        loop {
            let (s, _) = l.accept().await.unwrap();
            let h = h.clone();
            tokio::spawn(async move {
                let (r, mut w) = s.into_split();
                let mut r = BufReader::new(r);
                let _ = w.write_all(format!("* {greeting}\r\n").as_bytes()).await;
                loop {
                    let mut line = vec![];
                    if r.read_until(b'\n', &mut line).await.unwrap_or(0) == 0 {
                        return;
                    }
                    let line = String::from_utf8_lossy(&line).to_string();
                    h.lock().unwrap().push_str(&line);
                    let Some((tag, cmd)) = line.trim_end().split_once(' ') else { continue };
                    let out = match cmd {
                        "CAPABILITY" => format!("* CAPABILITY IMAP4rev1 {capability}\r\n{tag} OK done\r\n"),
                        "STARTTLS" => format!("{tag} {starttls}\r\n"),
                        _ => format!("{tag} OK done\r\n"),
                    };
                    let _ = w.write_all(out.as_bytes()).await;
                }
            });
        }
    });
    (port, heard)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_password_is_never_said_before_the_connection_is_encrypted() {
    let k = kernel(Some(Outreach::default())).await;
    let ctx = testkit::owner(&k);
    for (case, greeting, capability, starttls) in [
        ("no encryption offered", "OK ready", "AUTH=PLAIN", "BAD unknown"),
        ("the offer is hidden by greeting as signed in", "PREAUTH ready", "", "BAD already signed in"),
        ("offered, then refused", "OK ready", "STARTTLS", "NO not now"),
        ("agreed to, then no encryption follows", "OK ready", "STARTTLS", "OK begin"),
        ("only something that looks like it", "OK ready", "XSTARTTLS NOSTARTTLS", "OK begin"),
    ] {
        let (port, heard) = unwrapped(greeting, capability, starttls).await;
        let values = json!({ "address": "shop@example.test", "imap_host": "127.0.0.1", "imap_port": port.to_string(), "smtp_host": "127.0.0.1", "smtp_port": "465", "password": "s3cret-pass" });
        let step = ctx.call("connections.start", json!({ "connector": "mail", "config": {} })).await.unwrap();
        let done = tokio::time::timeout(
            std::time::Duration::from_secs(30),
            ctx.call(
                "connections.finish",
                json!({ "connection_id": step["connection_id"], "values": values }),
            ),
        )
        .await
        .unwrap_or_else(|_| Err(chausar_kernel::Error::invalid("still waiting")));
        assert!(done.as_ref().map_or(true, |v| v["connection"]["state"] != "connected"), "{case}: {done:?}");
        let heard = heard.lock().unwrap().clone();
        assert!(!heard.contains("LOGIN") && !heard.contains("s3cret"), "{case}: {heard}");
        assert!(heard.contains("CAPABILITY"), "{case}: it was asked what it offers");
    }
    k.shutdown().await;
}
