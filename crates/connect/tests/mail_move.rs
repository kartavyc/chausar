//! A fictional mailbox on loopback. The client must establish which messages
//! it moved, not just receive a successful command status.
mod common;

use chausar_connect::{Inbound, connection, inbox};
use chausar_kernel::{Autonomy, Code, Effect, Kernel, Module, Secret, Setup, testkit};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

#[path = "mail_move/mailbox.rs"]
mod mailbox;
#[path = "mail_move/organize.rs"]
mod organize;

type Commands = Arc<Mutex<Vec<String>>>;

fn header(uid: u32, original: u32) -> String {
    let head = format!("Message-ID: <item-{original}@example.test>\r\n\r\n");
    format!(
        "* 1 FETCH (UID {uid} FLAGS () BODY[HEADER.FIELDS (MESSAGE-ID)] {{{}}}\r\n{head})\r\n",
        head.len()
    )
}

async fn server(mode: &'static str) -> (u16, Commands) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let log: Commands = Arc::default();
    let commands = log.clone();
    tokio::spawn(async move {
        let mut renamed = false;
        while let Ok((stream, _)) = listener.accept().await {
            let (read, mut write) = stream.into_split();
            let mut input = BufReader::new(read).lines();
            let mut seen = false;
            write.write_all(b"* OK local test\r\n").await.unwrap();
            while let Ok(Some(line)) = input.next_line().await {
                let (tag, cmd) = line.split_once(' ').unwrap();
                let mut status = "OK done";
                if !cmd.starts_with("LOGIN ") {
                    commands.lock().unwrap().push(cmd.into());
                }
                let response = match cmd {
                    _ if cmd.starts_with("LOGIN ") => String::new(),
                    "CAPABILITY" if mode == "unsupported" => {
                        "* CAPABILITY IMAP4rev1 UIDPLUS XMOVE\r\n".into()
                    }
                    "CAPABILITY" => "* CAPABILITY IMAP4rev1 MOVE UIDPLUS\r\n".into(),
                    "LIST \"\" \"*\"" if mode == "mapped" => {
                        let folder = if renamed { "Reviewed orders" } else { "Filed orders" };
                        format!("* LIST () \"/\" \"INBOX\"\r\n* LIST () \"/\" \"{folder}\"\r\n")
                    }
                    "EXAMINE \"Filed orders\"" => {
                        "* OK [UIDVALIDITY 8] current\r\n* OK [UIDNEXT 91] next\r\n".into()
                    }
                    "EXAMINE \"Reviewed orders\"" | "SELECT \"Reviewed orders\"" if renamed => {
                        "* OK [UIDVALIDITY 8] current\r\n".into()
                    }
                    "LIST \"\" \"Reviewed orders\"" if renamed => {
                        "* LIST () \"/\" \"Reviewed orders\"\r\n".into()
                    }
                    "RENAME \"Filed orders\" \"Reviewed orders\"" if mode == "mapped" => {
                        renamed = true;
                        String::new()
                    }
                    "SELECT INBOX" if mode == "stale" => "* OK [UIDVALIDITY 22] changed\r\n".into(),
                    "SELECT INBOX" | "EXAMINE INBOX" => "* OK [UIDVALIDITY 7] current\r\n".into(),
                    "LIST \"\" \"Filed orders\"" if mode == "wrong-list-name" => {
                        "* LIST () \"/\" \"Filed orders 2\"\r\n".into()
                    }
                    "LIST \"\" \"Filed orders\"" if mode == "unselectable" => {
                        "* LIST (\\NoSelect) \"/\" \"Filed orders\"\r\n".into()
                    }
                    "LIST \"\" \"Filed orders\"" if mode == "ambiguous-list" => {
                        "* LIST () \"/\" \"Filed orders\"\r\n* LIST () \"/\" \"Filed orders\"\r\n".into()
                    }
                    "LIST \"\" \"Filed orders\"" => {
                        "* LIST (\\HasNoChildren) \"/\" \"Filed orders\"\r\n".into()
                    }
                    _ if cmd.starts_with("UID FETCH ") => {
                        let uid = cmd.split_ascii_whitespace().nth(2).unwrap().parse::<u32>().unwrap();
                        assert!(cmd.ends_with("(UID FLAGS BODY.PEEK[HEADER.FIELDS (MESSAGE-ID)])"));
                        match (mode, uid) {
                            ("missing", 10) => String::new(),
                            ("wrong", 10) | ("wrong-destination", 92) => header(uid, 55),
                            ("wrong-uid", 10) => header(8, 10),
                            ("mapped", 91) if seen => header(uid, 9).replace("FLAGS ()", "FLAGS (\\Seen)"),
                            (_, 91 | 92) => header(uid, uid - 82),
                            _ => header(uid, uid),
                        }
                    }
                    "UID MOVE 9,10 \"Filed orders\"" => match mode {
                        "drop" => break,
                        "refused" => {
                            status = "NO failed";
                            "* OK [COPYUID 8 9 91] copied\r\n".into()
                        }
                        "mapped" => "* OK [COPYUID 8 9:10 91:92] moved\r\n* 1 EXPUNGE\r\n".into(),
                        "tagged" => {
                            status = "OK [COPYUID 8 9,10 91:92] moved";
                            String::new()
                        }
                        "partial" => "* OK [COPYUID 8 9 91] moved\r\n".into(),
                        "old-mapping" => "* OK [COPYUID 8 9,10 5,6] moved\r\n".into(),
                        "duplicate" => "* OK [COPYUID 8 9,10 91,91] moved\r\n".into(),
                        "wrong-folder" => "* OK [COPYUID 7 9,10 91,92] moved\r\n".into(),
                        "wrong-source" => "* OK [COPYUID 8 9,11 91,92] moved\r\n".into(),
                        "huge" => "* OK [COPYUID 8 1:4294967295 1:4294967295] moved\r\n".into(),
                        "incomplete" => "* OK [COPYUID 8 9:10 91] moved\r\n".into(),
                        _ => String::new(),
                    },
                    "UID STORE 91 +FLAGS.SILENT (\\Seen)" => {
                        seen = true;
                        String::new()
                    }
                    "UID SEARCH UID 9,10" => match mode {
                        "partial" | "still" => "* SEARCH 10\r\n".into(),
                        "no-source-answer" => String::new(),
                        _ => "* SEARCH\r\n".into(),
                    },
                    "UID SEARCH HEADER Message-ID \"<item-9@example.test>\"" => "* SEARCH 91\r\n".into(),
                    "UID SEARCH HEADER Message-ID \"<item-10@example.test>\"" => match mode {
                        "old-copy" => "* SEARCH 2\r\n".into(),
                        "no-destination" => "* SEARCH\r\n".into(),
                        "ambiguous" => "* SEARCH 92 93\r\n".into(),
                        _ => "* SEARCH 92\r\n".into(),
                    },
                    "LOGOUT" => "* BYE\r\n".into(),
                    _ => {
                        status = "BAD unexpected";
                        String::new()
                    }
                };
                if write.write_all(format!("{response}{tag} {status}\r\n").as_bytes()).await.is_err() {
                    break;
                }
            }
        }
    });
    (port, log)
}

