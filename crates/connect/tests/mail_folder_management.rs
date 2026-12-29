//! A loopback IMAP server only. No credentials or external accounts are needed.
#[path = "mail_folder_management/agent.rs"]
mod agent;
mod common;
#[path = "mail_folder_management/sync.rs"]
mod sync;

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
    rev2: bool,
    extra_list: String,
    messages: BTreeMap<String, u32>,
    uid_next: u32,
    exists: Exists,
    commands: Vec<String>,
    deny_rename: bool,
    lose_reply: bool,
    delete_reply: DeleteReply,
}

enum Exists {
    Count,
    Missing,
    Contradictory,
}

enum DeleteReply {
    Normal,
    LostBeforeDelete,
    LostAfterDelete,
    AcknowledgedButStillListed,
}

async fn imap() -> (u16, Arc<Mutex<State>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let folders = [("INBOX", 1), ("Orders", 7), ("Orders/Old", 8), ("Reports", 9), ("Envoy&AOk-s", 10)]
        .into_iter()
        .map(|(name, n)| (name.to_string(), n))
        .collect();
    let state = Arc::new(Mutex::new(State {
        folders,
        rev2: false,
        extra_list: String::new(),
        messages: BTreeMap::new(),
        uid_next: 5,
        exists: Exists::Count,
        commands: vec![],
        deny_rename: false,
        lose_reply: false,
        delete_reply: DeleteReply::Normal,
    }));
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
        "CAPABILITY" if state.rev2 => ("* CAPABILITY IMAP4rev2 ACL SPECIAL-USE\r\n".into(), ok),
        "CAPABILITY" => ("* CAPABILITY IMAP4rev1 ACL SPECIAL-USE\r\n".into(), ok),
        "LIST \"\" \"\"" => ("* LIST (\\Noselect) \"/\" \"\"\r\n".into(), ok),
        "LIST (SPECIAL-USE) \"\" \"*\"" => ("* LIST (\\Sent) \"/\" \"Envoy&AOk-s\"\r\n".into(), ok),
        "LIST \"\" \"*\"" => {
            let entries = state
                .folders
                .keys()
                .map(|name| format!("* LIST () \"/\" \"{name}\"\r\n"))
                .collect::<String>();
            (entries + &state.extra_list, ok)
        }
        _ if cmd.starts_with("MYRIGHTS ") => {
            let rights = if state.deny_rename { "lkr" } else { "lkxr" };
            (format!("* MYRIGHTS {} {rights}\r\n", &cmd[9..]), ok)
        }
        _ if cmd.starts_with("EXAMINE ") => {
            let folder = cmd[8..].trim_matches('"');
            match state.folders.get(folder) {
                Some(n) => {
                    let count = match state.exists {
                        Exists::Count => format!("* {} EXISTS\r\n", state.messages.get(folder).unwrap_or(&0)),
                        Exists::Missing => String::new(),
                        Exists::Contradictory => "* 0 EXISTS\r\n* 1 EXISTS\r\n".into(),
                    };
                    (
                        format!(
                            "{count}* OK [UIDVALIDITY {n}] current\r\n* OK [UIDNEXT {}] next\r\n",
                            state.uid_next
                        ),
                        ok,
                    )
                }
                None => (String::new(), "NO missing"),
            }
        }
        _ if cmd.starts_with("UID FETCH ") => (sync::fetch(cmd), ok),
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
        _ if cmd.starts_with("DELETE ") => {
            let folder = cmd[7..].trim_matches('"');
            assert_eq!(state.messages.get(folder).copied().unwrap_or_default(), 0);
            if matches!(state.delete_reply, DeleteReply::Normal | DeleteReply::LostAfterDelete) {
                assert!(state.folders.remove(folder).is_some());
            }
            let lost =
                matches!(state.delete_reply, DeleteReply::LostBeforeDelete | DeleteReply::LostAfterDelete);
            return (String::new(), ok, lost);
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

fn deletes(state: &Arc<Mutex<State>>) -> Vec<String> {
    state.lock().unwrap().commands.iter().filter(|cmd| cmd.starts_with("DELETE ")).cloned().collect()
}

#[tokio::test]
async fn owner_deletes_one_reviewed_empty_leaf_and_replay_returns_the_same_receipt() {
    let (port, state) = imap().await;
    let k = common::kernel(None).await;
    let owner = testkit::owner(&k);
    let account = add_account(&k, "desk@example.test", port);
    let delete = edit(account.clone(), json!({"kind":"delete","folder":"Orders/Old"}));
    let reviewed = owner.call(REVIEW, delete.clone()).await.unwrap();
    assert_eq!(reviewed["source"], "Orders/Old");
    assert!(reviewed["destination"].is_null());
    let request = apply(delete, reviewed, "delete-leaf");
    let ws = testkit::first_workspace(&k);
    for actor in [
        testkit::agent(&k, "desk").actor,
        Actor::Person { device_id: "test-device".into(), role: Role::Viewer },
        Actor::system("test"),
    ] {
        assert!(k.ctx(actor, Some(&ws)).call(CHANGE, request.clone()).await.is_err());
    }
    assert!(deletes(&state).is_empty());
    let mut forged = request.clone();
    forged["change"]["folder"] = json!("Reports");
    assert_eq!(owner.call(CHANGE, forged).await.unwrap_err().code, Code::Conflict);
    let result = owner.call(CHANGE, request.clone()).await.unwrap();
    assert_eq!(result["source"], "Orders/Old");
    assert!(result["destination"].is_null());
    let receipt = owner.call("receipts.get", json!({"id":result["receipt_id"]})).await.unwrap();
    assert_eq!(receipt["state"], "confirmed");
    assert_eq!(receipt["response"]["deleted"], true);
    assert_eq!(owner.call(CHANGE, request).await.unwrap(), result);
    assert_eq!(deletes(&state), ["DELETE \"Orders/Old\""]);
    let folders = owner.call(CATALOG, account).await.unwrap();
    let folders = folders.as_array().unwrap();
    assert!(folders.iter().all(|folder| folder["id"] != "Orders/Old"));
    assert!(folders.iter().any(|folder| folder["id"] == "Orders" && folder["can_delete"] == true));
    assert!(state.lock().unwrap().commands.iter().all(|cmd| {
        ["CAPABILITY", "LIST ", "MYRIGHTS ", "EXAMINE ", "DELETE "]
            .iter()
            .any(|prefix| cmd.starts_with(*prefix))
    }));
    k.shutdown().await;
}

#[tokio::test]
async fn deletion_refuses_protected_ambiguous_enrolled_and_changed_folders() {
    let (port, state) = imap().await;
    let k = common::kernel(None).await;
    let owner = testkit::owner(&k);
    let account = add_account(&k, "desk@example.test", port);
    let delete = |folder: &str| edit(account.clone(), json!({"kind":"delete","folder":folder}));
    for folder in ["INBOX", "Orders", "Envoy&AOk-s", "reports", "unknown"] {
        assert!(owner.call(REVIEW, delete(folder)).await.is_err());
    }
    state.lock().unwrap().folders.insert("reports".into(), 22);
    let catalog = owner.call(CATALOG, account.clone()).await.unwrap();
    for folder in catalog.as_array().unwrap() {
        if ["INBOX", "Orders", "Envoy&AOk-s", "Reports", "reports"].contains(&folder["id"].as_str().unwrap())
        {
            assert_eq!(folder["can_delete"], false);
        }
    }
    assert!(owner.call(REVIEW, delete("Reports")).await.is_err());
    state.lock().unwrap().folders.remove("reports");

    let mut choose = account.clone();
    choose["folder_id"] = json!("Reports");
    choose["enabled"] = json!(true);
    owner.call("connections.mail_choose_folder", choose.clone()).await.unwrap();
    assert_eq!(owner.call(REVIEW, delete("Reports")).await.unwrap_err().code, Code::Conflict);
    choose["enabled"] = json!(false);
    owner.call("connections.mail_choose_folder", choose).await.unwrap();

    for count in [Exists::Missing, Exists::Contradictory] {
        state.lock().unwrap().exists = count;
        assert_eq!(owner.call(REVIEW, delete("Reports")).await.unwrap_err().code, Code::NotAllowedNow);
    }
    {
        let mut state = state.lock().unwrap();
        state.exists = Exists::Count;
        state.messages.insert("Reports".into(), 1);
    }
    assert_eq!(owner.call(REVIEW, delete("Reports")).await.unwrap_err().code, Code::Conflict);
    state.lock().unwrap().messages.clear();
    let review = owner.call(REVIEW, delete("Reports")).await.unwrap();
    let attempt = |key| apply(delete("Reports"), review.clone(), key);
    state.lock().unwrap().folders.insert("Reports/Later".into(), 42);
    assert!(owner.call(CHANGE, attempt("new-subfolder")).await.is_err());
    state.lock().unwrap().folders.remove("Reports/Later");
    state.lock().unwrap().messages.insert("Reports".into(), 1);
    assert_eq!(owner.call(CHANGE, attempt("new-mail")).await.unwrap_err().code, Code::Conflict);
    {
        let mut state = state.lock().unwrap();
        state.messages.clear();
        state.uid_next += 1;
    }
    assert_eq!(owner.call(CHANGE, attempt("new-checkpoint")).await.unwrap_err().code, Code::Conflict);
    state.lock().unwrap().uid_next -= 1;
    state.lock().unwrap().folders.insert("Reports".into(), 99);
    assert_eq!(owner.call(CHANGE, attempt("new-identity")).await.unwrap_err().code, Code::Conflict);
    state.lock().unwrap().folders.insert("Reports".into(), 9);
    state.lock().unwrap().deny_rename = true;
    assert_eq!(owner.call(CHANGE, attempt("revoked-right")).await.unwrap_err().code, Code::Denied);
    assert!(deletes(&state).is_empty());
    k.shutdown().await;
}

#[tokio::test]
async fn uncertain_deletion_is_checked_without_resending_and_needs_a_new_review_after_settlement() {
    for (reply, present) in [
        (DeleteReply::LostBeforeDelete, true),
        (DeleteReply::AcknowledgedButStillListed, true),
        (DeleteReply::LostAfterDelete, false),
    ] {
        let (port, state) = imap().await;
        let k = common::kernel(None).await;
        let owner = testkit::owner(&k);
        let account = add_account(&k, "desk@example.test", port);
        let delete = edit(account.clone(), json!({"kind":"delete","folder":"Reports"}));
        let review = owner.call(REVIEW, delete.clone()).await.unwrap();
        let request = apply(delete.clone(), review.clone(), "delete-uncertain");
        state.lock().unwrap().delete_reply = reply;
        let failure = owner.call(CHANGE, request.clone()).await.unwrap_err();
        assert_eq!(failure.code, Code::Uncertain);
        let id = failure.data.unwrap()["receipt_id"].clone();
        let same = owner.call(CHANGE, request.clone()).await.unwrap_err();
        assert_eq!(same.code, Code::Uncertain);
        assert_eq!(same.data.unwrap()["receipt_id"], id);
        let other = apply(delete.clone(), review.clone(), "delete-bypass");
        let blocked = owner.call(CHANGE, other.clone()).await.unwrap_err();
        assert_eq!(blocked.code, Code::Conflict);
        assert_eq!(blocked.data.unwrap()["receipt_id"], id);

        let folders = owner.call(CATALOG, account.clone()).await.unwrap();
        assert_eq!(folders.as_array().unwrap().iter().any(|folder| folder["id"] == "Reports"), present);
        if present {
            let mut choose = account;
            choose["folder_id"] = json!("Reports");
            choose["enabled"] = json!(true);
            let blocked = owner.call("connections.mail_choose_folder", choose).await.unwrap_err();
            assert_eq!(blocked.code, Code::Conflict);
            assert_eq!(blocked.data.unwrap()["receipt_id"], id);
        }
        assert_eq!(deletes(&state), ["DELETE \"Reports\""]);
        let receipt = owner.call("receipts.get", json!({"id":id})).await.unwrap();
        assert_eq!(receipt["state"], "uncertain");
        let settled =
            owner.call("receipts.settle", json!({"id":id,"happened":!present,"attempt":1})).await.unwrap();
        assert_eq!(settled["state"], if present { "not_done" } else { "confirmed" });
        for retry in [request, other] {
            assert_eq!(owner.call(CHANGE, retry).await.unwrap_err().code, Code::Conflict);
        }
        assert_eq!(deletes(&state), ["DELETE \"Reports\""]);
        if present {
            let new_review = owner.call(REVIEW, delete.clone()).await.unwrap();
            assert_ne!(new_review, review);
            state.lock().unwrap().delete_reply = DeleteReply::Normal;
            owner.call(CHANGE, apply(delete, new_review, "delete-new-review")).await.unwrap();
            assert_eq!(deletes(&state), ["DELETE \"Reports\"", "DELETE \"Reports\""]);
        }
        k.shutdown().await;
    }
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
