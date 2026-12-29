//! Exercise the agent's approval through the same loopback server as owner folder changes.
use super::*;
use chausar_kernel::{
    Autonomy, Ctx, Effect, Module, Setup,
    approval::{self, Approval, ApprovalState},
};

const CHECK: &str = "mail.review_folder_deletion";
const DELETE: &str = "mail.delete_folder";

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

fn folder(account: &Value, name: &str) -> Value {
    json!({"connection_id":account["connection_id"], "folder":name})
}

async fn ask(agent: &Ctx, request: &Value) -> String {
    let err = agent.call("tools.call", json!({"name":DELETE, "input":request})).await.unwrap_err();
    assert_eq!(err.code, Code::ApprovalRequired, "{err:?}");
    err.data.unwrap()["approval_id"].as_str().unwrap().to_owned()
}

async fn approve(owner: &Ctx, id: &str) -> Approval {
    owner.call("approvals.answer", json!({"id":id,"approve":true,"seen":testkit::seen(id)})).await.unwrap();
    let load = || owner.read(|db| approval::get(db, id)).unwrap();
    testkit::eventually("folder approval result", || load().result.is_some()).await;
    load()
}

#[tokio::test]
async fn only_a_fixed_owner_approval_deletes_the_exact_empty_leaf() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let (port, state) = imap().await;
        let k = testkit::kernel(vec![Box::new(chausar_connect::Connect::default()), Box::new(Level(level))])
            .await;
        let account = add_account(&k, "desk@example.test", port);
        let agent = testkit::agent(&k, "desk");
        let owner = testkit::owner(&k);
        owner
            .call(
                "permissions.save",
                json!({"policy":{"title":"Mail", "rule":"allow","scope":{"tools":[DELETE]}}}),
            )
            .await
            .unwrap();
        let request = agent.call(CHECK, folder(&account, "Orders/Old")).await.unwrap();
        let read_commands = state.lock().unwrap().commands.len();
        let id = ask(&agent, &request).await;
        let a = owner.read(|db| approval::get(db, &id)).unwrap();
        assert_eq!(a.effect, Effect::Delete);
        assert_eq!(a.facts.account.as_deref(), Some("desk@example.test"));
        assert!(a.facts.shown.iter().any(|s| s.text == "Orders/Old"));
        assert!(a.facts.shown.iter().any(|s| s.text.contains("replacement folder")));
        let mut edited = request.clone();
        edited["folder"] = json!("Reports");
        assert!(
            owner
                .call("approvals.answer", json!({"id":id,"approve":true,"seen":a.facts.bound,"input":edited}))
                .await
                .is_err()
        );
        assert!(
            owner.call("approvals.answer", json!({"id":id,"approve":true,"seen":"wrong"})).await.is_err()
        );
        for actor in [
            Actor::Owner,
            Actor::system("test"),
            Actor::Person { device_id: "peer".into(), role: Role::Viewer },
        ] {
            assert!(
                k.ctx(actor, Some(&testkit::first_workspace(&k)))
                    .call(DELETE, request.clone())
                    .await
                    .is_err()
            );
        }
        assert_eq!(state.lock().unwrap().commands.len(), read_commands);
        assert!(deletes(&state).is_empty());
        let done = approve(&owner, &id).await;
        assert_eq!(done.state, ApprovalState::Done, "{done:?}");
        let result = done.result.unwrap();
        assert_eq!(result["source"], "Orders/Old");
        let receipt = owner.call("receipts.get", json!({"id":result["receipt_id"]})).await.unwrap();
        assert_eq!(receipt["tool"], CHANGE);
        assert_eq!(receipt["response"]["deleted"], true);
        assert_eq!(deletes(&state), ["DELETE \"Orders/Old\""]);
        assert!(state.lock().unwrap().commands.iter().all(|cmd| {
            ["CAPABILITY", "LIST ", "MYRIGHTS ", "EXAMINE ", "DELETE "].iter().any(|p| cmd.starts_with(p))
        }));
        k.shutdown().await;
    }
}

