//! A loopback mailbox with an unrelated deleted message. No SMTP endpoint.
use super::*;
use crate::{
    Connect,
    connector::{Identity, Inbound},
    manifest::SignInKind,
};
use chausar_kernel::{Actor, Autonomy, Clock, Code, Kernel, Module, Role, Secret, testkit};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

const REVIEW: &str = "inbox.mailbox_draft_review";
const FROM: &str = "shop@example.test";
const TO: &str = "buyer@example.test";

#[derive(Default)]
struct Server {
    commands: Vec<String>,
    copies: BTreeMap<u32, String>,
    last: u32,
    mode: &'static str,
    before_literal: Option<Box<dyn FnOnce() + Send>>,
}

type Shared = Arc<Mutex<Server>>;

async fn serve(state: Shared) -> u16 {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let state = state.clone();
            tokio::spawn(async move {
                let (r, mut w) = socket.into_split();
                let mut r = BufReader::new(r);
                w.write_all(b"* OK local\r\n").await.unwrap();
                loop {
                    let mut line = String::new();
                    if r.read_line(&mut line).await.unwrap_or(0) == 0 {
                        return;
                    }
                    let (tag, cmd) = line.trim_end().split_once(' ').unwrap();
                    let mut out = String::new();
                    let mut status = "OK done".to_owned();
                    let mode = state.lock().unwrap().mode;
                    let validity = if mode == "recreated" { 99 } else { 7 };
                    if !cmd.starts_with("LOGIN ") {
                        state.lock().unwrap().commands.push(cmd.into());
                    }
                    if cmd == "CAPABILITY" {
                        out = if mode == "no_uidplus" {
                            "* CAPABILITY IMAP4rev1\r\n".into()
                        } else {
                            "* CAPABILITY IMAP4rev1 UIDPLUS SPECIAL-USE\r\n".into()
                        };
                    } else if cmd.starts_with("LIST ") {
                        out = "* LIST () \"/\" Drafts\r\n".into();
                        if mode != "fallback" {
                            out.push_str("* LIST (\\Drafts) \"/\" \"Mes brouillons\"\r\n");
                        }
                        if mode == "ambiguous" {
                            out.push_str("* LIST (\\Drafts) \"/\" Other\r\n");
                        }
                    } else if cmd.starts_with("EXAMINE ") || cmd.starts_with("SELECT ") {
                        let last = state.lock().unwrap().last;
                        if mode == "refuse_after_append" && last == 12 {
                            status = "NO uncertain".into();
                        }
                        let next = last + 1;
                        out = format!("* OK [UIDVALIDITY {validity}] ok\r\n* OK [UIDNEXT {next}] ok\r\n");
                        if cmd.starts_with("SELECT ") {
                            status = "OK [READ-WRITE] open".into();
                        }
                    } else if cmd.starts_with("APPEND ") {
                        if mode == "refuse" {
                            status = "NO quota".into();
                        } else {
                            let hook = state.lock().unwrap().before_literal.take();
                            if let Some(hook) = hook {
                                hook();
                            }
                            w.write_all(b"+ ready\r\n").await.unwrap();
                            let size: usize =
                                cmd.rsplit_once('{').unwrap().1.trim_end_matches('}').parse().unwrap();
                            let mut data = vec![0; size + 2];
                            if r.read_exact(&mut data).await.is_err() {
                                return;
                            }
                            assert_eq!(&data[size..], b"\r\n");
                            let mut s = state.lock().unwrap();
                            s.last += 1;
                            let uid = s.last;
                            s.copies.insert(uid, String::from_utf8(data[..size].to_vec()).unwrap());
                            if mode == "competing" {
                                let other = s.copies[&11].replace("A quote for you.", "Edited elsewhere.");
                                s.last += 1;
                                s.copies.insert(uid + 1, other);
                            }
                            if mode == "lost" {
                                return;
                            }
                            if mode != "missing_uid" {
                                status = format!("OK [APPENDUID {validity} {uid}] saved");
                            }
                        }
                    } else if let Some(rest) = cmd.strip_prefix("UID FETCH ") {
                        let uid: u32 = rest.split_once(' ').unwrap().0.parse().unwrap();
                        let s = state.lock().unwrap();
                        if let Some(raw) = s.copies.get(&uid) {
                            let flags = if mode == "unmarked" { "\\Seen" } else { "\\Seen \\Draft" };
                            out = format!(
                                "* 2 FETCH (FLAGS ({flags}) BODY[] {{{}}}\r\n{raw} UID {uid})\r\n",
                                raw.len()
                            );
                        }
                    } else if let Some(id) = cmd.strip_prefix("UID EXPUNGE ") {
                        if mode == "partial" {
                            return;
                        }
                        state.lock().unwrap().copies.remove(&id.parse::<u32>().unwrap());
                    } else if let Some(value) = cmd.strip_prefix("UID SEARCH HEADER Message-ID ") {
                        let header = format!("Message-ID: {}", value.trim_matches('"'));
                        out = "* SEARCH".into();
                        for (uid, raw) in &state.lock().unwrap().copies {
                            if raw.lines().take_while(|line| !line.is_empty()).any(|line| line == header) {
                                out.push_str(&format!(" {uid}"));
                            }
                        }
                        out.push_str("\r\n");
                    } else if cmd.starts_with("UID SEARCH UID ") {
                        out = "* SEARCH\r\n".into();
                    } else if !cmd.starts_with("LOGIN ") && !cmd.starts_with("UID STORE ") {
                        status = "BAD other".into();
                    }
                    if w.write_all(format!("{out}{tag} {status}\r\n").as_bytes()).await.is_err() {
                        return;
                    }
                }
            });
        }
    });
    port
}