struct Level(Autonomy);
#[async_trait::async_trait]
impl Module for Level {
    fn name(&self) -> &'static str {
        "level"
    }
    fn register(&self, setup: &mut Setup) {
        let level = self.0;
        setup.autonomy(move |_, _, _| Ok(level));
    }
}

async fn setup(mode: &'static str, level: Autonomy) -> (Kernel, Value, Commands) {
    let (port, commands) = server(mode).await;
    let (k, input) = account(port, level).await;
    (k, input, commands)
}

/// Two fictional orders filed from the Inbox of an account on the local server at `port`.
async fn account(port: u16, level: Autonomy) -> (Kernel, Value) {
    let k =
        testkit::kernel(vec![Box::new(chausar_connect::Connect::default()), Box::new(Level(level))]).await;
    let ws = testkit::first_workspace(&k);
    let account = common::ready_connection(&k, "mail", "desk@example.test");
    let ids = k.db().write(|tx| {
        let config = json!({"plain":true,"address":"desk@example.test","imap_host":"127.0.0.1","imap_port":port,"smtp_host":"127.0.0.1"});
        tx.execute("UPDATE connections SET config=? WHERE id=?", [&config.to_string(),&account])?;
        k.vault().put(tx,&connection::secret_name(&account,"password"),&Secret::new("fixture"))?;
        let row = connection::get(tx,&ws,&account)?;
        let mail = |n| Inbound {
            from:"shop@example.test".into(),subject:Some(format!("Order {n}")),thread:"orders".into(),
            external_id:format!("7:{n}"),sent_at:tx.now, text:"Test order".into(),
            meta:json!({"message_id":format!("<item-{n}@example.test>")}),..Default::default()
        };
        Ok(inbox::ingest::file(tx,&row,&[mail(9),mail(10)])?.new_messages)
    }).unwrap();
    (k, json!({"connection_id":account,"message_ids":ids,"destination":"Filed orders"}))
}

