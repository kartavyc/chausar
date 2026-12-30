//! IMAP and SMTP against tiny local servers speaking the wire protocol: sign-in, a new message
//! filed once across polls, a reply with dot-stuffing and our Message-ID, and a connection that
//! drops after the end of DATA reported as unclear and found later in Sent.

#[path = "mail/agent_send.rs"]
mod agent_send;
mod common;
#[path = "mail/owner_cc.rs"]
mod owner_cc;
#[path = "mail/recovery.rs"]
mod recovery;
#[path = "mail/reply_watch.rs"]
mod reply_watch;

use chausar_kernel::{Code, testkit};
use common::*;
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

#[derive(Default)]
struct Box_ {
    inbox: Mutex<Vec<String>>,
    validity: Mutex<Option<u32>>,
    inbox_dates: Mutex<BTreeMap<usize, String>>,
    sent: Mutex<Vec<String>>,
    received: Mutex<Vec<String>>,
    envelope: Mutex<Vec<String>>,
    drop_after_data: Mutex<bool>,
    refuse_login: Mutex<bool>,
    check: Mutex<&'static str>,
    entered: tokio::sync::Notify,
    release: tokio::sync::Notify,
    reads: Mutex<Vec<String>>,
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
                        if !*b.refuse_login.lock().unwrap() && t == b"\0shop@example.test\0app-pass" {
                            b"235 ok\r\n"
                        } else {
                            b"535 no\r\n"
                        }
                    } else if let Some(recipient) = cmd.strip_prefix("RCPT TO:") {
                        b.envelope.lock().unwrap().push(recipient.to_string());
                        b"250 ok\r\n"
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

/// What the server says about one message in INBOX. A message with `X-Large` is only its headers here:
/// it has a text, a file and another text, and there is nothing to give to whoever asks for the file.
fn fetched(uid: usize, m: &str, items: &str, date: Option<&str>) -> String {
    let large = m.contains("X-Large:");
    let section = |name: &str, s: &str| {
        let date = date.filter(|_| name.is_empty()).map_or(String::new(), |d| format!("INTERNALDATE {d} "));
        format!("* {uid} FETCH (UID {uid} {date}BODY[{name}]<0> {{{}}}\r\n{s})\r\n", s.len())
    };
    let item = items.trim_matches(['(', ')']).trim_start_matches("UID ");
    match item.split("<0.").next().unwrap() {
        "RFC822.SIZE" => {
            let size = if large { 9_000_000 } else { m.len() + usize::from(m.contains("X-Estimated-Size:")) };
            format!("* {uid} FETCH (UID {uid} RFC822.SIZE {size})\r\n")
        }
        "INTERNALDATE BODY.PEEK[]" if !large => section("", m),
        "BODY.PEEK[HEADER]" => section("HEADER", m),
        "BODYSTRUCTURE" => format!(
            "* {uid} FETCH (UID {uid} BODYSTRUCTURE ((\"text\" \"plain\" (\"charset\" \"utf-8\") NIL NIL \"7bit\" 16 1 NIL NIL NIL)(\"application\" \"pdf\" NIL NIL NIL \"base64\" 8000000 NIL (\"attachment\" (\"filename\" \"plan.pdf\")) NIL)(\"text\" \"plain\" (\"charset\" \"utf-8\") NIL NIL \"7bit\" 15 1 NIL NIL NIL) \"mixed\" (\"boundary\" \"b\") NIL NIL))\r\n"
        ),
        "BODY.PEEK[1]" => section("1", "Before the plan."),
        // The second one lost its last part on the server.
        "BODY.PEEK[3]" if m.contains("X-Large: lost") => {
            format!("* {uid} FETCH (UID {uid} BODY[3]<0> NIL)\r\n")
        }
        "BODY.PEEK[3]" => section("3", "After the plan."),
        other => panic!("{other} was asked for"),
    }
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
                        out.push_str("* LIST (\\HasNoChildren) \"/\" INBOX\r\n");
                        match *b.check.lock().unwrap() {
                            "no_folder" => out.push_str("* LIST (\\Sentinel) \"/\" \"Archive\"\r\n"),
                            "two_folders" => out.push_str(
                                "* LIST (\\sent) \"/\" \"One\"\r\n* LIST (\\Sent) \"/\" \"Two\"\r\n",
                            ),
                            _ => out.push_str("* LIST (\\HasNoChildren \\sent) \"/\" \"Sent Mail\"\r\n"),
                        }
                    } else if let Some(f) = cmd.strip_prefix("EXAMINE ") {
                        folder = f.trim_matches('"').to_string();
                        let n = b.inbox.lock().unwrap().len();
                        let validity = b.validity.lock().unwrap().unwrap_or(7);
                        out.push_str(&format!(
                            "* {n} EXISTS\r\n* OK [UIDVALIDITY {validity}] ok\r\n* OK [UIDNEXT {}] ok\r\n",
                            n + 1
                        ));
                    } else if cmd.starts_with("UID SEARCH HEADER Message-ID") {
                        b.reads.lock().unwrap().push(cmd.into());
                        let id = cmd.rsplit(' ').next().unwrap().trim_matches('"');
                        let hit =
                            folder == "Sent Mail" && b.sent.lock().unwrap().iter().any(|m| m.contains(id));
                        out.push_str(match *b.check.lock().unwrap() {
                            "missing" => "* SEARCH\r\n",
                            "many" => "* SEARCH 9 10\r\n",
                            "two_lines" => "* SEARCH 9\r\n* SEARCH 10\r\n",
                            "bad" => "* SEARCH 9:10\r\n",
                            _ if hit => "* SEARCH 9\r\n",
                            _ => "* SEARCH\r\n",
                        });
                    } else if cmd == "UID FETCH 9 (UID FLAGS BODY.PEEK[HEADER.FIELDS (MESSAGE-ID)])" {
                        b.reads.lock().unwrap().push(cmd.into());
                        let mode = *b.check.lock().unwrap();
                        if mode == "stale" {
                            b.entered.notify_one();
                            b.release.notified().await;
                        }
                        let mid = b
                            .sent
                            .lock()
                            .unwrap()
                            .last()
                            .unwrap()
                            .lines()
                            .find_map(|s| s.strip_prefix("Message-ID: "))
                            .unwrap()
                            .to_string();
                        let part = match mode {
                            "duplicate" => format!("Message-ID: {mid}\r\nmESSAGE-Id: {mid}"),
                            "wrong" => "Message-ID: <different@example.test>".into(),
                            "substring" => format!("Message-ID: <prefix-{}", &mid[1..]),
                            "no_header" => format!("References: {mid}"),
                            _ => format!("Message-Id: {mid}"),
                        };
                        let header = format!("{part}\r\n\r\n");
                        let flags = match mode {
                            "draft" => "\\Draft",
                            "deleted" => "\\Deleted",
                            _ => "\\Seen",
                        };
                        let uid = if mode == "uid" { 10 } else { 9 };
                        let key = if mode == "invalid_uid" { "XUID" } else { "UID" };
                        let fetch = format!(
                            "* 4 FETCH (FLAGS ({flags}) BODY[HEADER.FIELDS (MESSAGE-ID)] {{{}}}\r\n{header} {key} {uid})\r\n",
                            header.len()
                        );
                        out.push_str(&fetch);
                        if mode == "repeat_result" {
                            out.push_str(&fetch);
                        }
                    } else if let Some(range) = cmd.strip_prefix("UID FETCH ") {
                        let (uids, items) = range.split_once(' ').unwrap();
                        let uids: Vec<usize> = match uids.split_once(':') {
                            Some((a, b)) => (a.parse().unwrap()..=b.parse().unwrap()).collect(),
                            None => uids.split(',').map(|u| u.parse().unwrap()).collect(),
                        };
                        let inbox = b.inbox.lock().unwrap().clone();
                        let dates = b.inbox_dates.lock().unwrap();
                        for uid in uids.into_iter().filter(|u| *u <= inbox.len()) {
                            out.push_str(&fetched(
                                uid,
                                &inbox[uid - 1],
                                items,
                                dates.get(&uid).map(String::as_str),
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
    assert_eq!(view["messages"][0]["meta"]["folder_ids"], json!(["INBOX"]));

    // Reply: threaded headers, dot-stuffed body.
    let r = ctx
        .call("inbox.send", json!({ "thread_id": t, "text": "Yes.\n.\nWhich flavour?\n", "key": "r1" }))
        .await
        .unwrap();
    assert_eq!(r["state"], "sent", "{r}");
    let data = b.received.lock().unwrap()[0].clone();
    assert!(data.contains("In-Reply-To: <m1@example.test>"), "{data}");
    assert!(data.contains("\r\n..\r\n"), "a lone dot is doubled: {data}");
    assert!(data.contains("Subject: Re: Cake order"), "{data}");
    assert!(data.ends_with("Which flavour?\r\n"), "SMTP must not append a blank line: {data}");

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
    let check = "inbox.check_sent";
    let input = json!({"message_id":unclear,"version":view["sent_checks"][0]["version"]});
    assert_eq!(view["sent_checks"][0]["account"], "shop@example.test");
    for actor in [
        chausar_kernel::Actor::Person { device_id: "paired".into(), role: chausar_kernel::Role::Viewer },
        chausar_kernel::Actor::Person { device_id: "paired".into(), role: chausar_kernel::Role::Member },
        chausar_kernel::Actor::system("workflow"),
    ] {
        let guest = k.ctx(actor, Some(ctx.workspace().unwrap()));
        assert!(guest.call(check, input.clone()).await.is_err());
    }
    assert!(ctx.call("inbox.check_gmail", input.clone()).await.is_err());
    assert!(ctx.call(check, json!({"message_id":unclear,"version":"old"})).await.is_err());
    assert!(b.reads.lock().unwrap().is_empty());
    for mode in [
        "no_folder",
        "two_folders",
        "missing",
        "many",
        "two_lines",
        "bad",
        "wrong",
        "substring",
        "no_header",
        "duplicate",
        "draft",
        "deleted",
        "uid",
        "invalid_uid",
        "repeat_result",
    ] {
        *b.check.lock().unwrap() = mode;
        let error = ctx.call(check, input.clone()).await.unwrap_err();
        assert_eq!(error.code, Code::Uncertain, "{mode}: {error:?}");
        let row = ctx.call("inbox.thread", json!({"id":t})).await.unwrap();
        assert_eq!(row["sent_checks"], view["sent_checks"], "{mode}");
    }
    *b.check.lock().unwrap() = "stale";
    let alter = async {
        b.entered.notified().await;
        ctx.write(|tx|{
            tx.execute("UPDATE connections SET config=json_set(config,'$.username','a-different-login') WHERE connector='mail'",[])?;
            Ok(())
        }).unwrap();
        b.release.notify_one();
    };
    let result = tokio::time::timeout(std::time::Duration::from_secs(8), async {
        tokio::join!(ctx.call(check, input.clone()), alter).0
    })
    .await
    .unwrap();
    assert_eq!(result.unwrap_err().code, Code::Conflict);
    assert!(ctx.call(check, json!({"message_id":unclear})).await.is_err());
    ctx.write(|tx| {
        tx.execute(
            "UPDATE connections SET config=json_remove(config,'$.username') WHERE connector='mail'",
            [],
        )?;
        Ok(())
    })
    .unwrap();
    let repeat = ctx
        .call("inbox.send", json!({"thread_id":t,"text":"Chocolate is ready.", "key":"another"}))
        .await
        .unwrap_err();
    assert_eq!(repeat.code, Code::Conflict);
    assert_eq!(b.received.lock().unwrap().len(), 2);
    *b.check.lock().unwrap() = "ok";
    let m = ctx.call(check, input).await.unwrap();
    assert_eq!(ctx.call(check, json!({"message_id":unclear})).await.unwrap(), m);
    assert_eq!(b.received.lock().unwrap().len(), 2);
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

#[tokio::test(flavor = "multi_thread")]
async fn a_large_email_is_filed_with_its_words_and_without_its_files() {
    let b = Arc::new(Box_::default());
    let (sp, ip) = (smtp(b.clone()).await, imap(b.clone()).await);
    let k = kernel(Some(Outreach::default())).await;
    let ctx = testkit::owner(&k);
    let values = json!({ "address": "shop@example.test", "imap_host": "127.0.0.1", "imap_port": ip.to_string(), "smtp_host": "127.0.0.1", "smtp_port": sp.to_string(), "password": "app-pass" });
    connect(&ctx, "mail", values, json!({ "plain": true, "poll_seconds": 5 })).await;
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
    for kind in ["whole", "lost"] {
        b.inbox.lock().unwrap().push(format!("From: Meera <meera@example.test>\r\nTo: shop@example.test\r\nSubject: Plan {kind}\r\nMessage-ID: <{kind}@example.test>\r\nDate: Mon, 05 Jan 2026 04:00:00 +0000\r\nX-Large: {kind}\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n"));
    }
    let mut threads = json!([]);
    for _ in 0..40 {
        k.clock().advance(6_000);
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        threads = ctx.call("inbox.threads", json!({ "channel": "mail" })).await.unwrap();
        if threads.as_array().unwrap().len() == 2 {
            break;
        }
    }
    assert_eq!(threads.as_array().unwrap().len(), 2, "{threads}");
    for t in threads.as_array().unwrap() {
        let view = ctx.call("inbox.thread", json!({ "id": t["id"] })).await.unwrap();
        let m = &view["messages"][0];
        let (text, incomplete) = if m["subject"] == "Plan lost" {
            ("Before the plan.", json!(true))
        } else {
            ("Before the plan.\n\nAfter the plan.", json!(null))
        };
        assert_eq!(m["text"], text);
        assert_eq!(m["meta"]["body_incomplete"], incomplete, "{m}");
        assert_eq!(m["meta"]["folder_ids"], json!(["INBOX"]));
        assert_eq!(
            m["attachments"],
            json!([{ "name": "plan.pdf", "mime": "application/pdf", "size": 8_000_000 }])
        );
    }
    k.shutdown().await;
}

/// A mail server on a port that is not encrypted from the first byte, which keeps all it hears.
async fn unwrapped(
    greeting: &'static str,
    capability: &'static str,
    starttls: &'static str,
) -> (u16, tokio::task::JoinHandle<String>) {
    use tokio::io::AsyncReadExt;

    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    let heard = tokio::spawn(async move {
        let (s, _) = l.accept().await.unwrap();
        let (r, mut w) = s.into_split();
        let mut r = BufReader::new(r);
        let mut heard = Vec::new();
        w.write_all(format!("* {greeting}\r\n").as_bytes()).await.unwrap();
        loop {
            let mut line = vec![];
            if r.read_until(b'\n', &mut line).await.unwrap() == 0 {
                break;
            }
            heard.extend_from_slice(&line);
            let line = String::from_utf8_lossy(&line);
            let Some((tag, cmd)) = line.trim_end().split_once(' ') else { continue };
            let out = match cmd {
                "CAPABILITY" => format!("* CAPABILITY IMAP4rev1 {capability}\r\n{tag} OK done\r\n"),
                "STARTTLS" => format!("{tag} {starttls}\r\n"),
                _ => format!("{tag} OK done\r\n"),
            };
            w.write_all(out.as_bytes()).await.unwrap();
            if cmd == "STARTTLS" && starttls == "OK begin" {
                // Agree to upgrade, then end our side of the stream without a TLS handshake.
                w.shutdown().await.unwrap();
                r.read_to_end(&mut heard).await.unwrap();
                break;
            }
        }
        String::from_utf8_lossy(&heard).into_owned()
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
        let (done, heard) = tokio::time::timeout(std::time::Duration::from_secs(30), async {
            let done = ctx
                .call(
                    "connections.finish",
                    json!({ "connection_id": step["connection_id"], "values": values }),
                )
                .await;
            (done, heard.await.unwrap())
        })
        .await
        .unwrap_or_else(|_| panic!("{case}: the IMAP exchange timed out"));
        assert!(done.is_err(), "{case}: sign-in should fail: {done:?}");
        let upper = heard.to_ascii_uppercase();
        assert!(
            !upper.contains("LOGIN") && !upper.contains("AUTHENTICATE") && !upper.contains("S3CRET"),
            "{case}: {heard:?}"
        );
        if greeting.starts_with("PREAUTH") {
            assert!(heard.is_empty(), "{case}: refuse the greeting before sending any command: {heard:?}");
        } else {
            assert!(heard.contains(" CAPABILITY\r\n"), "{case}: it was asked what it offers: {heard:?}");
            assert_eq!(heard.contains(" STARTTLS\r\n"), capability == "STARTTLS", "{case}: {heard:?}");
        }
    }
    k.shutdown().await;
}

#[tokio::test]
async fn smtp_blind_copies_are_in_the_envelope_only() {
    let b = Arc::new(Box_::default());
    let (sp, ip) = (smtp(b.clone()).await, imap(b.clone()).await);
    let k = kernel(None).await;
    let ctx = testkit::owner(&k);
    let values = json!({ "address": "shop@example.test", "imap_host": "127.0.0.1", "imap_port": ip.to_string(), "smtp_host": "127.0.0.1", "smtp_port": sp.to_string(), "password": "app-pass" });
    let id = connect(&ctx, "mail", values, json!({ "plain": true })).await;
    let input = json!({"connection_id":id,"to":"team@example.test", "cc":"visible@example.test",
        "bcc":"blind@example.test; second@example.test", "text":"A note", "key":"copies"});
    let facts = ctx.facts("mail.send", &input).await.unwrap().1;
    let sent = ctx.call("mail.send", input.clone()).await.unwrap();
    let receipt = ctx.call("receipts.get", json!({"id":sent["receipt_id"]})).await.unwrap();
    let summary = receipt["summary"].as_str().unwrap();
    assert!(summary.contains("Cc: 1"), "{summary}");
    assert!(!summary.contains("Bcc") && !summary.contains("blind@") && !summary.contains("visible@"));
    ctx.call("mail.send", input).await.unwrap();
    assert_eq!(facts.everyone().map(|a| format!("<{a}>")).collect::<Vec<_>>(), *b.envelope.lock().unwrap());
    assert_eq!(b.envelope.lock().unwrap().len(), 4);
    let submissions = b.received.lock().unwrap().clone();
    assert_eq!(submissions.len(), 1);
    let data = &submissions[0];
    assert!(data.contains("To: <team@example.test>") && data.contains("Cc: <visible@example.test>"));
    assert!(!data.to_ascii_lowercase().contains("bcc:"));
    for private in ["blind@example.test", "second@example.test"] {
        assert!(!data.contains(private), "{data}");
    }
    k.shutdown().await;
}
