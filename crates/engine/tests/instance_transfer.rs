//! Two offline engines, real workspace and agent operations, no worker or provider startup.

use chausar_kernel::{Actor, Clock, Code, Ctx, Kernel, Role, testkit};
use chausar_server::transfer;
use serde_json::{Value, json};
use std::path::PathBuf;

const EXPORT: &str = "transfer.instance_export";
const PREVIEW: &str = "transfer.instance_preview";
const APPLY: &str = "transfer.instance_apply";

fn engine() -> Kernel {
    open(testkit::temp_home())
}

fn open(home: chausar_kernel::Home) -> Kernel {
    testkit::open(
        home,
        Clock::manual(testkit::START),
        vec![
            Box::new(chausar_server::ServerModule::default()),
            Box::new(chausar_providers::manage::Providers::known(&[])),
            Box::new(chausar_agents::Agents),
            Box::new(chausar_workflows::Workflows),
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
    export_with(c, json!({"include_settings":true})).await
}

async fn export_with(c: &Ctx, input: Value) -> (Value, PathBuf) {
    let result = ok(c, EXPORT, input).await;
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
    set_guidance(&owner, "Verify the page count.", "").await;
    let (_, path) = export_with(&owner, json!({"include_settings":false, "include_guidance":true})).await;
    set_guidance(&owner, "", "").await;
    let id = upload_to_desk(&k, &path);
    let p = ok(&owner, PREVIEW, json!({"file_id":id})).await;
    let mut apply = choice(&id, &p);
    apply["include_guidance"] = json!(true);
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
            (EXPORT, json!({"include_settings":false, "include_guidance":true})),
            (PREVIEW, json!({"file_id":id})),
            (APPLY, apply.clone()),
        ] {
            assert!(caller.call(op, input).await.is_err(), "{op}");
        }
    }
    assert!(transfer::path_of(&k, &id).unwrap().exists());
}

const GUIDANCE: &str = "agents.server_guidance";

async fn set_guidance(c: &Ctx, instructions: &str, personality: &str) -> Value {
    let saved = ok(c, GUIDANCE, json!({})).await;
    ok(
        c,
        "agents.set_server_guidance",
        json!({
            "revision":saved["revision"], "shared":{"instructions":instructions,"personality":personality}
        }),
    )
    .await
}

#[tokio::test]
async fn guidance_is_separate_from_language_in_both_directions_and_gets_a_local_revision() {
    let from = engine();
    let source = joined(&from);
    let saved = set_guidance(&source, "Check the print run.\nपृष्ठ गिनें।", "Use short paragraphs.").await;
    language(&source, "hi").await;
    ok(&source, "settings.set", json!({"key":"fixture","value":{
        "user_id":"local-person","policy":"local-policy","account":"local-account","history":"local-history"
    }})).await;

    let (legacy, path) = export(&source).await;
    assert!(legacy.get("server_guidance").is_none());
    let bytes = std::fs::read(path).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(!text.contains("server_guidance") && !text.contains("Check the print run."));

    let (out, path) = export_with(&source, json!({"include_settings":true,"include_guidance":true})).await;
    assert_eq!(out["server_guidance"], saved["shared"]);
    let bytes = std::fs::read(&path).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    for private in [
        "local-person",
        "local-policy",
        "local-account",
        "local-history",
        saved["revision"].as_str().unwrap(),
    ] {
        assert!(!text.contains(private));
    }

    let to = engine();
    let dest = joined(&to);
    let id = upload_to_desk(&to, &path);
    let preview = ok(&dest, PREVIEW, json!({"file_id":id})).await;
    assert_eq!(preview["server_guidance"], saved["shared"]);
    assert_eq!(preview["guidance_blocked"], false);
    let language_only = json!({"file_id":id,"seen":preview["seen"],"keys":[],"include_settings":true});
    assert_eq!(ok(&dest, APPLY, language_only).await["settings"], json!(["browser.language = hi"]));
    assert_eq!(ok(&dest, GUIDANCE, json!({})).await["revision"], "");

    let (only, path) = export_with(&source, json!({"include_settings":false,"include_guidance":true})).await;
    assert_eq!(only["agents"], 0);
    assert_eq!(only["settings"], json!([]));
    let id = upload_to_desk(&to, &path);
    let preview = ok(&dest, PREVIEW, json!({"file_id":id})).await;
    let mut input = json!({"file_id":id,"seen":preview["seen"],"keys":[],"include_settings":false});
    assert!(dest.call(APPLY, input.clone()).await.is_err());
    input["include_guidance"] = json!(true);
    let result = ok(&dest, APPLY, input).await;
    assert_eq!(result, json!({"agents":[],"skills":[],"settings":[GUIDANCE]}));
    let imported = ok(&dest, GUIDANCE, json!({})).await;
    assert_eq!(imported["shared"], saved["shared"]);
    assert_ne!(imported["revision"], saved["revision"]);
    assert_ne!(imported["revision"], "");
    assert_eq!(ok(&dest, "settings.get", json!({"key":"browser.language"})).await, "hi");
}