#[tokio::test]
async fn exact_move_mapping_or_new_verified_destination_is_required_for_each_uid() {
    for mode in ["mapped", "tagged", "fallback"] {
        let (k, input, commands) = setup(mode, Autonomy::Prepare).await;
        let owner = testkit::owner(&k);
        let out = owner.call("mail.move", input.clone()).await.unwrap();
        assert_eq!(
            out["moved"],
            json!([
                {"message_id":input["message_ids"][0],"external_id":"8:91"},
                {"message_id":input["message_ids"][1],"external_id":"8:92"}
            ]),
            "{mode}"
        );
        assert!(out["receipt_id"].is_string());
        assert_eq!(owner.call("mail.move", input.clone()).await.unwrap(), out);
        let mut other = input;
        other["destination"] = json!("Another folder");
        assert_eq!(owner.call("mail.move", other).await.unwrap_err().code, Code::Conflict);
        let log = commands.lock().unwrap().clone();
        assert_eq!(log.iter().filter(|c| c.starts_with("UID MOVE ")).count(), 1);
        assert_eq!(log.iter().filter(|c| *c == "UID SEARCH UID 9,10").count(), 1);
        k.shutdown().await;
    }
}

#[tokio::test]
async fn an_agent_can_keep_using_a_filed_email_after_an_approved_move_and_owner_rename() {
    let (k, input, commands) = setup("mapped", Autonomy::Suggest).await;
    let agent = testkit::agent(&k, "desk");
    let owner = testkit::owner(&k);
    let hits = agent.call("tools.search", json!({"query":"mail.move", "limit":40})).await.unwrap();
    assert!(hits.as_array().unwrap().iter().any(|hit| hit["name"] == "mail.move"));
    let threads = agent
        .call("inbox.threads", json!({"channel":"mail", "connection_id":input["connection_id"]}))
        .await
        .unwrap();
    let thread_id = &threads[0]["id"];
    let thread = agent.call("inbox.thread", json!({"id":thread_id})).await.unwrap();
    assert_eq!(thread["untrusted"], true);
    let message_ids = ["Order 9", "Order 10"].map(|subject| {
        thread["messages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|message| message["subject"] == subject)
            .unwrap()["id"]
            .clone()
    });
    let item = json!({"connection_id":input["connection_id"], "message_id": message_ids[0]});
    let original = agent.call("mail.location", item.clone()).await.unwrap();
    assert_eq!(original["folder"], Value::Null);
    assert_eq!(original["external_id"], "7:9");
    let folders = agent.call("mail.folders", json!({"connection_id":input["connection_id"]})).await.unwrap();
    let destination = &folders["folders"][0]["id"];
    assert_eq!(destination, "Filed orders");
    let move_input = json!({"connection_id": input["connection_id"], "message_ids": message_ids,
        "destination": destination});
    let asked = agent.call("tools.call", json!({"name":"mail.move", "input":move_input})).await.unwrap_err();
    assert!(commands.lock().unwrap().iter().all(|cmd| !cmd.starts_with("UID MOVE")));
    let moved = approved_result(&k, asked).await;
    assert_eq!(moved["moved"][0], json!({"message_id":item["message_id"], "external_id":"8:91"}));
    let location = agent.call("mail.location", item.clone()).await.unwrap();
    assert_eq!(location["message_id"], item["message_id"]);
    assert_eq!(location["folder"], "Filed orders");
    assert_eq!(location["external_id"], "8:91");
    assert_ne!(original["reference"], location["reference"]);
    let mut rename = json!({
        "connection_id": item["connection_id"], "account_id": "desk@example.test",
        "change": {"kind":"rename","folder":"Filed orders","name":"Reviewed orders"}
    });
    rename["review"] = owner.call("connections.mail_folder_review", rename.clone()).await.unwrap();
    rename["key"] = json!("rename-move-destination");
    owner.call("connections.mail_folder_change", rename).await.unwrap();
    let renamed = agent.call("mail.location", item.clone()).await.unwrap();
    assert_eq!(renamed["folder"], "Reviewed orders");
    assert_eq!(renamed["external_id"], "8:91");
    let mut mark = item;
    mark["read"] = json!(true);
    mark["reference"] = location["reference"].clone();
    assert_eq!(agent.call("mail.mark_read", mark.clone()).await.unwrap_err().code, Code::Conflict);
    mark["reference"] = renamed["reference"].clone();
    let asked = agent.call("mail.mark_read", mark.clone()).await.unwrap_err();
    assert!(commands.lock().unwrap().iter().all(|cmd| !cmd.starts_with("UID STORE")));
    let marked = approved_result(&k, asked).await;
    assert_eq!(marked["message_id"], mark["message_id"]);
    assert_eq!(marked["read"], true);
    let receipt = owner.call("receipts.get", json!({"id":marked["receipt_id"]})).await.unwrap();
    assert_eq!(receipt["state"], "confirmed");
    assert_eq!(receipt["response"], json!({"message_id":mark["message_id"], "read":true}));
    let receipt = owner.call("receipts.get", json!({"id":moved["receipt_id"]})).await.unwrap();
    assert_eq!(receipt["state"], "confirmed");
    assert_eq!(receipt["response"]["moved"][0]["external_id"], "8:91");
    let commands = commands.lock().unwrap().clone();
    assert_eq!(commands.iter().filter(|cmd| cmd.starts_with("UID MOVE")).count(), 1);
    assert!(commands.iter().any(|cmd| cmd == "SELECT \"Reviewed orders\""));
    assert_eq!(
        commands.iter().filter(|cmd| cmd.starts_with("UID STORE")).map(String::as_str).collect::<Vec<_>>(),
        ["UID STORE 91 +FLAGS.SILENT (\\Seen)"]
    );
    k.shutdown().await;
}

async fn approved_result(k: &Kernel, asked: chausar_kernel::Error) -> Value {
    assert_eq!(asked.code, Code::ApprovalRequired);
    let id = &asked.data.as_ref().unwrap()["approval_id"];
    testkit::owner(k)
        .call("approvals.answer", json!({"id":id,"approve":true,"seen":testkit::seen(id)}))
        .await
        .unwrap();
    testkit::eventually("mail approval result", || {
        k.db().read(|db| chausar_kernel::approval::get(db, id.as_str().unwrap())).unwrap().result.is_some()
    })
    .await;
    let review = testkit::agent(k, "desk").call("approvals.get", json!({"id":id})).await.unwrap();
    assert_eq!(review["state"], "done", "{review}");
    review["result"].clone()
}

#[tokio::test]
async fn an_uncertain_move_never_supplies_a_folder_reference_even_if_manually_recorded_done() {
    let (k, input, commands) = setup("drop", Autonomy::Prepare).await;
    let owner = testkit::owner(&k);
    let item = json!({"connection_id":input["connection_id"],"message_id":input["message_ids"][0]});
    let err = owner.call("mail.move", input).await.unwrap_err();
    let receipt = err.data.unwrap()["receipt_id"].clone();
    assert_eq!(
        owner.call("mail.location", item.clone()).await.unwrap_err().data.unwrap()["receipt_id"],
        receipt
    );
    owner
        .call(
            "receipts.settle",
            json!({"id":receipt,"happened":true,"note":"Checked in the loopback mailbox."}),
        )
        .await
        .unwrap();
    assert!(owner.call("mail.location", item).await.is_err());
    assert!(!commands.lock().unwrap().iter().any(|cmd| cmd.starts_with("UID STORE")));
    k.shutdown().await;
}

#[tokio::test]
async fn partial_invalid_and_lost_answers_stay_uncertain_even_on_replay() {
    for mode in [
        "partial",
        "still",
        "old-copy",
        "ambiguous",
        "wrong-destination",
        "no-source-answer",
        "no-destination",
        "incomplete",
        "duplicate",
        "old-mapping",
        "wrong-folder",
        "wrong-source",
        "huge",
        "refused",
        "drop",
    ] {
        let (k, mut input, commands) = setup(mode, Autonomy::Prepare).await;
        let owner = testkit::owner(&k);
        let err = owner.call("mail.move", input.clone()).await.unwrap_err();
        assert_eq!(err.code, Code::Uncertain, "{mode}: {err:?}");
        assert!(err.recovery.unwrap().contains("Check Inbox"));
        let details = err.data.unwrap();
        assert!(details["receipt_id"].is_string());
        assert!(!details["unconfirmed"].as_array().unwrap().is_empty());
        if matches!(mode, "partial" | "still") {
            assert_eq!(details["still_in_inbox"], json!([input["message_ids"][1]]));
            assert_eq!(details["confirmed"][0]["message_id"], input["message_ids"][0]);
        }
        input["key"] = json!("another");
        input["message_ids"].as_array_mut().unwrap().reverse();
        let again = owner.call("mail.move", input.clone()).await.unwrap_err();
        assert_eq!(again.code, Code::Uncertain);
        assert_eq!(again.data.unwrap()["receipt_id"], details["receipt_id"]);
        input["message_ids"].as_array_mut().unwrap().truncate(1);
        let overlap = owner.call("mail.move", input).await.unwrap_err();
        assert_eq!(overlap.code, Code::Conflict);
        assert_eq!(overlap.data.unwrap()["receipt_id"], details["receipt_id"]);
        let log = commands.lock().unwrap().clone();
        assert_eq!(log.iter().filter(|c| c.starts_with("UID MOVE ")).count(), 1, "{mode}: {log:?}");
        assert!(!log.iter().any(|c| c.contains("COPY ") || c.contains("EXPUNGE") || c.contains("STORE ")));
        k.shutdown().await;
    }
}

#[tokio::test]
async fn missing_stale_or_mismatched_sources_stop_the_whole_batch_before_move() {
    for mode in ["unsupported", "missing", "wrong", "wrong-uid", "stale"] {
        let (k, input, commands) = setup(mode, Autonomy::Prepare).await;
        let err = testkit::owner(&k).call("mail.move", input).await.unwrap_err();
        assert_eq!(
            err.code,
            if mode == "unsupported" { Code::NotAllowedNow } else { Code::Conflict },
            "{mode}: {err:?}"
        );
        assert!(!commands.lock().unwrap().iter().any(|s| s.contains("MOVE ")));
        k.shutdown().await;
    }
}

#[tokio::test]
async fn a_move_needs_one_exact_selectable_list_result_before_opening_the_destination() {
    for (mode, code) in [
        ("wrong-list-name", Code::NotFound),
        ("unselectable", Code::NotFound),
        ("ambiguous-list", Code::Conflict),
    ] {
        let (k, input, commands) = setup(mode, Autonomy::Prepare).await;
        let err = testkit::owner(&k).call("mail.move", input).await.unwrap_err();
        assert_eq!(err.code, code, "{mode}: {err:?}");
        let log = commands.lock().unwrap().clone();
        assert_eq!(log, ["CAPABILITY", "LIST \"\" \"Filed orders\""], "{mode}");
        k.shutdown().await;
    }
}

#[tokio::test]
async fn approval_is_bound_to_inbox_account_source_and_destination_at_every_level() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let (k, input, commands) = setup("mapped", level).await;
        let agent = testkit::agent(&k, "desk");
        let owner = testkit::owner(&k);
        let (_, facts) = agent.facts("mail.move", &input).await.unwrap();
        assert_eq!(facts.effect, Some(Effect::Delete));
        assert_eq!(facts.account.as_deref(), Some("desk@example.test"));
        assert!(facts.shown.iter().any(|s| s.text.contains("Order 10")));
        let mut bad = input.clone();
        bad["destination"] = json!("Inbox\r\na99 UID MOVE 1 another");
        assert_eq!(agent.call("mail.move", bad).await.unwrap_err().code, Code::InvalidInput);
        let mut other = input.clone();
        other["connection_id"] = json!(common::ready_connection(&k, "mail", "other@example.test"));
        assert_eq!(agent.call("mail.move", other).await.unwrap_err().code, Code::Conflict);
        let asked = agent.call("mail.move", input.clone()).await.unwrap_err();
        assert_eq!(asked.code, Code::ApprovalRequired, "{level:?}: {asked:?}");
        let id = asked.data.unwrap()["approval_id"].clone();
        let seen = testkit::seen(&id);
        let mut edited = input.clone();
        edited["destination"] = json!("Another folder");
        assert_eq!(
            owner
                .call("approvals.answer", json!({"id":id,"approve":true,"seen":seen,"input":edited}))
                .await
                .unwrap_err()
                .code,
            Code::Conflict
        );
        owner
            .write(|tx| {
                tx.execute(
                    "UPDATE inbox_messages SET external_id='7:21' WHERE id=?",
                    [input["message_ids"][1].as_str().unwrap()],
                )?;
                Ok(())
            })
            .unwrap();
        assert_eq!(
            owner
                .call("approvals.answer", json!({"id":id,"approve":true,"seen":seen}))
                .await
                .unwrap_err()
                .code,
            Code::Conflict
        );
        assert!(commands.lock().unwrap().is_empty());
        k.shutdown().await;
    }
}