struct Level(Autonomy);
#[async_trait::async_trait]
impl Module for Level {
    fn name(&self) -> &'static str {
        "draft_test"
    }
    fn register(&self, s: &mut Setup) {
        let level = self.0;
        s.autonomy(move |_, _, _| Ok(level));
    }
}
fn modules(level: Autonomy) -> Vec<Box<dyn Module>> {
    vec![
        Box::new(Connect::default()),
        Box::new(chausar_files::FilesModule::default()),
        Box::new(Level(level)),
    ]
}

async fn fixture(level: Autonomy) -> (Kernel, Shared, Value) {
    let state = Arc::new(Mutex::new(Server {
        last: 10,
        copies: BTreeMap::from([(9, "unrelated".into())]),
        ..Default::default()
    }));
    let port = serve(state.clone()).await;
    let k = testkit::open(testkit::temp_home(), Clock::manual(testkit::START), modules(level));
    let c = testkit::owner(&k);
    let thread_id = c
        .write(|tx| {
            let ws = c.workspace()?;
            let config = json!({
                "plain": true, "address": FROM, "imap_host": "127.0.0.1", "imap_port": port,
                "smtp_host": "127.0.0.1", "smtp_port": 1
            });
            let row = connection::create(tx, ws, "mail", FROM, SignInKind::Password, &config)?;
            tx.advance::<connection::ConnectionMachine>(&row.id, connection::ConnectionEvent::Start, None)?;
            let who = Identity { id: FROM.into(), name: FROM.into(), email: Some(FROM.into()), handle: None };
            let row = connection::ready(tx, &row, &who, None)?;
            k.vault().put(tx, &connection::secret_name(&row.id, "password"), &Secret::new("fixture"))?;
            connection::set_cursor(tx, &row.id, &json!({"validity": 2, "last": 1}))?;
            let arrival = Inbound {
                external_id: "2:1".into(),
                thread: "order".into(),
                from: TO.into(),
                text: "Please reply".into(),
                subject: Some("Order".into()),
                sent_at: tx.now,
                meta: json!({
                    "folder_ids":["INBOX"], "message_id":"<parent@example.test>",
                    "references":["<root@example.test>"]
                }),
                ..Default::default()
            };
            let filed = ingest::file_poll(tx, &row, &[arrival])?;
            Ok(message(tx, ws, &filed.new_messages[0])?.thread_id)
        })
        .unwrap();
    let view = c.call("inbox.thread", json!({"id":thread_id})).await.unwrap();
    let offer = &view["reply_copies"];
    assert!(offer["message_id"].is_string());
    let request = json!({"connection_id":view["thread"]["connection_id"],"thread_id":thread_id,"mail_edit":view["mail_edit"],
        "from":FROM,"to":TO,"reply_revision":view["reply_revision"],"source":offer["source"],
        "reply":{"text":"नमस्ते\nA quote for you.\n","subject":"Re: Order","parent":offer["message_id"],"cc":["desk@example.test"]}});
    (k, state, request)
}

