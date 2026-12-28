use super::*;

const FETCH: &str = "UID FETCH 9 (UID FLAGS BODY.PEEK[HEADER.FIELDS (MESSAGE-ID)])";
const READ: &str = "UID STORE 9 +FLAGS.SILENT (\\Seen)";
const UNREAD: &str = "UID STORE 9 -FLAGS.SILENT (\\Seen)";

async fn fixture(mode: &'static str, level: Autonomy) -> (Kernel, Value, Commands) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let log = Commands::default();
    let commands = log.clone();
    tokio::spawn(async move {
        let mut seen = false;
        while let Ok((stream, _)) = listener.accept().await {
            let (read, mut write) = stream.into_split();
            let mut input = BufReader::new(read).lines();
            write.write_all(b"* OK local test\r\n").await.unwrap();
            while let Ok(Some(line)) = input.next_line().await {
                let (tag, cmd) = line.split_once(' ').unwrap();
                if !cmd.starts_with("LOGIN ") {
                    commands.lock().unwrap().push(cmd.into());
                }
                let mut status = "OK done";
                let response = match cmd {
                    _ if cmd.starts_with("LOGIN ") => String::new(),
                    "LIST \"\" \"*\"" => concat!(
                        "* LIST (\\Inbox) \"/\" INBOX\r\n",
                        "* LIST (\\Noselect) \"/\" \"Parent\"\r\n",
                        "* LIST () \"/\" {17}\r\nParent/Work &AMk-\r\n",
                        "* LIST () NIL \"Shared papers\"\r\n",
                        "* LIST () \"/\" \"Ambiguous\"\r\n",
                        "* LIST (\\NonExistent) \"/\" \"Ambiguous\"\r\n",
                    )
                    .into(),
                    "SELECT INBOX" if mode == "stale" => {
                        status = "OK [UIDVALIDITY 80] done";
                        String::new()
                    }
                    "SELECT INBOX" if mode == "read-only" => {
                        "* OK [UIDVALIDITY 7] current\r\n* OK [READ-ONLY] denied\r\n".into()
                    }
                    "SELECT INBOX" => {
                        status = "OK [UIDVALIDITY 7] done";
                        String::new()
                    }
                    FETCH => {
                        let mut exact = match mode {
                            "wrong-uid" => header(10, 9),
                            "wrong-id" => header(9, 10),
                            "ambiguous" => format!("{}{}", header(9, 9), header(9, 9)),
                            _ => header(9, 9),
                        };
                        exact = exact.replace(
                            "FLAGS ()",
                            if seen { "FLAGS (\\Seen \\Flagged)" } else { "FLAGS (\\Flagged)" },
                        );
                        exact
                    }
                    READ | UNREAD => {
                        if mode == "dropped" {
                            seen = cmd == READ;
                            break;
                        }
                        if mode != "ignored" {
                            seen = cmd == READ;
                        }
                        String::new()
                    }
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
    let (k, input) = account(port, level).await;
    let mark = json!({
        "connection_id":input["connection_id"],
        "message_id":input["message_ids"][0],
        "read":true
    });
    (k, mark, log)
}

#[tokio::test]
async fn agents_can_discover_exact_selectable_move_destinations_with_display_paths() {
    let (k, input, commands) = fixture("normal", Autonomy::Suggest).await;
    let agent = testkit::agent(&k, "desk");
    let out = agent.call("mail.folders", json!({"connection_id":input["connection_id"]})).await.unwrap();
    assert_eq!(
        out,
        json!({
            "connection_id": input["connection_id"],
            "folders": [
                {"id":"Parent/Work &AMk-", "name":"Work É", "path":["Parent","Work É"]},
                {"id":"Shared papers", "name":"Shared papers", "path":["Shared papers"]}
            ]
        })
    );
    assert_eq!(*commands.lock().unwrap(), ["LIST \"\" \"*\"", "LOGOUT"]);
    k.shutdown().await;
}

#[tokio::test]
async fn read_and_unread_only_change_seen_on_the_selected_message_and_verify_the_result() {
    let (k, mut input, commands) = fixture("normal", Autonomy::Prepare).await;
    let owner = testkit::owner(&k);
    let marked = owner.call("mail.mark_read", input.clone()).await.unwrap();
    assert_eq!(marked["message_id"], input["message_id"]);
    assert_eq!(marked["read"], true);
    assert!(marked["receipt_id"].is_string());
    assert_eq!(owner.call("mail.mark_read", input.clone()).await.unwrap()["read"], true);
    input["read"] = json!(false);
    assert_eq!(owner.call("mail.mark_read", input.clone()).await.unwrap()["read"], false);
    input["read"] = json!(true);
    assert_eq!(owner.call("mail.mark_read", input).await.unwrap()["read"], true);
    let log = commands.lock().unwrap().clone();
    assert_eq!(
        log,
        [
            "SELECT INBOX",
            FETCH,
            READ,
            FETCH,
            "SELECT INBOX",
            FETCH,
            "SELECT INBOX",
            FETCH,
            UNREAD,
            FETCH,
            "SELECT INBOX",
            FETCH,
            READ,
            FETCH,
        ]
    );
    k.shutdown().await;
}

#[tokio::test]
async fn stale_validity_read_only_mailboxes_and_mismatched_messages_prevent_store() {
    for mode in ["stale", "read-only", "wrong-uid", "wrong-id", "ambiguous"] {
        let (k, input, commands) = fixture(mode, Autonomy::Prepare).await;
        let err = testkit::owner(&k).call("mail.mark_read", input).await.unwrap_err();
        assert_eq!(err.code, Code::Conflict, "{mode}: {err:?}");
        assert!(commands.lock().unwrap().iter().all(|cmd| !cmd.starts_with("UID STORE")));
        k.shutdown().await;
    }
}

#[tokio::test]
async fn a_lost_or_unverified_store_stays_uncertain_and_a_reused_key_does_not_store_again() {
    for mode in ["dropped", "ignored"] {
        let (k, mut input, commands) = fixture(mode, Autonomy::Prepare).await;
        let owner = testkit::owner(&k);
        input["key"] = json!("read-once");
        let first = owner.call("mail.mark_read", input.clone()).await.unwrap_err();
        assert_eq!(first.code, Code::Uncertain, "{mode}: {first:?}");
        let again = owner.call("mail.mark_read", input.clone()).await.unwrap_err();
        assert_eq!(again.code, Code::Uncertain);
        let receipt = first.data.unwrap()["receipt_id"].clone();
        assert_eq!(receipt, again.data.unwrap()["receipt_id"]);
        input.as_object_mut().unwrap().remove("key");
        let retry = owner.call("mail.mark_read", input).await.unwrap_err();
        assert_eq!(retry.code, Code::Conflict);
        assert_eq!(retry.data.unwrap()["receipt_id"], receipt);
        assert_eq!(commands.lock().unwrap().iter().filter(|cmd| *cmd == READ).count(), 1);
        k.shutdown().await;
    }
}

#[tokio::test]
async fn mailbox_organization_cannot_use_a_connection_from_another_workspace() {
    let (k, input, commands) = fixture("normal", Autonomy::Autonomous).await;
    let owner = testkit::owner(&k);
    let other =
        owner.call("workspaces.create", json!({"name":"Other desk","kind":"business"})).await.unwrap();
    let elsewhere = k.ctx(chausar_kernel::Actor::Owner, other["id"].as_str());
    assert!(elsewhere.call("mail.folders", json!({"connection_id":input["connection_id"]})).await.is_err());
    assert!(elsewhere.call("mail.mark_read", input).await.is_err());
    assert!(commands.lock().unwrap().is_empty());
    k.shutdown().await;
}

#[tokio::test]
async fn a_read_status_approval_names_the_exact_mailbox_and_message_and_rejects_drift() {
    let (k, input, commands) = fixture("normal", Autonomy::Suggest).await;
    let owner = testkit::owner(&k);
    let agent = testkit::agent(&k, "desk");
    let (_, facts) = agent.facts("mail.mark_read", &input).await.unwrap();
    assert_eq!(facts.effect, Some(Effect::Act));
    assert_eq!(facts.account.as_deref(), Some("desk@example.test"));
    assert!(facts.shown.iter().any(|line| line.text.contains("Order 9")));
    let asked = agent.call("mail.mark_read", input.clone()).await.unwrap_err();
    assert_eq!(asked.code, Code::ApprovalRequired);
    let id = asked.data.unwrap()["approval_id"].clone();
    let seen = testkit::seen(&id);
    let mut edited = input.clone();
    edited["read"] = json!(false);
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
                "UPDATE inbox_messages SET external_id='8:9' WHERE id=?",
                [input["message_id"].as_str().unwrap()],
            )?;
            Ok(())
        })
        .unwrap();
    assert_eq!(
        owner.call("approvals.answer", json!({"id":id,"approve":true,"seen":seen})).await.unwrap_err().code,
        Code::Conflict
    );
    assert!(commands.lock().unwrap().is_empty());
    k.shutdown().await;
}

#[tokio::test]
async fn an_approved_read_status_change_runs_once_and_returns_a_confirmed_receipt() {
    let (k, input, commands) = fixture("normal", Autonomy::Suggest).await;
    let owner = testkit::owner(&k);
    let agent = testkit::agent(&k, "desk");
    let asked = agent.call("mail.mark_read", input.clone()).await.unwrap_err();
    assert_eq!(asked.code, Code::ApprovalRequired);
    let id = asked.data.unwrap()["approval_id"].as_str().unwrap().to_owned();
    assert!(commands.lock().unwrap().is_empty());
    owner.call("approvals.answer", json!({"id":id,"approve":true,"seen":testkit::seen(&id)})).await.unwrap();
    testkit::eventually("read status approval to settle", || {
        owner.read(|db| chausar_kernel::approval::get(db, &id)).unwrap().result.is_some()
    })
    .await;
    let review = owner.call("approvals.get", json!({"id":id})).await.unwrap();
    assert_eq!(review["state"], "done", "{review}");
    assert_eq!(review["result"]["read"], true);
    assert_eq!(review["result"]["message_id"], input["message_id"]);
    let receipt = owner.call("receipts.get", json!({"id":review["result"]["receipt_id"]})).await.unwrap();
    assert_eq!(receipt["state"], "confirmed");
    assert_eq!(*commands.lock().unwrap(), ["SELECT INBOX", FETCH, READ, FETCH]);
    k.shutdown().await;
}