#[tokio::test]
async fn unsupported_accounts_protected_folders_and_changed_reviews_never_delete() {
    let (port, state) = imap().await;
    let k = common::kernel(None).await;
    let account = add_account(&k, "desk@example.test", port);
    let agent = testkit::agent(&k, "desk");
    let owner = testkit::owner(&k);
    let other = common::ready_connection(&k, "gmail", "other@example.test");
    assert!(agent.call(CHECK, json!({"connection_id":other,"folder":"Reports"})).await.is_err());
    let workspace = owner.call("workspaces.create", json!({"name":"Other","kind":"business"})).await.unwrap();
    let elsewhere = k.ctx(agent.actor.clone(), workspace["id"].as_str());
    assert!(elsewhere.call(CHECK, folder(&account, "Reports")).await.is_err());
    assert!(state.lock().unwrap().commands.is_empty());
    for name in ["INBOX", "Orders", "Envoy&AOk-s", "reports"] {
        assert!(agent.call(CHECK, folder(&account, name)).await.is_err());
    }
    let target = folder(&account, "Reports");
    let request = agent.call(CHECK, target.clone()).await.unwrap();
    assert!(elsewhere.call(DELETE, request.clone()).await.is_err());
    let mut wrong = request.clone();
    wrong["account_id"] = json!("other@example.test");
    assert!(agent.call(DELETE, wrong).await.is_err());
    let id = ask(&agent, &request).await;
    owner.call("approvals.answer", json!({"id":id,"approve":false})).await.unwrap();
    assert!(deletes(&state).is_empty());
    let id = ask(&agent, &request).await;
    state.lock().unwrap().exists = Exists::Missing;
    assert_eq!(approve(&owner, &id).await.state, ApprovalState::Failed);
    state.lock().unwrap().exists = Exists::Count;
    let id = ask(&agent, &request).await;
    state.lock().unwrap().messages.insert("Reports".into(), 1);
    assert_eq!(approve(&owner, &id).await.state, ApprovalState::Failed);
    assert!(agent.call(CHECK, target.clone()).await.is_err());
    state.lock().unwrap().messages.clear();
    let id = ask(&agent, &request).await;
    state.lock().unwrap().uid_next += 1;
    assert_eq!(approve(&owner, &id).await.state, ApprovalState::Failed);
    let request = agent.call(CHECK, target.clone()).await.unwrap();
    let id = ask(&agent, &request).await;
    state.lock().unwrap().folders.insert("Reports".into(), 72);
    assert_eq!(approve(&owner, &id).await.state, ApprovalState::Failed);
    let request = agent.call(CHECK, target).await.unwrap();
    let id = ask(&agent, &request).await;
    let key = connection::secret_name(account["connection_id"].as_str().unwrap(), "password");
    k.db().write(|tx| k.vault().put(tx, &key, &Secret::new("replacement"))).unwrap();
    assert!(
        owner
            .call("approvals.answer", json!({"id":id,"approve":true,"seen":testkit::seen(&id)}))
            .await
            .is_err()
    );
    assert!(deletes(&state).is_empty());
    k.shutdown().await;
}

