//! A loopback IMAP server only. No credentials or external accounts are needed.
mod common;

use chausar_connect::connection;
use chausar_kernel::{Actor, Code, Kernel, Role, Secret, testkit};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

const CATALOG: &str = "connections.mail_folder_catalog";
const REVIEW: &str = "connections.mail_folder_review";
const CHANGE: &str = "connections.mail_folder_change";

struct State {
    folders: BTreeMap<String, u32>,
    commands: Vec<String>,
    deny_rename: bool,
    lose_reply: bool,
}

async fn imap() -> (u16, Arc<Mutex<State>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let folders = [("INBOX", 1), ("Orders", 7), ("Orders/Old", 8), ("Reports", 9), ("Envoy&AOk-s", 10)]
        .into_iter()
        .map(|(name, n)| (name.to_string(), n))
        .collect();
    let state =
        Arc::new(Mutex::new(State { folders, commands: vec![], deny_rename: false, lose_reply: false }));
    let server = state.clone();
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let server = server.clone();
            tokio::spawn(async move {
                let (r, mut w) = socket.into_split();
                let mut lines = BufReader::new(r).lines();
                if w.write_all(b"* OK loopback fixture\r\n").await.is_err() {
                    return;
                }
                while let Ok(Some(line)) = lines.next_line().await {
                    let (tag, cmd) = line.split_once(' ').unwrap();
                    let (response, status, lost) = {
                        let mut state = server.lock().unwrap();
                        if !cmd.starts_with("LOGIN ") {
                            state.commands.push(cmd.to_owned());
                        }
                        reply(cmd, &mut state)
                    };
                    if lost || w.write_all(format!("{response}{tag} {status}\r\n").as_bytes()).await.is_err()
                    {
                        break;
                    }
                }
            });
        }
    });
    (port, state)
}

fn reply(cmd: &str, state: &mut State) -> (String, &'static str, bool) {
    let ok = "OK done";
    let (response, status) = match cmd {
        _ if cmd.starts_with("LOGIN ") => (String::new(), ok),
        "CAPABILITY" => ("* CAPABILITY IMAP4rev1 ACL SPECIAL-USE\r\n".into(), ok),
        "LIST \"\" \"\"" => ("* LIST (\\Noselect) \"/\" \"\"\r\n".into(), ok),
        "LIST (SPECIAL-USE) \"\" \"*\"" => ("* LIST (\\Sent) \"/\" \"Envoy&AOk-s\"\r\n".into(), ok),
        "LIST \"\" \"*\"" => {
            (state.folders.keys().map(|name| format!("* LIST () \"/\" \"{name}\"\r\n")).collect(), ok)
        }
        _ if cmd.starts_with("MYRIGHTS ") => {
            let rights = if state.deny_rename { "lkr" } else { "lkxr" };
            (format!("* MYRIGHTS {} {rights}\r\n", &cmd[9..]), ok)
        }
        _ if cmd.starts_with("EXAMINE ") => {
            let folder = cmd[8..].trim_matches('"');
            match state.folders.get(folder) {
                Some(n) => (format!("* OK [UIDVALIDITY {n}] current\r\n"), ok),
                None => (String::new(), "NO missing"),
            }
        }
        _ if cmd.starts_with("CREATE ") => {
            let folder = cmd[7..].trim_matches('"');
            assert!(!state.folders.contains_key(folder));
            state.folders.insert(folder.to_owned(), 21);
            return (String::new(), ok, state.lose_reply);
        }
        _ if cmd.starts_with("RENAME ") => {
            let (from, to) = cmd[8..].split_once("\" \"").unwrap();
            let n = state.folders.remove(from.trim_start_matches('"')).unwrap();
            assert!(state.folders.insert(to.trim_end_matches('"').to_owned(), n).is_none());
            return (String::new(), ok, state.lose_reply);
        }
        _ => (String::new(), "BAD unexpected"),
    };
    (response, status, false)
}

fn add_account(k: &Kernel, address: &str, port: u16) -> Value {
    let id = common::ready_connection(k, "mail", address);
    k.db().write(|tx| {
        let cfg = json!({"plain":true,"address":address,"imap_host":"127.0.0.1","imap_port":port,"smtp_host":"127.0.0.1"});
        tx.execute("UPDATE connections SET config=? WHERE id=?", [&cfg.to_string(), &id])?;
        k.vault().put(tx, &connection::secret_name(&id,"password"), &Secret::new("fixture"))?;
        Ok(())
    }).unwrap();
    json!({"connection_id":id,"account_id":address})
}

fn edit(mut account: Value, change: Value) -> Value {
    account["change"] = change;
    account
}

fn apply(mut edit: Value, review: Value, key: &str) -> Value {
    edit["review"] = review;
    edit["key"] = json!(key);
    edit
}