async fn review(c: &Ctx, request: &Value) -> Value {
    let shown = c.call(REVIEW, request.clone()).await.unwrap();
    json!({"request":request,"review":shown["review"]})
}

#[tokio::test]
async fn explicit_save_restart_read_replace_and_discard_only_our_uid() {
    let (k, state, mut req) = fixture(Autonomy::Prepare).await;
    let c = testkit::owner(&k);
    let editor = json!({"thread_id":req["thread_id"],"login":"a".repeat(64),"mail_edit":req["mail_edit"],"reply_revision":req["reply_revision"]});
    let blank = c.call("inbox.mail_recovery", editor.clone()).await.unwrap();
    let local = json!({"text":"Local changes","key":"local","revision":req["reply_revision"],"files":[{"id":"invoice","name":"invoice.pdf","path":"local/invoice.pdf","version":2,"sha256":"a".repeat(64)}]});
    c.call("inbox.keep_mail_reply", json!({"editor":editor,"version":blank["version"],"reply":local}))
        .await
        .unwrap();
    assert!(state.lock().unwrap().commands.is_empty());
    let shown = c.call(REVIEW, req.clone()).await.unwrap();
    assert_eq!(shown["folder"], "Mes brouillons");
    assert_eq!(state.lock().unwrap().last, 10);
    let change = json!({"request":req,"review":shown["review"]});
    c.call(SAVE, change.clone()).await.unwrap();
    c.call(SAVE, change).await.unwrap_err();
    let first = state.lock().unwrap().copies[&11].clone();
    for header in [
        "From: <shop@example.test>",
        "To: <buyer@example.test>",
        "Cc: <desk@example.test>",
        "Subject: Re: Order",
        "In-Reply-To: <parent@example.test>",
        "References: <root@example.test> <parent@example.test>",
        "text/plain",
    ] {
        assert!(first.contains(header), "{first}");
    }
    assert!(!first.contains("invoice"));
    let mid = first.lines().find(|l| l.starts_with("Message-ID:")).unwrap();
    let home = testkit::power_cut(&k).home(&k).await;
    let k = testkit::open(home, Clock::manual(testkit::START), modules(Autonomy::Prepare));
    let c = testkit::owner(&k);
    let mut read = req.clone();
    read["reply"] = Value::Null;
    let previous = c.call(REVIEW, read.clone()).await.unwrap();
    assert_eq!(previous["previous"], req["reply"]);
    req["reply"]["text"] = json!("Updated");
    let second = review(&c, &req).await;
    c.call(SAVE, second).await.unwrap();
    c.call(DISCARD, json!({"request":read,"review":previous["review"]})).await.unwrap_err();
    assert!(state.lock().unwrap().copies[&12].contains(mid));
    c.call(DISCARD, review(&c, &read).await).await.unwrap();
    assert!(c.call(REVIEW, read).await.unwrap()["previous"].is_null());
    assert_eq!(c.call("inbox.mail_recovery", editor).await.unwrap()["reply"], local);
    c.read(|db| {
        let exposed = "SELECT count(*) FROM receipts WHERE request || response LIKE '%desk@example.test%'
            OR request || response LIKE '%Updated%'";
        assert_eq!(db.query_row("SELECT count(*) FROM inbox_outbox", [], |r| r.get::<_, i64>(0))?, 0);
        assert_eq!(db.query_row(exposed, [], |r| r.get::<_, i64>(0))?, 0);
        Ok(())
    })
    .unwrap();
    {
        let s = state.lock().unwrap();
        assert_eq!(s.copies, BTreeMap::from([(9, "unrelated".into())]));
        let actions: Vec<_> = s
            .commands
            .iter()
            .filter(|cmd| {
                cmd.starts_with("APPEND ")
                    || cmd.contains("STORE")
                    || cmd.contains("EXPUNGE")
                    || *cmd == "CLOSE"
            })
            .map(|cmd| cmd.split(" {").next().unwrap())
            .collect();
        assert_eq!(
            actions,
            [
                r#"APPEND "Mes brouillons" (\Draft \Seen)"#,
                r#"APPEND "Mes brouillons" (\Draft \Seen)"#,
                "UID STORE 11 +FLAGS.SILENT (\\Deleted)",
                "UID EXPUNGE 11",
                "UID STORE 12 +FLAGS.SILENT (\\Deleted)",
                "UID EXPUNGE 12"
            ]
        );
    }
    k.shutdown().await;
}