#[tokio::test]
async fn the_answered_approval_keeps_the_partial_result_and_receipt_for_the_owner() {
    for mode in ["mapped", "partial"] {
        let (k, input, commands) = setup(mode, Autonomy::Prepare).await;
        let agent = testkit::agent(&k, "desk");
        let owner = testkit::owner(&k);
        let asked = agent.call("mail.move", input.clone()).await.unwrap_err();
        assert_eq!(asked.code, Code::ApprovalRequired);
        let id = asked.data.unwrap()["approval_id"].as_str().unwrap().to_owned();
        assert!(commands.lock().unwrap().is_empty());
        owner
            .call("approvals.answer", json!({"id":id,"approve":true,"seen":testkit::seen(&id)}))
            .await
            .unwrap();
        testkit::eventually("move approval to settle", || {
            owner.read(|db| chausar_kernel::approval::get(db, &id)).unwrap().result.is_some()
        })
        .await;
        let review = owner.call("approvals.get", json!({"id":id})).await.unwrap();
        let result = &review["result"];
        let (receipt_id, state) = if mode == "partial" {
            assert_eq!(review["state"], "failed", "{result}");
            assert_eq!(result["code"], "uncertain");
            assert_eq!(result["data"]["confirmed"][0]["message_id"], input["message_ids"][0]);
            assert_eq!(result["data"]["unconfirmed"], json!([input["message_ids"][1]]));
            assert!(result["recovery"].as_str().unwrap().contains("Check Inbox"));
            (&result["data"]["receipt_id"], "uncertain")
        } else {
            assert_eq!(review["state"], "done", "{result}");
            assert_eq!(result["moved"].as_array().unwrap().len(), 2);
            (&result["receipt_id"], "confirmed")
        };
        let receipt = owner.call("receipts.get", json!({"id":receipt_id})).await.unwrap();
        assert_eq!(receipt["state"], state);
        assert_eq!(commands.lock().unwrap().iter().filter(|s| s.starts_with("UID MOVE ")).count(), 1);
        k.shutdown().await;
    }
}