#[tokio::test]
async fn a_lost_reply_blocks_agent_and_owner_until_the_receipt_is_settled() {
    let (port, state) = imap().await;
    let k = common::kernel(None).await;
    let account = add_account(&k, "desk@example.test", port);
    let agent = testkit::agent(&k, "desk");
    let owner = testkit::owner(&k);
    let delete = edit(account.clone(), json!({"kind":"delete","folder":"Reports"}));
    let reviewed = owner.call(REVIEW, delete.clone()).await.unwrap();
    let target = folder(&account, "Reports");
    let request = agent.call(CHECK, target.clone()).await.unwrap();
    let id = ask(&agent, &request).await;
    state.lock().unwrap().delete_reply = DeleteReply::LostBeforeDelete;
    let failed = approve(&owner, &id).await;
    assert_eq!(failed.state, ApprovalState::Failed);
    let err: chausar_kernel::Error = serde_json::from_value(failed.result.unwrap()).unwrap();
    assert_eq!(err.code, Code::Uncertain);
    let receipt = err.data.unwrap()["receipt_id"].clone();
    for blocked in [
        agent.call(CHECK, target.clone()).await,
        agent.call(DELETE, request.clone()).await,
        owner.call(CHANGE, apply(delete, reviewed, "another-attempt")).await,
    ] {
        assert_eq!(blocked.unwrap_err().data.unwrap()["receipt_id"], receipt);
    }
    owner.call("receipts.settle", json!({"id":receipt,"happened":false,"attempt":1})).await.unwrap();
    let id = ask(&agent, &request).await;
    assert_eq!(approve(&owner, &id).await.state, ApprovalState::Failed);
    assert_ne!(agent.call(CHECK, target).await.unwrap(), request);
    assert_eq!(deletes(&state), ["DELETE \"Reports\""]);
    k.shutdown().await;
}

#[tokio::test]
async fn folder_check_approval_is_local_and_bound_to_the_mailbox_and_credential() {
    // Even a connection without a command would leave a socket waiting here.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let k = common::kernel(None).await;
    let account = add_account(&k, "desk@example.test", port);
    let other = add_account(&k, "other@example.test", port);
    let agent = testkit::agent(&k, "desk");
    let owner = testkit::owner(&k);
    owner
        .call(
            "permissions.save",
            json!({"policy":{
                "title":"Review folder checks", "rule":"ask", "scope":{"tools":[CHECK]}
            }}),
        )
        .await
        .unwrap();

    let input = folder(&account, "Orders/Old");
    let err = agent.call(CHECK, input.clone()).await.unwrap_err();
    assert_eq!(err.code, Code::ApprovalRequired, "{err:?}");
    let id = err.data.unwrap()["approval_id"].as_str().unwrap().to_owned();
    let a = owner.read(|db| approval::get(db, &id)).unwrap();
    assert_eq!(a.effect, Effect::Fetch);
    let rows = &a.facts.shown;
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].text, "desk@example.test");
    assert_eq!(rows[1].text, "Orders/Old");
    assert!(rows[2].text.contains("separate approval"));
    assert!(rows.iter().all(|row| !row.written));
    assert!(!json!(rows).to_string().contains("fixture"));
    assert_eq!(approval::now(&owner, &a, &input).await.unwrap().bound, a.facts.bound);
    for edit in [folder(&other, "Orders/Old"), folder(&account, "Reports")] {
        let preview = approval::now(&owner, &a, &edit).await.unwrap();
        assert_ne!(preview.content, a.facts.content);
        assert_ne!(preview.bound, a.facts.bound);
    }
    let key = connection::secret_name(account["connection_id"].as_str().unwrap(), "password");
    k.db().write(|tx| k.vault().put(tx, &key, &Secret::new("replacement"))).unwrap();
    let err = owner
        .call("approvals.answer", json!({"id":id,"approve":true,"seen":a.facts.bound}))
        .await
        .unwrap_err();
    assert_eq!(err.code, Code::Conflict);
    owner
        .call(
            "permissions.save",
            json!({"policy":{
                "title":"Restricted mail folder", "rule":"deny",
                "scope":{"tools":[CHECK],"connectors":["mail"],"object_ids":["Orders/Old"]}
            }}),
        )
        .await
        .unwrap();
    let missing = json!({"connection_id":"missing", "folder":"Orders/Old"});
    assert_eq!(agent.call(CHECK, missing).await.unwrap_err().code, Code::Denied);
    assert_eq!(listener.accept().unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
    k.shutdown().await;
}