#[tokio::test]
async fn existing_or_changed_then_cleared_text_requires_a_new_review_and_never_gets_overwritten() {
    let from = engine();
    let source = testkit::owner(&from);
    setup(&source).await;
    set_guidance(&source, "Count printed pages.", "").await;
    let (_, path) = export_with(&source, json!({"include_settings":false,"include_guidance":true})).await;
    let to = engine();
    let dest = testkit::owner(&to);
    let id = transfer::receive_file(&to, &path).unwrap();
    let preview = ok(&dest, PREVIEW, json!({"file_id":id})).await;
    let mut input = choice(&id, &preview);
    input["include_guidance"] = json!(true);
    let changed = set_guidance(&dest, "", "Keep local style.").await;
    assert_eq!(dest.call(APPLY, input.clone()).await.unwrap_err().code, Code::Conflict);
    let blocked = ok(&dest, PREVIEW, json!({"file_id":id})).await;
    assert_eq!(blocked["guidance_blocked"], true);
    assert_eq!(blocked["skipped"], 1);
    assert!(!blocked.to_string().contains("Keep local style."));
    let mut forged = input.clone();
    forged["seen"] = blocked["seen"].clone();
    assert_eq!(dest.call(APPLY, forged).await.unwrap_err().code, Code::Conflict);
    assert_eq!(ok(&dest, GUIDANCE, json!({})).await, changed);

    let blank = set_guidance(&dest, "", "").await;
    assert_eq!(dest.call(APPLY, input.clone()).await.unwrap_err().code, Code::Conflict);
    let fresh = ok(&dest, PREVIEW, json!({"file_id":id})).await;
    assert_ne!(fresh["seen"], preview["seen"]);
    input["seen"] = fresh["seen"].clone();
    ok(&dest, "agents.set_server_limit", json!({"limit":1})).await;
    assert_eq!(dest.call(APPLY, input.clone()).await.unwrap_err().code, Code::Conflict);
    assert_eq!(ok(&dest, GUIDANCE, json!({})).await, blank);
    ok(&dest, "agents.set_server_limit", json!({"limit":100,"expected_limit":1})).await;
    assert_eq!(ok(&dest, APPLY, input).await["settings"], json!([GUIDANCE]));
    assert_eq!(ok(&dest, GUIDANCE, json!({})).await["shared"], preview["server_guidance"]);
}