#[tokio::test]
async fn reviewed_nested_creation_and_leaf_rename_are_exact_and_receipted() {
    let (port, state) = imap().await;
    let k = common::kernel(None).await;
    let owner = testkit::owner(&k);
    let account = add_account(&k, "folders@example.test", port);
    let folders = owner.call(CATALOG, account.clone()).await.unwrap();
    let folders = folders.as_array().unwrap();
    let folder = |id: &str| folders.iter().find(|row| row["id"] == id).unwrap();
    assert_eq!(folder("INBOX")["can_rename"], false);
    assert_eq!(folder("Orders")["can_rename"], false);
    assert_eq!(folder("Envoy&AOk-s")["can_rename"], false);
    assert_eq!(folder("Orders/Old")["can_rename"], true);
    let create = edit(account.clone(), json!({"kind":"create","parent":"Orders","name":"Éducation"}));
    let reviewed = owner.call(REVIEW, create.clone()).await.unwrap();
    assert_eq!(reviewed["destination"], "Orders/&AMk-ducation");
    let request = apply(create, reviewed, "create-1");
    let created = owner.call(CHANGE, request.clone()).await.unwrap();
    assert!(created["receipt_id"].is_string());
    assert_eq!(owner.call(CHANGE, request).await.unwrap(), created);
    let rename = edit(account, json!({"kind":"rename","folder":"Orders/Old","name":"Reviewed"}));
    let reviewed = owner.call(REVIEW, rename.clone()).await.unwrap();
    assert_eq!(reviewed["destination"], "Orders/Reviewed");
    let renamed = owner.call(CHANGE, apply(rename, reviewed, "rename-1")).await.unwrap();
    let receipt = owner.call("receipts.get", json!({"id":renamed["receipt_id"]})).await.unwrap();
    assert_eq!(receipt["response"]["source_uid_validity"], 8);
    assert_eq!(receipt["response"]["preserved"], true);
    let mutations = state
        .lock()
        .unwrap()
        .commands
        .iter()
        .filter(|cmd| cmd.starts_with("CREATE ") || cmd.starts_with("RENAME ") || cmd.starts_with("DELETE "))
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(mutations, ["CREATE \"Orders/&AMk-ducation\"", "RENAME \"Orders/Old\" \"Orders/Reviewed\""]);
    k.shutdown().await;
}

#[tokio::test]
async fn stale_identity_protected_folders_and_revoked_rights_refuse_before_writing() {
    let (port, state) = imap().await;
    let k = common::kernel(None).await;
    let owner = testkit::owner(&k);
    let account = add_account(&k, "desk@example.test", port);
    for change in [
        json!({"kind":"rename","folder":"INBOX","name":"New"}),
        json!({"kind":"rename","folder":"Envoy&AOk-s","name":"New"}),
        json!({"kind":"rename","folder":"Orders","name":"New"}),
        json!({"kind":"create","name":"Inbox"}),
        json!({"kind":"create","name":"Path/child"}),
        json!({"kind":"create","name":"wild%card"}),
        json!({"kind":"delete","folder":"Reports"}),
    ] {
        assert!(owner.call(REVIEW, edit(account.clone(), change)).await.is_err());
    }
    let rename = edit(account.clone(), json!({"kind":"rename","folder":"Reports","name":"Finished"}));
    let reviewed = owner.call(REVIEW, rename.clone()).await.unwrap();
    let request = apply(rename, reviewed, "rename-2");
    let command_count = state.lock().unwrap().commands.len();
    let mut mismatched = request.clone();
    mismatched["account_id"] = json!("another@example.test");
    assert_eq!(owner.call(CHANGE, mismatched).await.unwrap_err().code, Code::Conflict);
    let other = owner.call("workspaces.create", json!({"name":"Other","kind":"business"})).await.unwrap();
    let ws = testkit::first_workspace(&k);
    assert!(k.ctx(Actor::Owner, other["id"].as_str()).call(CHANGE, request.clone()).await.is_err());
    for actor in [
        testkit::agent(&k, "desk").actor,
        Actor::Person { device_id: "test-device".into(), role: Role::Viewer },
        Actor::system("test"),
    ] {
        assert!(k.ctx(actor, Some(&ws)).call(CHANGE, request.clone()).await.is_err());
    }
    assert_eq!(state.lock().unwrap().commands.len(), command_count);

    let other_account = add_account(&k, "alternate@example.test", port);
    let mut wrong_mailbox = request.clone();
    wrong_mailbox["connection_id"] = other_account["connection_id"].clone();
    wrong_mailbox["account_id"] = other_account["account_id"].clone();
    assert_eq!(owner.call(CHANGE, wrong_mailbox).await.unwrap_err().code, Code::Conflict);

    state.lock().unwrap().deny_rename = true;
    assert_eq!(owner.call(CHANGE, request.clone()).await.unwrap_err().code, Code::Denied);
    {
        let mut state = state.lock().unwrap();
        state.deny_rename = false;
        state.folders.insert("Reports".into(), 99);
    }
    assert_eq!(owner.call(CHANGE, request).await.unwrap_err().code, Code::Conflict);
    assert!(state.lock().unwrap().commands.iter().all(|cmd| !cmd.starts_with("RENAME ")));
    k.shutdown().await;
}

#[tokio::test]
async fn a_lost_reply_blocks_even_a_different_attempt_until_reviewed_in_activity() {
    let (port, state) = imap().await;
    let k = common::kernel(None).await;
    let owner = testkit::owner(&k);
    let account = add_account(&k, "desk@example.test", port);
    let create = edit(account.clone(), json!({"kind":"create","name":"Project"}));
    let reviewed = owner.call(REVIEW, create.clone()).await.unwrap();
    state.lock().unwrap().lose_reply = true;
    let request = apply(create, reviewed, "create-drop");
    let lost = owner.call(CHANGE, request.clone()).await.unwrap_err();
    assert_eq!(lost.code, Code::Uncertain);
    let id = lost.data.unwrap()["receipt_id"].clone();
    let again = owner.call(CHANGE, request).await.unwrap_err();
    assert_eq!(again.code, Code::Uncertain);
    assert_eq!(again.data.unwrap()["receipt_id"], id);
    let other = edit(account, json!({"kind":"create","name":"Other project"}));
    let reviewed = owner.call(REVIEW, other.clone()).await.unwrap();
    let blocked = owner.call(CHANGE, apply(other, reviewed, "create-other")).await.unwrap_err();
    assert_eq!(blocked.code, Code::Conflict);
    assert_eq!(blocked.data.unwrap()["receipt_id"], id);
    assert_eq!(state.lock().unwrap().commands.iter().filter(|cmd| cmd.starts_with("CREATE ")).count(), 1);
    k.shutdown().await;
}