#[tokio::test]
async fn lost_or_partial_update_is_not_replayed_after_restart() {
    for mode in ["lost", "missing_uid", "refuse_after_append", "partial", "competing"] {
        let (k, state, mut req) = fixture(Autonomy::Prepare).await;
        let c = testkit::owner(&k);
        c.call(SAVE, review(&c, &req).await).await.unwrap();
        req["reply"]["text"] = json!("Replacement");
        let input = review(&c, &req).await;
        state.lock().unwrap().mode = mode;
        assert_eq!(c.call(SAVE, input.clone()).await.unwrap_err().code, Code::Uncertain);
        let home = testkit::power_cut(&k).home(&k).await;
        let k = testkit::open(home, Clock::manual(testkit::START), modules(Autonomy::Prepare));
        let c = testkit::owner(&k);
        c.call(SAVE, input).await.unwrap_err();
        req["reply"]["text"] = json!("Different");
        c.call(REVIEW, req).await.unwrap_err();
        {
            let s = state.lock().unwrap();
            assert_eq!(s.last, if mode == "competing" { 13 } else { 12 });
            assert!(s.copies.contains_key(&11));
            if mode == "competing" {
                assert!(s.copies.contains_key(&13));
                assert!(!s.commands.iter().any(|cmd| cmd.starts_with("UID FETCH 13 ")));
            }
            if mode != "partial" {
                assert!(!s.commands.iter().any(|cmd| cmd.contains("STORE")));
            }
        }
        k.shutdown().await;
    }
}

