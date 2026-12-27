//! Today decisions use the real engine, with synthetic data, a manual clock and no providers.
use chausar_kernel::rusqlite::params;
use chausar_kernel::{Actor, Clock, Code, Ctx, DAY, Kernel, Role, testkit};
use chausar_server::devices::hash;
use serde_json::{Value, json};

const STATE: &str = "follow_ups.state";
const CHANGE: &str = "follow_ups.decide";

async fn ok(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

async fn state(c: &Ctx, refs: &[String]) -> Value {
    ok(c, STATE, json!({"refs":refs})).await
}

fn device(k: &Kernel, ws: &str, id: &str, role: Role, keys: Value) -> Ctx {
    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces,task_keys)
             VALUES(?,'Same name',?,?,0,?,?)",
                params![
                    id,
                    serde_json::to_value(role)?.as_str(),
                    format!("synthetic-{id}"),
                    json!([ws]).to_string(),
                    keys.to_string()
                ],
            )?;
            Ok(())
        })
        .unwrap();
    k.ctx(Actor::Person { device_id: id.into(), role }, Some(ws))
}

async fn chat(c: &Ctx, title: &str) -> Value {
    let chat = ok(c, "conversations.create", json!({"title":title})).await;
    ok(c, "conversations.update", json!({"id":chat["id"],"pinned":true})).await;
    ok(c, "conversations.get", json!({"id":chat["id"]})).await
}

fn reference(chat: &Value) -> Value {
    json!(["chat", chat["id"], chat["created_at"], chat["last_at"], chat["agent_ids"]])
}