#[tokio::test]
async fn a_private_link_in_one_field_excludes_the_whole_preference() {
    let from = engine();
    let owner = testkit::owner(&from);
    language(&owner, "hi").await;
    set_guidance(&owner, "See https://example.invalid/private", "Local only.").await;
    let (out, path) = export_with(&owner, json!({"include_settings":true,"include_guidance":true})).await;
    assert_eq!(out["skipped"], 1);
    assert!(out.get("server_guidance").is_none());
    let bytes = std::fs::read(&path).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(!text.contains("example.invalid") && !text.contains("Local only."));
    let to = engine();
    let dest = testkit::owner(&to);
    let id = transfer::receive_file(&to, &path).unwrap();
    let preview = ok(&dest, PREVIEW, json!({"file_id":id})).await;
    let input = json!({"file_id":id,"seen":preview["seen"],"keys":[],"include_settings":true,"include_guidance":true});
    assert_eq!(dest.call(APPLY, input).await.unwrap_err().code, Code::Conflict);
    assert!(ok(&dest, "settings.get", json!({"key":"browser.language"})).await.is_null());
}

#[path = "instance_transfer/routines.rs"]
mod routines;

#[tokio::test]
async fn delivery_is_opt_in_and_a_second_upload_cannot_repeat_an_earlier_review() {
    let from = engine();
    let source = joined(&from);
    let saved =
        ok(&source, "messages.set_delivery_default", json!({"join":false,"revision":"initial"})).await;
    let (_, path) = export_with(&source, json!({"include_settings":false,"include_delivery":true})).await;
    let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
    assert!(text.contains("\"version\":4"));
    assert!(!text.contains(saved["revision"].as_str().unwrap()));
    let target = engine();
    let dest = joined(&target);
    let first = upload_to_desk(&target, &path);
    let review = ok(&dest, PREVIEW, json!({"file_id":first})).await;
    assert_eq!(review["join_reply"], false);
    let mut input = json!({"file_id":first,"seen":review["seen"],"keys":[],"include_settings":false});
    assert!(dest.call(APPLY, input.clone()).await.is_err());
    assert_eq!(ok(&dest, "messages.delivery_default", json!({})).await["join"], true);
    input["include_delivery"] = json!(true);
    assert_eq!(ok(&dest, APPLY, input).await["settings"], json!(["messages.delivery_default"]));
    let local = ok(&dest, "messages.delivery_default", json!({})).await;
    assert_eq!(local["join"], false);
    assert_ne!(local["revision"], saved["revision"]);
    let next = upload_to_desk(&target, &path);
    let review = ok(&dest, PREVIEW, json!({"file_id":next})).await;
    assert!(review["join_reply"].is_null());
    assert_eq!(review["previous"]["settings"], json!(["messages.delivery_default"]));
    assert!(dest.call(APPLY,json!({"file_id":next,"seen":review["seen"],"keys":[],"include_settings":false,"include_delivery":true})).await.is_err());

    setup(&source).await;
    let (_, plain) = export(&source).await;
    assert!(!String::from_utf8_lossy(&std::fs::read(&plain).unwrap()).contains("join_reply"));
    let a = upload_to_desk(&target, &plain);
    let b = upload_to_desk(&target, &plain);
    let before = ok(&dest, PREVIEW, json!({"file_id":a})).await;
    ok(
        &dest,
        "devices.pair_start",
        json!({"role":"member","name":"Nila","workspaces":[dest.workspace().unwrap()]}),
    )
    .await;
    assert_eq!(dest.call(APPLY, choice(&a, &before)).await.unwrap_err().code, Code::Conflict);
    let current = ok(&dest, PREVIEW, json!({"file_id":a})).await;
    let concurrent = ok(&dest, PREVIEW, json!({"file_id":b})).await;
    let added = ok(&dest, APPLY, choice(&a, &current)).await;
    assert_eq!(dest.call(APPLY, choice(&b, &concurrent)).await.unwrap_err().code, Code::Conflict);
    let again = ok(&dest, PREVIEW, json!({"file_id":b})).await;
    assert_eq!(again["previous"], added);
    assert_eq!(dest.call(APPLY, choice(&b, &again)).await.unwrap_err().code, Code::Conflict);
    assert_eq!(
        ok(&dest, "agents.list", json!({}))
            .await
            .as_array()
            .unwrap()
            .iter()
            .filter(|a| a["name"] == "Writer")
            .count(),
        1
    );
}
