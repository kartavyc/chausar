//! Two offline engines, real workspace and agent operations, no worker or provider startup.

use chausar_kernel::{Actor, Clock, Code, Ctx, Kernel, Role, testkit};
use chausar_server::transfer;
use serde_json::{Value, json};
use std::path::PathBuf;

const EXPORT: &str = "transfer.instance_export";
const PREVIEW: &str = "transfer.instance_preview";
const APPLY: &str = "transfer.instance_apply";

fn engine() -> Kernel {
    testkit::open(
        testkit::temp_home(),
        Clock::manual(testkit::START),
        vec![
            Box::new(chausar_server::ServerModule::default()),
            Box::new(chausar_providers::manage::Providers::known(&[])),
            Box::new(chausar_agents::Agents),
        ],
    )
}

async fn ok(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

async fn setup(c: &Ctx) -> Value {
    let s = ok(
        c,
        "skills.save",
        json!({
            "name":"review", "description":"Read the notes", "body":"Summarize the notes.",
            "files":[{"path":"example.txt","text":"Example notes"}]
        }),
    )
    .await;
    ok(
        c,
        "agents.create",
        json!({
            "name":"Writer", "role":"Editor", "instructions":"Review each draft.",
            "autonomy":"autonomous", "network":true, "skills":[s["id"]], "tools":["*"],
            "browser_profile":"local-only"
        }),
    )
    .await
}

async fn language(c: &Ctx, value: &str) {
    ok(c, "settings.set", json!({"key":"browser.language","value":value})).await;
}

async fn export(c: &Ctx) -> (Value, PathBuf) {
    let result = ok(c, EXPORT, json!({"include_settings":true})).await;
    assert!(result["url"].as_str().unwrap().starts_with("/transfer/out/"));
    assert_eq!(result["name"], "chausar-transfer.zip");
    let id: String = c.read(|db| Ok(db.query_row(
        "SELECT id FROM transfer_files WHERE direction='out' AND token_hash IS NOT NULL ORDER BY rowid DESC LIMIT 1",[],|r|r.get(0),
    )?)).unwrap();
    (result, transfer::path_of(&c.k, &id).unwrap())
}

fn joined(k: &Kernel) -> Ctx {
    k.db().write(|tx| {
        tx.execute("INSERT INTO devices(id,name,role,token_hash,created_at) VALUES('desk','Desk','owner','fixture',0)", [])?;
        Ok(())
    }).unwrap();
    testkit::owner(k).with_device(Some("desk"), true).with_remote_origin(true)
}

// Keep the upload owner marker used by the HTTP transfer transport, without opening a listener.
fn upload_to_desk(k: &Kernel, path: &std::path::Path) -> String {
    let id = transfer::receive_file(k, path).unwrap();
    k.db()
        .write(|tx| {
            tx.execute("UPDATE transfer_files SET name='upload:desk' WHERE id=?", [&id])?;
            Ok(())
        })
        .unwrap();
    id
}

fn choice(id: &str, preview: &Value) -> Value {
    let writer = preview["agents"].as_array().unwrap().iter().find(|a| a["name"] == "Writer").unwrap();
    json!({"file_id":id,"seen":preview["seen"],"keys":[writer["key"]],"include_settings":true})
}

#[tokio::test]
async fn a_joined_owner_can_copy_across_workspaces_and_only_the_selection_arrives() {
    let from = engine();
    let source = joined(&from);
    let original = setup(&source).await;
    language(&source, "hi").await;
    ok(&source, "settings.set", json!({"key":"fixture","value":"stay-here"})).await;
    ok(&source, "agents.create", json!({"name":"Private","instructions":"password=fixture-only"})).await;
    let second = ok(&source, "workspaces.create", json!({"name":"Elsewhere","kind":"business"})).await;
    let other = from.ctx(Actor::Owner, second["id"].as_str());
    ok(&other, "agents.create", json!({"name":"Another","skills":["@none"]})).await;
    let (out, path) = export(&source).await;
    assert_eq!(out["agents"], 2);
    assert_eq!(out["skills"], 1);
    assert_eq!(out["skipped"], 1);
    assert_eq!(out["settings"], json!(["browser.language = hi"]));
    let data = std::fs::read(&path).unwrap();
    assert!(data.starts_with(b"PK\x03\x04"));
    let text = String::from_utf8_lossy(&data);
    for private in ["local-only", "fixture-only", "stay-here", "autonomous", original["id"].as_str().unwrap()]
    {
        assert!(!text.contains(private));
    }
    let to = engine();
    let dest = testkit::owner(&to);
    let existing = setup(&dest).await;
    let id = transfer::receive_file(&to, &path).unwrap();
    let before = ok(&dest, "agents.list", json!({})).await;
    let preview = ok(&dest, PREVIEW, json!({"file_id":id})).await;
    assert_eq!(preview["agents"].as_array().unwrap().len(), 2);
    assert_eq!(before, ok(&dest, "agents.list", json!({})).await);
    assert!(ok(&dest, "settings.get", json!({"key":"browser.language"})).await.is_null());
    let input = choice(&id, &preview);
    let added = ok(&dest, APPLY, input.clone()).await;
    assert_eq!(
        added,
        json!({"agents":["Writer 2"],"skills":["review-2"],"settings":["browser.language = hi"]})
    );
    assert_eq!(dest.call(APPLY, input).await.unwrap_err().code, Code::Conflict);
    assert_eq!(ok(&dest, "settings.get", json!({"key":"browser.language"})).await, "hi");
    let agents = ok(&dest, "agents.list", json!({})).await;
    assert_eq!(agents.as_array().unwrap().len(), before.as_array().unwrap().len() + 1);
    let a = agents.as_array().unwrap().iter().find(|a| a["name"] == "Writer 2").unwrap();
    assert_eq!(a["state"], "paused");
    assert_eq!(a["autonomy"], "suggest");
    assert_eq!(a["network"], false);
    assert!(a["browser_profile"].is_null());
    assert_eq!(a["tools"], json!(["view.show"]));
    assert_eq!(a["instructions"], original["instructions"]);
    assert_ne!(a["skills"], existing["skills"]);
    let draft = ok(&dest, "skills.get", json!({"id":a["skills"][0]})).await;
    assert_eq!(draft["state"], "draft");
    assert!(draft["current"].is_null());
    assert_eq!(draft["proposed"]["files"][0]["text"], "Example notes");
    let old = ok(&dest, "skills.get", json!({"id":existing["skills"][0]})).await;
    assert_eq!(old["state"], "active");
    assert!(old["proposed"].is_null());
}

#[tokio::test]
async fn review_binds_bytes_destination_device_and_absent_settings_and_failure_rolls_back() {
    let from = engine();
    let source = testkit::owner(&from);
    setup(&source).await;
    language(&source, "hi").await;
    let (_, path) = export(&source).await;
    let to = engine();
    let dest = joined(&to);
    let id = upload_to_desk(&to, &path);
    let preview = ok(&dest, PREVIEW, json!({"file_id":id})).await;
    let input = choice(&id, &preview);
    let ws = ok(&dest, "workspaces.create", json!({"name":"Other","kind":"business"})).await;
    let other = to.ctx(Actor::Owner, ws["id"].as_str()).with_device(Some("desk"), true);
    assert_eq!(other.call(APPLY, input.clone()).await.unwrap_err().code, Code::Conflict);
    assert_eq!(testkit::owner(&to).call(APPLY, input.clone()).await.unwrap_err().code, Code::Conflict);
    let uploaded = transfer::path_of(&to, &id).unwrap();
    language(&source, "en").await;
    let (_, changed) = export(&source).await;
    std::fs::copy(&changed, &uploaded).unwrap();
    assert_eq!(dest.call(APPLY, input.clone()).await.unwrap_err().code, Code::Conflict);
    std::fs::copy(&path, &uploaded).unwrap();
    language(&dest, "en").await;
    assert_eq!(dest.call(APPLY, input).await.unwrap_err().code, Code::Conflict);
    let fresh = ok(&dest, PREVIEW, json!({"file_id":id})).await;
    assert_eq!(fresh["settings"], json!([]));
    let input = choice(&id, &fresh);
    let mut duplicate = input.clone();
    duplicate["keys"] = json!(["0", "0"]);
    assert!(dest.call(APPLY, duplicate).await.is_err());
    ok(&dest, "agents.set_server_limit", json!({"limit":1})).await;
    let before = ok(&dest, "skills.list", json!({})).await;
    assert_eq!(dest.call(APPLY, input.clone()).await.unwrap_err().code, Code::Conflict);
    assert_eq!(ok(&dest, "skills.list", json!({})).await, before);
    ok(&dest, "agents.set_server_limit", json!({"limit":100,"expected_limit":1})).await;
    assert_eq!(ok(&dest, APPLY, input).await["settings"], json!([]));
    assert_eq!(ok(&dest, "settings.get", json!({"key":"browser.language"})).await, "en");
}

#[tokio::test]
async fn no_delegated_authority_or_revoked_device_can_read_or_apply_a_transfer() {
    let k = engine();
    let owner = joined(&k);
    let a = setup(&owner).await;
    let (_, path) = export(&owner).await;
    let id = upload_to_desk(&k, &path);
    let p = ok(&owner, PREVIEW, json!({"file_id":id})).await;
    let apply = choice(&id, &p);
    k.db()
        .write(|tx| {
            tx.execute("UPDATE devices SET revoked_at=1 WHERE id='desk'", [])?;
            Ok(())
        })
        .unwrap();
    let ws = owner.workspace().unwrap();
    for caller in [
        owner.clone(),
        testkit::owner(&k).with_local_script(),
        k.ctx(Actor::System { name: "fixture".into() }, Some(ws)),
        k.ctx(Actor::Person { device_id: "someone".into(), role: Role::Member }, Some(ws)),
        testkit::agent(&k, a["id"].as_str().unwrap()),
    ] {
        for (op, input) in [
            (EXPORT, json!({"include_settings":false})),
            (PREVIEW, json!({"file_id":id})),
            (APPLY, apply.clone()),
        ] {
            assert!(caller.call(op, input).await.is_err(), "{op}");
        }
    }
    assert!(transfer::path_of(&k, &id).unwrap().exists());
}
