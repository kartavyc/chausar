use chausar_kernel::rusqlite::params;
use chausar_kernel::{Actor, Code, Ctx, Kernel, Role, clock::Clock, testkit};
use serde_json::{Value, json};

const READ: &str = "people.chat_colours";
const SAVE: &str = "people.set_chat_colour";

fn device(k: &Kernel, id: &str, role: &str, ws: &str, grant: Option<&str>) {
    let keys = grant.map_or_else(|| json!({}), |grant| json!({"rooms":{(ws):grant}}));
    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces,task_keys) VALUES(?,?,?,?,0,?,?)",
                params![id, "Sample teammate", role, format!("fixture-{id}"), json!([ws]).to_string(), keys.to_string()],
            )?;
            Ok(())
        })
        .unwrap();
}

fn person(k: &Kernel, id: &str, ws: &str, role: Role) -> Ctx {
    k.ctx(Actor::Person { device_id: id.into(), role }, Some(ws))
}

async fn ok(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

async fn read(c: &Ctx) -> Value {
    ok(c, READ, json!({})).await
}

fn change(colour: &str, shown: &Value) -> Value {
    json!({"colour":colour,"revision":shown["own"]["revision"]})
}

#[tokio::test(flavor = "multi_thread")]
async fn colours_follow_workspace_attribution_and_only_the_caller_can_save() {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let other = testkit::first_workspace(&k);
    let made =
        ok(&testkit::owner(&k), "workspaces.create", json!({"name":"Print room","kind":"business"})).await;
    let ws = made["id"].as_str().unwrap();
    let owner = k.ctx(Actor::Owner, Some(ws));
    device(&k, "dev_paper", "member", ws, Some("paper-room"));
    device(&k, "dev_tablet", "member", ws, Some("paper-room"));
    device(&k, "dev_peer", "member", ws, None);
    device(&k, "dev_view", "viewer", ws, None);
    device(&k, "dev_foreign", "member", &other, None);
    device(&k, "dev_owner", "owner", ws, None);
    let member = person(&k, "dev_paper", ws, Role::Member);
    let linked = person(&k, "dev_tablet", ws, Role::Member);
    let peer = person(&k, "dev_peer", ws, Role::Member);
    let viewer = person(&k, "dev_view", ws, Role::Viewer);
    let foreign = person(&k, "dev_foreign", ws, Role::Member);
    let paired_owner = k.ctx(Actor::Owner, Some(ws)).with_device(Some("dev_owner"), true);
    ok(&owner, "devices.set_agents", json!({"id":"dev_peer","workspace_id":ws,"agents":{}})).await;

    let uncoloured = read(&peer).await;
    let before = read(&member).await;
    let before_owner = read(&owner).await;
    assert_eq!(before["own"], read(&linked).await["own"]);
    assert_ne!(before["own"]["revision"], uncoloured["own"]["revision"]);

    let mut signals = k.signals();
    let saved = ok(&member, SAVE, change("#BD4279", &before)).await;
    assert_eq!(saved["colour"], "#bd4279");
    let signal = std::iter::from_fn(|| signals.try_recv().ok())
        .find(|signal| signal.kind == "chat_colours_changed")
        .unwrap();
    assert_eq!((signal.channel.as_str(), signal.kind.as_str()), (ws, "chat_colours_changed"));
    assert!(signal.data.is_null());
    for ctx in [&peer, &viewer, &foreign] {
        let theirs = k.theirs(&ctx.actor, Some(ws)).unwrap();
        assert_eq!(k.may_hear_signal(&ctx.actor, &theirs, &signal), ctx.actor != foreign.actor);
    }
    ok(&paired_owner, SAVE, change("#226688", &before_owner)).await;
    let shared = read(&peer).await;
    assert_eq!(
        shared,
        json!({
            "owner":"#226688", "members":{"dev_paper":"#bd4279","dev_tablet":"#bd4279"},
            "own":uncoloured["own"]
        })
    );
    assert_eq!(read(&linked).await["own"], saved);
    assert_eq!(read(&viewer).await["own"], Value::Null);
    let own_direct = ok(&member, "direct.people", json!({})).await;
    let peer_direct = ok(&peer, "direct.people", json!({})).await;
    assert_eq!(own_direct["chat_colour"], "#bd4279");
    let from_member = peer_direct["peers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|person| person["key"] == own_direct["me"])
        .unwrap();
    assert_eq!(from_member["chat_colour"], "#bd4279");
    let other_colours = read(&k.ctx(Actor::Owner, Some(&other))).await;
    assert_eq!(other_colours["members"], json!({}));
    assert_eq!(other_colours["owner"], Value::Null);
    assert_eq!(foreign.call(READ, json!({})).await.unwrap_err().code, Code::NotFound);
    assert_eq!(foreign.call(SAVE, change("#334455", &before)).await.unwrap_err().code, Code::NotFound);
    assert_eq!(viewer.call(SAVE, change("#334455", &before)).await.unwrap_err().code, Code::Denied);
    assert!(k.ctx(Actor::system("fixture"), Some(ws)).call(SAVE, change("#334455", &before)).await.is_err());
    assert!(
        member
            .call(SAVE, json!({"device_id":"dev_peer","colour":"#334455","revision":saved["revision"]}))
            .await
            .is_err()
    );
    assert!(
        member.call(SAVE, json!({"colour":"hsl(10deg 0% 0%)","revision":saved["revision"]})).await.is_err()
    );
    assert_eq!(member.call(SAVE, change("#334455", &before_owner)).await.unwrap_err().code, Code::Conflict);
    assert_eq!(read(&peer).await, shared);

    ok(&owner, "devices.set_role", json!({"id":"dev_owner","role":"viewer","workspaces":[ws]})).await;
    let current_owner = read(&owner).await;
    assert!(paired_owner.call(SAVE, change("#112233", &current_owner)).await.is_err());
    ok(&owner, "devices.revoke", json!({"id":"dev_paper"})).await;
    assert!(member.call(SAVE, json!({"colour":"","revision":saved["revision"]})).await.is_err());
    assert_eq!(read(&peer).await["members"], json!({"dev_tablet":"#bd4279"}));
    assert_eq!(read(&linked).await["own"], saved);
    assert_eq!(read(&owner).await["owner"], "#226688");
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_colour_survives_restart_and_reset_invalidates_old_editors() {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let ws = testkit::first_workspace(&k);
    device(&k, "dev_ash", "member", &ws, None);
    let member = person(&k, "dev_ash", &ws, Role::Member);
    let before = read(&member).await;
    ok(&member, SAVE, change("#2244ff", &before)).await;
    let saved = read(&member).await;

    k.shutdown().await;
    let reopened = testkit::open(k.home().clone(), Clock::manual(testkit::START), chausar_engine::modules());
    let member = person(&reopened, "dev_ash", &ws, Role::Member);
    assert_eq!(read(&member).await, saved);
    let reset = ok(&member, SAVE, change("", &saved)).await;
    assert!(reset["colour"].is_null());
    assert_ne!(reset["revision"], before["own"]["revision"]);
    assert_eq!(read(&member).await["members"], json!({}));
    for stale in [before, saved] {
        assert_eq!(member.call(SAVE, change("#3366ff", &stale)).await.unwrap_err().code, Code::Conflict);
    }
    let owner = reopened.ctx(Actor::Owner, Some(&ws));
    ok(&owner, "devices.set_role", json!({"id":"dev_ash","role":"viewer"})).await;
    ok(&owner, "devices.set_role", json!({"id":"dev_ash","role":"member"})).await;
    assert_ne!(read(&member).await["own"]["revision"], reset["revision"]);
    assert_eq!(
        member.call(SAVE, json!({"colour":"#3366ff","revision":reset["revision"]})).await.unwrap_err().code,
        Code::Conflict
    );
    reopened.shutdown().await;
}