fn request(chat: &Value, state: &Value, action: &str, expected: Value) -> Value {
    let review = json!([reference(chat), chat["title"], chat["updated_at"], chat["pinned"]]);
    json!({"id":chat["id"],"topic":"pinned","scope":state["scope"],"day":state["day"],
        "revision":hash(&review.to_string()),"action":action,"expected":expected})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn decisions_are_atomic_durable_and_scoped_to_the_reviewed_reader() {
    let clock = Clock::manual(testkit::START);
    let k = testkit::open(testkit::temp_home(), clock.clone(), chausar_engine::modules());
    k.start().await.unwrap();
    let owner = testkit::owner(&k);
    let ws = owner.workspace().unwrap();
    let a = device(&k, ws, "laptop", Role::Member, json!({}));
    let phone = device(&k, ws, "phone", Role::Member, json!({"rooms":{(ws):"laptop"}}));
    let other = device(&k, ws, "another", Role::Member, json!({}));
    let viewer = device(&k, ws, "viewer", Role::Viewer, json!({}));
    let old = chat(&owner, "Sample order").await;
    let refs = [hash(&reference(&old).to_string())];
    let first = state(&a, &refs).await;
    let obsolete = request(&old, &first, "close", Value::Null);
    ok(&owner, "conversations.update", json!({"id":old["id"],"title":"Revised sample order"})).await;
    assert_eq!(a.call(CHANGE, obsolete).await.unwrap_err().code, Code::Conflict);

    let item = ok(&owner, "conversations.get", json!({"id":old["id"]})).await;
    let input = request(&item, &first, "snooze", Value::Null);
    assert!(viewer.call(CHANGE, input.clone()).await.is_err());
    assert!(other.call(CHANGE, input.clone()).await.is_err());
    let (one, two) = tokio::join!(a.call(CHANGE, input.clone()), a.call(CHANGE, input.clone()));
    let accepted = match (one, two) {
        (Ok(value), Err(error)) | (Err(error), Ok(value)) => {
            assert_eq!(error.code, Code::Conflict);
            value
        }
        results => panic!("expected one commit: {results:?}"),
    };
    assert_eq!(accepted["until"].as_i64().unwrap(), first["day"].as_i64().unwrap() + DAY);
    assert_eq!(accepted["ref"], refs[0]);
    assert_eq!(state(&phone, &refs).await["decisions"], json!([accepted]));
    assert_eq!(state(&other, &refs).await["decisions"], json!([]));
    assert_eq!(state(&owner, &refs).await["decisions"], json!([]));
    assert_eq!(a.call(CHANGE, input).await.unwrap_err().code, Code::Conflict);
    assert_eq!(
        a.call(CHANGE, request(&item, &first, "close", accepted["id"].clone())).await.unwrap_err().code,
        Code::Conflict
    );

    clock.advance(DAY);
    let resumed = state(&a, &refs).await;
    assert_eq!(
        a.call(CHANGE, request(&item, &first, "close", accepted["id"].clone())).await.unwrap_err().code,
        Code::Conflict
    );
    let closed = ok(&a, CHANGE, request(&item, &resumed, "close", accepted["id"].clone())).await;
    let owner_closed =
        ok(&owner, CHANGE, request(&item, &state(&owner, &refs).await, "close", Value::Null)).await;
    assert_eq!(closed["until"], Value::Null);
    assert_ne!(closed["id"], owner_closed["id"]);
    assert_eq!(state(&phone, &refs).await["decisions"], json!([closed, accepted]));
    assert_eq!(state(&owner, &refs).await["decisions"], json!([owner_closed]));
    assert_eq!(ok(&owner, "conversations.get", json!({"id":item["id"]})).await["pinned"], true);

    let home = testkit::power_cut(&k).home(&k).await;
    let reopened = testkit::open(home, clock, chausar_engine::modules());
    let a = reopened.ctx(Actor::Person { device_id: "laptop".into(), role: Role::Member }, Some(ws));
    assert_eq!(state(&a, &refs).await["decisions"], json!([closed, accepted]));
    assert_ne!(state(&a, &refs).await["scope"], resumed["scope"]);
    reopened.shutdown().await;
}

#[tokio::test]
async fn live_grants_legacy_history_and_held_workspaces_are_enforced_on_the_source() {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let owner = testkit::owner(&k);
    let ws = owner.workspace().unwrap();
    let member = device(&k, ws, "member", Role::Member, json!({}));
    let item = chat(&owner, "Sewing sample").await;
    let reference = hash(&reference(&item).to_string());
    let refs = [reference.clone()];
    let old = state(&member, &refs).await;
    let review = request(&item, &old, "close", Value::Null);
    let agent = item["agent_ids"][0].as_str().unwrap();

    ok(&owner, "devices.set_agents", json!({"id":"member","workspace_id":ws,"agents":{}})).await;
    assert!(member.call(CHANGE, review.clone()).await.is_err());
    let denied = state(&member, &refs).await;
    assert!(member.call(CHANGE, request(&item, &denied, "close", Value::Null)).await.is_err());
    ok(&owner, "devices.set_agents", json!({"id":"member","workspace_id":ws,"agents":{(agent):"view"}}))
        .await;
    let allowed = state(&member, &refs).await;
    let changed = ok(&member, CHANGE, request(&item, &allowed, "close", Value::Null)).await;

    let workspace = owner.read(|db| chausar_kernel::base::workspace(db, ws)).unwrap();
    let key = format!("chausar.follow-ups.{}", hash(&json!(["owner", ws, workspace.created_at]).to_string()));
    owner
        .write(|tx| {
            chausar_kernel::base::set_setting(
                tx,
                &key,
                &json!([{"ref":reference,"at":tx.now,"until":null}]),
            )?;
            Ok(())
        })
        .unwrap();
    let legacy = state(&owner, &refs).await;
    assert_eq!(legacy["decisions"][0]["ref"], reference);
    assert_eq!(legacy["decisions"][0]["source"], Value::Null);
    assert!(member.call("settings.get", json!({"key":key})).await.is_err());
    assert_eq!(state(&member, &refs).await["decisions"], json!([changed]));
    assert!(owner.call(CHANGE, request(&item, &legacy, "close", Value::Null)).await.is_err());

    for autonomy in ["suggest", "prepare", "within_limits", "autonomous"] {
        let agent = ok(
            &owner,
            "agents.create",
            json!({"name":format!("Sample helper {autonomy}"),"autonomy":autonomy}),
        )
        .await;
        let agent = testkit::agent(&k, agent["id"].as_str().unwrap());
        assert!(agent.call(STATE, json!({"refs":refs})).await.is_err());
        assert_ne!(agent.call(CHANGE, review.clone()).await.unwrap_err().code, Code::ApprovalRequired);
    }
    let system = k.ctx(Actor::system("test"), Some(ws));
    assert!(system.call(STATE, json!({"refs":refs})).await.is_err());
    assert!(system.call(CHANGE, review.clone()).await.is_err());

    let unrelated = chat(&owner, "Second sample").await;
    let own_review = request(&unrelated, &legacy, "close", Value::Null);
    let elsewhere = ok(&owner, "workspaces.create", json!({"name":"Other studio","kind":"business"})).await;
    ok(&owner, "devices.set_role", json!({"id":"member","role":"member","workspaces":[elsewhere["id"]]}))
        .await;
    owner.write(|tx| chausar_kernel::hold::put(tx, ws, chausar_kernel::hold::Why::Leaving)).unwrap();
    assert!(owner.call(CHANGE, own_review).await.is_err());

    // A device can never use an earlier review after losing its room.
    assert!(member.call(STATE, json!({"refs":refs})).await.is_err());
    assert!(member.call(CHANGE, review).await.is_err());
    k.shutdown().await;
}