use mailbox::{End, Mailbox, PLAIN, Plays, VIEW, order, serve};

async fn run(state: Mailbox, name: &str) -> (Kernel, Value, Arc<Mutex<Mailbox>>, Commands) {
    let (port, state, log) = serve(state).await;
    let (k, mut input) = account(port, Autonomy::Prepare).await;
    input["destination"] = json!(name);
    (k, input, state, log)
}

fn moves(log: &Commands) -> usize {
    log.lock().unwrap().iter().filter(|c| c.starts_with("UID MOVE ")).count()
}

// What the owner is told when a move cannot be shown to have happened, and that asking again,
// with the selection turned round, does not send a second one.
async fn uncertain(
    k: &Kernel,
    input: &Value,
    log: &Commands,
    confirmed: &[usize],
    left: &[usize],
    case: &str,
) {
    let owner = testkit::owner(k);
    let err = owner.call("mail.move", input.clone()).await.unwrap_err();
    assert_eq!(err.code, Code::Uncertain, "{case}: {err:?}");
    let data = err.data.unwrap();
    let ids = |which: &[usize]| which.iter().map(|&i| input["message_ids"][i].clone()).collect::<Vec<_>>();
    let sure = data["confirmed"].as_array().unwrap().iter().map(|v| v["message_id"].clone());
    assert_eq!(sure.collect::<Vec<_>>(), ids(confirmed), "{case}");
    let others = [0, 1].into_iter().filter(|i| !confirmed.contains(i)).collect::<Vec<_>>();
    assert_eq!(data["unconfirmed"], json!(ids(&others)), "{case}");
    assert_eq!(data["still_in_inbox"], json!(ids(left)), "{case}");
    let mut again = input.clone();
    again["message_ids"].as_array_mut().unwrap().reverse();
    again["key"] = json!("another");
    let again = owner.call("mail.move", again).await.unwrap_err();
    assert_eq!(again.data.unwrap()["receipt_id"], data["receipt_id"], "{case}");
    assert_eq!(moves(log), 1, "{case}");
}

