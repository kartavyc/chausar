//! Real operations and synthetic device grants. No providers or external services.
use chausar_kernel::{Actor, Clock, Code, Ctx, Forget, Kernel, Role, rusqlite::params, testkit};
use serde_json::{Value, json};

const READ: &str = "tasks.scratchpad";
const SAVE: &str = "tasks.save_scratchpad";

fn device(k: &Kernel, ws: &str, id: &str, role: Role, grant: &str) -> Ctx {
    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces,task_keys)
             VALUES(?1,'Same name',?2,?1,0,?3,?4)",
                params![
                    id,
                    json!(role).as_str(),
                    json!([ws]).to_string(),
                    json!({"rooms":{(ws):grant}}).to_string()
                ],
            )?;
            Ok(())
        })
        .unwrap();
    let actor = if role == Role::Owner { Actor::Owner } else { Actor::Person { device_id: id.into(), role } };
    k.ctx(actor, Some(ws)).with_device(Some(id), true)
}

async fn read(c: &Ctx, scope: &str) -> Value {
    c.call(READ, json!({"scope":scope})).await.unwrap()
}

fn edit(base: &Value, text: &str) -> Value {
    json!({"scope":base["scope"],"revision":base["revision"],"text":text})
}

async fn denied(c: &Ctx, base: &Value) {
    assert!(c.call(READ, json!({"scope":base["scope"]})).await.is_err());
    assert!(c.call(SAVE, edit(base, "attempt")).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_linked_devices_share_personal_text_and_revocation_ends_access() {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let owner = testkit::owner(&k);
    let ws = owner.workspace().unwrap();
    let phone = device(&k, ws, "phone", Role::Member, "first");
    let tablet = device(&k, ws, "tablet", Role::Member, "first");
    let peer = device(&k, ws, "peer", Role::Member, "second");
    let viewer = device(&k, ws, "viewer", Role::Viewer, "first");
    let paired = device(&k, ws, "paired", Role::Owner, "second");
    owner.call("devices.set_agents", json!({"id":"peer","workspace_id":ws,"agents":{}})).await.unwrap();

    let empty = read(&phone, "private").await;
    let saved = phone.call(SAVE, edit(&empty, "  Private canary\nकल  ")).await.unwrap();
    assert_eq!(saved["text"], "  Private canary\nकल  ");
    assert_eq!(read(&tablet, "private").await, saved);
    assert_eq!(tablet.call(SAVE, edit(&empty, "lost edit")).await.unwrap_err().code, Code::Conflict);
    for other in [&owner, &peer, &paired] {
        assert_eq!(read(other, "private").await["text"], "");
        assert_eq!(other.call(SAVE, edit(&empty, "wrong person")).await.unwrap_err().code, Code::Conflict);
    }
    denied(&viewer, &saved).await;
    assert!(peer.call(READ, json!({"scope":"private","reader":"first"})).await.is_err());
    let own = owner.call(SAVE, edit(&read(&owner, "private").await, "Owner only")).await.unwrap();
    assert_eq!(read(&paired, "private").await, own);
    owner.call("devices.revoke", json!({"id":"paired"})).await.unwrap();
    denied(&paired, &own).await;

    let shared = read(&phone, "shared").await;
    let stale = read(&peer, "shared").await;
    assert_eq!(
        phone
            .call(SAVE, json!({"scope":"shared","revision":empty["revision"],"text":"wrong scope"}))
            .await
            .unwrap_err()
            .code,
        Code::Conflict
    );
    phone.call(SAVE, edit(&shared, "Team canary")).await.unwrap();
    for c in [&owner, &peer, &viewer] {
        assert_eq!(read(c, "shared").await["text"], "Team canary");
    }
    assert_eq!(peer.call(SAVE, edit(&stale, "stale")).await.unwrap_err().code, Code::Conflict);
    assert_eq!(
        viewer.call(SAVE, edit(&read(&viewer, "shared").await, "viewer")).await.unwrap_err().code,
        Code::Denied
    );
    peer.call(SAVE, edit(&read(&peer, "shared").await, "updated")).await.unwrap();

    owner.call("devices.revoke", json!({"id":"phone"})).await.unwrap();
    denied(&phone, &saved).await;
    denied(&phone, &shared).await;
    assert_eq!(read(&tablet, "private").await, saved);
    let before = read(&tablet, "shared").await;
    owner.call("devices.set_role", json!({"id":"tablet","role":"viewer"})).await.unwrap();
    denied(&tablet, &saved).await;
    owner.call("devices.set_role", json!({"id":"tablet","role":"member"})).await.unwrap();
    assert_eq!(read(&tablet, "private").await["text"], "");
    for old in [&saved, &before] {
        assert_eq!(tablet.call(SAVE, edit(old, "replay")).await.unwrap_err().code, Code::Conflict);
    }
    testkit::eventually("last grant removed", || {
        k.db()
            .read(|db| {
                Ok(!db
                    .prepare("SELECT 1 FROM task_private_scratchpads WHERE text LIKE '%canary%'")?
                    .exists([])?)
            })
            .unwrap()
    })
    .await;
    assert_eq!(read(&owner, "private").await, own);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn workspace_scope_restart_clear_transfer_and_forgetting_preserve_privacy() {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let owner = testkit::owner(&k);
    let ws = owner.workspace().unwrap();
    let created = owner.call("workspaces.create", json!({"name":"Studio","kind":"business"})).await.unwrap();
    let other = k.ctx(Actor::Owner, Some(created["id"].as_str().unwrap()));
    let member = device(&k, ws, "phone", Role::Member, "grant");
    let foreign = k.ctx(member.actor.clone(), Some(other.workspace().unwrap()));
    let before = read(&member, "private").await;
    member.call(SAVE, edit(&before, "Previous membership")).await.unwrap();
    owner.call("devices.set_workspaces", json!({"id":"phone","workspaces":[created["id"]]})).await.unwrap();
    denied(&member, &before).await;
    owner.call("devices.set_workspaces", json!({"id":"phone","workspaces":[ws]})).await.unwrap();
    assert_eq!(read(&member, "private").await["text"], "");
    assert_eq!(member.call(SAVE, edit(&before, "old draft")).await.unwrap_err().code, Code::Conflict);
    let mut saved = Vec::new();
    for (scope, text) in [("private", "Private marker"), ("shared", "Public marker")] {
        let first = read(&member, scope).await;
        denied(&foreign, &first).await;
        assert_eq!(
            other.call(SAVE, edit(&read(&owner, scope).await, "wrong workspace")).await.unwrap_err().code,
            Code::Conflict
        );
        saved.push(member.call(SAVE, edit(&first, &format!("{text} person@example.test"))).await.unwrap());
        assert_eq!(read(&other, scope).await["text"], "");
    }
    for ticket in [None, Some("test-move")] {
        let file = k.home().root().join("pads.chausar");
        chausar_server::transfer::pack::export(&k, ws, ticket, &file).unwrap();
        let bytes = std::fs::read(file).unwrap();
        let archive = String::from_utf8_lossy(&bytes);
        assert!(archive.contains("Public marker"));
        assert!(!archive.contains("Private marker"));
    }
    k.shutdown().await;
    let fresh = testkit::open(k.home().clone(), Clock::manual(testkit::START), chausar_engine::modules());
    let member = fresh.ctx(member.actor.clone(), Some(ws));
    for pad in &saved {
        assert_eq!(read(&member, pad["scope"].as_str().unwrap()).await, *pad);
    }
    let forget = Forget {
        workspace_id: ws.into(),
        record_id: "per_fixture".into(),
        addresses: vec!["person@example.test".into()],
        ..Default::default()
    };
    fresh.db().write(|tx| chausar_agents::forget::forget(tx, &forget)).unwrap();
    for pad in saved {
        let scope = pad["scope"].as_str().unwrap();
        let cleaned = read(&member, scope).await;
        assert!(cleaned["text"].as_str().unwrap().contains("marker"));
        assert!(!cleaned.to_string().contains("person@example.test"));
        assert_eq!(member.call(SAVE, pad.clone()).await.unwrap_err().code, Code::Conflict);
        let cleared = member.call(SAVE, edit(&cleaned, "")).await.unwrap();
        assert_eq!(cleared["text"], "");
        assert_eq!(member.call(SAVE, edit(&cleaned, "revive")).await.unwrap_err().code, Code::Conflict);
    }
    fresh.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn caller_identity_is_never_input_and_only_safe_bounded_text_is_stored() {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let owner = testkit::owner(&k);
    let ws = owner.workspace().unwrap();
    let base = read(&owner, "private").await;
    for actor in [
        k.ctx(Actor::system("fixture"), Some(ws)),
        owner.clone().with_model_request("fixture".into()),
        owner.clone().with_paired(true),
        k.ctx(Actor::Owner, None),
    ] {
        denied(&actor, &base).await;
    }
    let lead = owner.call("agents.lead", json!({})).await.unwrap();
    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        owner.call("agents.update", json!({"id":lead["id"],"autonomy":level})).await.unwrap();
        let agent = testkit::agent(&k, lead["id"].as_str().unwrap());
        denied(&agent, &base).await;
        denied(&agent, &read(&owner, "shared").await).await;
    }
    let mut forged = edit(&base, "forged");
    forged["workspace_id"] = json!(ws);
    assert!(owner.call(SAVE, forged).await.is_err());
    for text in ["password=fixture", "one\u{202e}two", "control\0text", ws, &"😀".repeat(2001)] {
        assert!(owner.call(SAVE, edit(&base, text)).await.is_err());
    }
    assert_eq!(read(&owner, "private").await, base);
    let exact = "😀".repeat(2000);
    let saved = owner.call(SAVE, edit(&base, &exact)).await.unwrap();
    assert_eq!(saved["text"], exact);
    assert_eq!(owner.call(SAVE, saved.clone()).await.unwrap(), saved);
    k.shutdown().await;
}