#[tokio::test]
async fn ambiguous_unsupported_stale_or_unverified_mail_never_grants_a_write() {
    let (k, state, req) = fixture(Autonomy::WithinLimits).await;
    let c = testkit::owner(&k);
    for mode in ["no_uidplus", "ambiguous"] {
        state.lock().unwrap().mode = mode;
        c.call(REVIEW, req.clone()).await.unwrap_err();
    }
    state.lock().unwrap().mode = "fallback";
    assert_eq!(c.call(REVIEW, req.clone()).await.unwrap()["folder"], "Drafts");
    let stale = review(&c, &req).await;
    state.lock().unwrap().mode = "refuse";
    c.call(SAVE, stale).await.unwrap_err();
    let input = review(&c, &req).await;
    for field in [
        "/request/to",
        "/request/reply/cc/0",
        "/request/reply/text",
        "/request/reply/subject",
        "/request/reply/parent",
    ] {
        let mut bad = input.clone();
        *bad.pointer_mut(field).unwrap() = json!("different@example.test");
        c.call(SAVE, bad).await.unwrap_err();
    }
    c.call(SAVE, input).await.unwrap_err();
    state.lock().unwrap().mode = "";
    c.call(SAVE, review(&c, &req).await).await.unwrap();
    let input = review(&c, &req).await;
    for mode in ["recreated", "unmarked", "fallback"] {
        state.lock().unwrap().mode = mode;
        c.call(SAVE, input.clone()).await.unwrap_err();
    }
    state.lock().unwrap().mode = "";
    let before = state.lock().unwrap().copies[&11].clone();
    state.lock().unwrap().copies.get_mut(&11).unwrap().push_str("edited elsewhere");
    c.call(SAVE, input.clone()).await.unwrap_err();
    state.lock().unwrap().copies.insert(11, before);
    state.lock().unwrap().commands.clear();
    c.write(|tx| {
        k.vault().put(
            tx,
            &connection::secret_name(req["connection_id"].as_str().unwrap(), "password"),
            &Secret::new("changed"),
        )
    })
    .unwrap();
    c.call(SAVE, input).await.unwrap_err();
    assert_eq!(state.lock().unwrap().last, 11);
    assert!(state.lock().unwrap().commands.is_empty());
    k.shutdown().await;
}

#[tokio::test]
async fn only_the_direct_owner_can_review_save_or_discard() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let (k, state, req) = fixture(level).await;
        let c = testkit::owner(&k);
        let save = review(&c, &req).await;
        c.call(SAVE, save.clone()).await.unwrap();
        let save = review(&c, &req).await;
        let mut read = req.clone();
        read["reply"] = Value::Null;
        let discard = review(&c, &read).await;
        state.lock().unwrap().commands.clear();
        for actor in [
            testkit::agent(&k, "other"),
            c.clone().with_remote_origin(true),
            c.clone().with_local_script(),
            c.clone().with_paired(true),
            c.clone().with_actor(Actor::Person { device_id: "phone".into(), role: Role::Member }),
            c.clone().with_actor(Actor::Workflow {
                workflow_id: "flow".into(),
                run_id: "run".into(),
                step: None,
                reach: None,
            }),
        ] {
            actor.call(REVIEW, req.clone()).await.unwrap_err();
            actor.call(SAVE, save.clone()).await.unwrap_err();
            actor.call(DISCARD, discard.clone()).await.unwrap_err();
        }
        assert!(state.lock().unwrap().commands.is_empty());
        k.shutdown().await;
    }
}

#[tokio::test]
async fn stale_conversation_and_bad_headers_do_not_reach_append() {
    let (k, state, req) = fixture(Autonomy::Prepare).await;
    let c = testkit::owner(&k);
    for (path, value) in [
        ("/reply/subject", json!("Hi\r\nBcc: hidden@example.test")),
        ("/reply/cc", json!([TO])),
        ("/reply/cc", json!(["one@example.test,two@example.test"])),
    ] {
        let mut bad = req.clone();
        *bad.pointer_mut(path).unwrap() = value;
        if let Ok(shown) = c.call(REVIEW, bad.clone()).await {
            c.call(SAVE, json!({"request":bad,"review":shown["review"]})).await.unwrap_err();
        }
    }
    let mut forged = req.clone();
    forged["reply"]["files"] = json!(["attachment"]);
    c.call(REVIEW, forged).await.unwrap_err();
    let save = review(&c, &req).await;
    c.write(|tx| {
        tx.execute(
            "UPDATE inbox_threads SET subject='Newer' WHERE id=?",
            [req["thread_id"].as_str().unwrap()],
        )?;
        Ok(())
    })
    .unwrap();
    c.call(SAVE, save).await.unwrap_err();
    assert!(!state.lock().unwrap().commands.iter().any(|s| s.starts_with("APPEND ")));
    k.shutdown().await;
}

mod attachments;