fn both() -> Vec<u32> {
    vec![9, 10]
}

#[tokio::test]
async fn a_view_that_already_showed_each_message_confirms_it_once_it_leaves_inbox() {
    for attribute in ["\\HasNoChildren \\All", "\\Flagged", "\\important"] {
        for mapping in [false, true] {
            let plays = Plays { moves: both(), mapping, chatter: true, ..Default::default() };
            let (k, input, state, log) = run(Mailbox::new(VIEW, attribute, plays).showing(), VIEW).await;
            let out = testkit::owner(&k).call("mail.move", input.clone()).await.unwrap();
            assert_eq!(out["moved"][0]["external_id"], "8:41", "{attribute} {mapping}");
            assert_eq!(out["moved"][1]["external_id"], "8:42", "{attribute} {mapping}");
            assert!(state.lock().unwrap().inbox.is_empty());
            assert_eq!(moves(&log), 1);
            k.shutdown().await;
        }
    }
    // A view that did not yet show them gets new copies, which are proof on their own.
    let plays = Plays { moves: both(), ..Default::default() };
    let (k, input, _, _) = run(Mailbox::new(VIEW, "\\Flagged", plays), VIEW).await;
    let out = testkit::owner(&k).call("mail.move", input).await.unwrap();
    assert_eq!(out["moved"][0]["external_id"], "8:91");
    assert_eq!(out["moved"][1]["external_id"], "8:92");
    k.shutdown().await;
}

#[tokio::test]
async fn an_old_copy_proves_nothing_without_a_view_the_same_message_and_an_empty_inbox() {
    let done = |mapping| Plays { moves: both(), mapping, ..Default::default() };
    // A folder not marked as a view already had copies and received nothing new.
    for mapping in [false, true] {
        let state = Mailbox::new(PLAIN, "\\Archive", done(mapping)).showing();
        let (k, input, _, log) = run(state, PLAIN).await;
        uncertain(&k, &input, &log, &[], &[], "ordinary folder").await;
        k.shutdown().await;
    }
    // Another message that only shares the first Message-ID.
    let mut state = Mailbox::new(VIEW, "\\All", Plays { deleted: vec![9], ..done(false) }).showing();
    state.folder.get_mut(&41).unwrap().size = 7;
    let (k, input, _, log) = run(state, VIEW).await;
    uncertain(&k, &input, &log, &[1], &[], "different message").await;
    k.shutdown().await;
    // Two candidates in the view.
    for mapping in [false, true] {
        let mut state = Mailbox::new(VIEW, "\\All", done(mapping)).showing();
        state.folder.insert(43, order(9));
        let (k, input, _, log) = run(state, VIEW).await;
        let confirmed: &[usize] = if mapping { &[] } else { &[1] };
        uncertain(&k, &input, &log, confirmed, &[], "two copies").await;
        k.shutdown().await;
    }
    // Deleted by somebody else while we moved: it leaves the view too.
    let plays = Plays { moves: vec![10], deleted: vec![9], ..Default::default() };
    let (k, input, _, log) = run(Mailbox::new(VIEW, "\\All", plays).showing(), VIEW).await;
    uncertain(&k, &input, &log, &[1], &[], "deleted").await;
    k.shutdown().await;
    // The view still shows it, but so does Inbox.
    let plays = Plays { moves: vec![9], ..Default::default() };
    let (k, input, _, log) = run(Mailbox::new(VIEW, "\\All", plays).showing(), VIEW).await;
    uncertain(&k, &input, &log, &[0], &[1], "retained in view").await;
    k.shutdown().await;
}

#[tokio::test]
async fn a_message_still_in_inbox_is_never_reported_as_moved() {
    for mapping in [false, true] {
        // The server answers OK and does nothing.
        let (k, input, _, log) =
            run(Mailbox::new(PLAIN, "", Plays { mapping, ..Default::default() }), PLAIN).await;
        uncertain(&k, &input, &log, &[], &[0, 1], "ignored").await;
        k.shutdown().await;
        // It copies the second message, and may even map it, but does not remove it.
        let plays = Plays { moves: vec![9], copies: vec![10], mapping, chatter: true, ..Default::default() };
        let (k, input, _, log) = run(Mailbox::new(PLAIN, "", plays), PLAIN).await;
        uncertain(&k, &input, &log, &[0], &[1], "copied only").await;
        k.shutdown().await;
    }
}

#[tokio::test]
async fn a_refused_or_lost_answer_confirms_nothing_and_looks_at_inbox_without_moving_again() {
    for end in [End::Refused, End::Dropped] {
        for (taken, left) in [(vec![], vec![0, 1]), (vec![9], vec![1]), (both(), vec![])] {
            let plays = Plays { moves: taken, end, ..Default::default() };
            let (k, input, _, log) = run(Mailbox::new(PLAIN, "", plays), PLAIN).await;
            uncertain(&k, &input, &log, &[], &left, "refused or lost").await;
            let log = log.lock().unwrap().clone();
            assert_eq!(log.iter().filter(|c| *c == "EXAMINE INBOX").count(), 1, "{log:?}");
            k.shutdown().await;
        }
    }
}

#[tokio::test]
async fn a_line_lost_after_the_answer_keeps_only_what_the_server_mapped() {
    for mapping in [false, true] {
        let plays = Plays { moves: both(), mapping, end: End::DoneThenDropped, ..Default::default() };
        let (k, input, _, log) = run(Mailbox::new(PLAIN, "", plays), PLAIN).await;
        if mapping {
            let out = testkit::owner(&k).call("mail.move", input).await.unwrap();
            assert_eq!(out["moved"].as_array().unwrap().len(), 2);
            assert_eq!(moves(&log), 1);
        } else {
            uncertain(&k, &input, &log, &[], &[], "lost before the check").await;
        }
        k.shutdown().await;
    }
}
