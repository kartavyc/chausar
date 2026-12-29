//! Exercise the operation registry and notice selection with synthetic members and runs.
use chausar_agents::Agents;
use chausar_kernel::{Actor, Code, Ctx, Kernel, Role, new_id, testkit};
use chausar_server::ServerModule;
use rusqlite::params;
use serde_json::{Value, json};

const GET: &str = "agents.notification_preference";
const SET: &str = "agents.set_notification_preference";

async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|err| panic!("{op}: {err:?}"))
}

async fn fixture() -> (Kernel, Ctx, String) {
    let k = testkit::kernel(vec![Box::<ServerModule>::default(), Box::new(Agents)]).await;
    let ws = testkit::first_workspace(&k);
    let owner = k.ctx(Actor::Owner, Some(&ws));
    (k, owner, ws)
}

fn reader(k: &Kernel, ws: &str, role: Role, cursor: Option<&str>) -> Ctx {
    let device_id = new_id("dev");
    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces,task_keys)
                 VALUES(?1,'Fixture reader',?2,?1,0,?3,?4)",
                params![
                    device_id,
                    chausar_kernel::enum_str(&role)?,
                    json!([ws]).to_string(),
                    json!({"base":cursor}).to_string()
                ],
            )?;
            Ok(())
        })
        .unwrap();
    k.ctx(Actor::Person { device_id, role }, Some(ws))
}

fn device(c: &Ctx) -> &str {
    let Actor::Person { device_id, .. } = &c.actor else { panic!("expected a paired reader") };
    device_id
}

async fn create(c: &Ctx, op: &str, input: Value) -> String {
    call(c, op, input).await["id"].as_str().unwrap().into()
}

async fn listed(c: &Ctx, id: &str) -> Value {
    call(c, "agents.list", json!({}))
        .await
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["id"] == id)
        .unwrap()
        .clone()
}

async fn preference(c: &Ctx, id: &str) -> Value {
    call(c, GET, json!({"id":id})).await
}

fn change(id: &str, previous: &Value, mode: &str) -> Value {
    json!({"id":id,"mode":mode,"revision":previous["revision"]})
}

async fn set(c: &Ctx, id: &str, mode: &str) -> Value {
    call(c, SET, change(id, &preference(c, id).await, mode)).await
}

#[tokio::test(flavor = "multi_thread")]
async fn one_member_choice_follows_linked_devices_and_cannot_change_the_default() {
    let (k, owner, ws) = fixture().await;
    let a = create(&owner, "agents.create", json!({"name":"Research fixture"})).await;
    let reader_key = new_id("grant");
    let member = reader(&k, &ws, Role::Member, Some(&reader_key));
    let linked = reader(&k, &ws, Role::Member, Some(&reader_key));
    let peer = reader(&k, &ws, Role::Member, None);
    let viewer = reader(&k, &ws, Role::Viewer, None);
    let request = json!({"id":a});
    let shared = call(&owner, "agents.get", request.clone()).await;
    let original = preference(&member, &a).await;
    assert_eq!(original["mode"], "inherit");
    assert_eq!(original["default_notify"], "needs_you");
    assert_eq!(original["effective_notify"], "needs_you");
    assert_eq!(preference(&linked, &a).await, original);
    let peer_default = preference(&peer, &a).await;
    assert_ne!(peer_default["revision"], original["revision"]);

    let before =
        k.db().read(|db| Ok(db.query_row("SELECT max(seq) FROM events", [], |r| r.get(0))?)).unwrap();
    let muted = set(&member, &a, "nothing").await;
    assert_eq!(muted["effective_notify"], "nothing");
    assert_eq!(preference(&linked, &a).await, muted);
    for c in [&member, &linked] {
        let row = listed(c, &a).await;
        assert_eq!(row["reader_notify"], "nothing");
        assert_eq!(row["notify"], "needs_you");
        assert!(call(c, "agents.get", request.clone()).await.get("reader_notify").is_none());
    }
    for c in [&peer, &owner] {
        assert!(listed(c, &a).await.get("reader_notify").is_none());
    }
    assert_eq!(preference(&peer, &a).await, peer_default);
    assert_eq!(call(&owner, "agents.get", request.clone()).await, shared);
    assert_eq!(call(&peer, "agents.get", request.clone()).await["notify"], "needs_you");
    let events = k.db().events_after(before, 100).unwrap();
    assert!(
        events
            .iter()
            .all(|event| event.entity_id != a && !event.data.to_string().contains(reader_key.as_str()))
    );

    let inherited = set(&linked, &a, "inherit").await;
    assert_eq!(inherited["effective_notify"], "needs_you");
    assert!(listed(&member, &a).await.get("reader_notify").is_none());
    assert_ne!(inherited["revision"], original["revision"]);
    for stale in [&original, &peer_default] {
        assert_eq!(member.call(SET, change(&a, stale, "everything")).await.unwrap_err().code, Code::Conflict);
    }
    call(&owner, "agents.update", json!({"id":a,"notify":"everything","expected_notify":"needs_you"})).await;
    assert_eq!(preference(&member, &a).await["effective_notify"], "everything");
    assert_eq!(member.call(SET, change(&a, &inherited, "nothing")).await.unwrap_err().code, Code::Conflict);
    let exact = set(&member, &a, "everything").await;
    assert_eq!(exact["mode"], "everything", "an explicit value equal to the default remains explicit");
    call(&owner, "agents.update", json!({"id":a,"notify":"nothing"})).await;
    assert_eq!(preference(&member, &a).await["effective_notify"], "everything");
    assert_eq!(preference(&peer, &a).await["effective_notify"], "nothing");
    let mut extra = change(&a, &exact, "everything");
    extra["reader"] = json!(device(&peer));
    assert!(member.call(SET, extra).await.is_err());
    for nonmember in [
        &viewer,
        &owner.clone().with_paired(true),
        &owner.clone().with_remote_origin(true),
        &owner.clone().with_actor(Actor::system("fixture")),
    ] {
        assert!(nonmember.call(GET, request.clone()).await.is_err());
        assert!(nonmember.call(SET, change(&a, &exact, "nothing")).await.is_err());
    }
    for autonomy in ["suggest", "prepare", "within_limits", "autonomous"] {
        call(&owner, "agents.update", json!({"id":a,"autonomy":autonomy})).await;
        let agent = testkit::agent(&k, &a);
        assert!(agent.call(GET, request.clone()).await.is_err());
        assert!(agent.call(SET, change(&a, &exact, "nothing")).await.is_err());
    }
    assert!(member.call("agents.update", json!({"id":a,"notify":"everything"})).await.is_err());
}

async fn notices(c: &Ctx) -> Vec<(String, String)> {
    call(c, "runs.notices", json!({}))
        .await
        .as_array()
        .unwrap()
        .iter()
        .map(|row| (row["kind"].as_str().unwrap().into(), row["conversation_id"].as_str().unwrap().into()))
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn notices_use_the_effective_level_and_keep_channel_and_access_boundaries() {
    let (k, owner, ws) = fixture().await;
    let a = create(&owner, "agents.create", json!({"name":"Workshop fixture"})).await;
    let helper = create(&owner, "agents.create", json!({"name":"Helper fixture"})).await;
    let member = reader(&k, &ws, Role::Member, None);
    let peer = reader(&k, &ws, Role::Member, None);
    let viewer = reader(&k, &ws, Role::Viewer, None);
    let direct = create(&owner, "conversations.create", json!({"agent_ids":[a]})).await;
    let question = create(&owner, "conversations.create", json!({"agent_ids":[a]})).await;
    let hidden = create(&owner, "conversations.create", json!({"agent_ids":[a]})).await;
    let group =
        create(&owner, "conversations.create", json!({"agent_ids":[a,helper],"title":"Workshop"})).await;
    let mut channel = call(&owner, "conversations.channel", json!({"id":group})).await;
    channel["quiet"] = json!(true);
    call(&owner, "conversations.set_channel", channel).await;
    k.db()
        .write(|tx| {
            tx.execute("UPDATE conversations SET origin='model-client:fixture' WHERE id=?", [&hidden])?;
            for (chat, state) in [(&direct, "done"), (&question, "waiting"), (&group, "done"), (&hidden, "failed")] {
                let run = new_id("run");
                tx.execute(
                    "INSERT INTO runs(id,workspace_id,conversation_id,agent_id,root_run_id,depth,kind,title,state,
                                      budget,choice,autonomy,actor,created_at,updated_at)
                     VALUES(?1,?2,?3,?4,?1,0,'chat','Fixture run',?5,'{}','{}','prepare',?7,?6,?6)",
                    params![run,ws,chat,a,state,tx.now,json!(Actor::Owner).to_string()],
                )?;
                if state == "done" {
                    tx.execute(
                        "INSERT INTO messages(id,workspace_id,conversation_id,sender,agent_id,state,run_id,text,created_at,updated_at)
                         VALUES(?1,?2,?3,'agent',?4,'complete',?5,'Fixture reply',?6,?6)",
                        params![new_id("msg"),ws,chat,a,run,tx.now],
                    )?;
                } else if state == "waiting" {
                    tx.execute(
                        "INSERT INTO run_waits(id,workspace_id,run_id,kind,key,title,state,created_at,updated_at)
                         VALUES(?1,?2,?3,'owner',?1,'Fixture question','open',?4,?4)",
                        params![new_id("wait"),ws,run,tx.now],
                    )?;
                }
            }
            Ok(())
        })
        .unwrap();
    let attention = vec![("question".to_owned(), question.clone())];
    for c in [&owner, &member, &peer, &viewer] {
        assert_eq!(notices(c).await, attention);
    }

    let host = preference(&owner, &a).await;
    let mute = set(&owner, &a, "nothing").await;
    assert!(notices(&owner).await.is_empty());
    assert_eq!(notices(&member).await, attention);
    assert_eq!(listed(&owner, &a).await["reader_notify"], "nothing");
    assert_eq!(listed(&owner, &a).await["notify"], "needs_you");
    assert!(listed(&member, &a).await.get("reader_notify").is_none());
    assert_eq!(owner.call(SET, change(&a, &host, "everything")).await.unwrap_err().code, Code::Conflict);
    assert_eq!(member.call(SET, change(&a, &mute, "everything")).await.unwrap_err().code, Code::Conflict);
    set(&owner, &a, "inherit").await;
    assert_eq!(notices(&owner).await, attention);
    let exact = set(&member, &a, "everything").await;
    let mut with_reply = attention.clone();
    with_reply.push(("finished".into(), direct.clone()));
    assert_eq!(notices(&member).await, with_reply);
    assert_eq!(notices(&peer).await, attention);
    let choice = call(&member, "conversations.channel_alerts", json!({"id":group})).await;
    call(&member, "conversations.set_channel_alerts", change(&group, &choice, "finished")).await;
    set(&member, &a, "needs_you").await;
    assert_eq!(notices(&member).await, [attention[0].clone(), ("finished".into(), group.clone())]);
    set(&member, &a, "nothing").await;
    assert!(notices(&member).await.is_empty(), "channel finished cannot unmute the member's agent");
    set(&member, &a, "everything").await;
    let paused = call(&member, "conversations.alert_pause", json!({"id":group})).await;
    let mute = call(&member, "conversations.set_alert_pause", change(&group, &paused, "mute")).await;
    assert_eq!(notices(&member).await, with_reply, "the chat pause still takes precedence");
    call(&member, "conversations.set_alert_pause", change(&group, &mute, "resume")).await;

    let scope = |agents| json!({"id":device(&member), "workspace_id":ws, "agents":agents});
    call(&owner, "devices.set_agents", scope(json!({(a.clone()):"view"}))).await;
    assert_eq!(
        notices(&member).await,
        with_reply,
        "a missing group participant grant hides the group notice"
    );
    assert_eq!(set(&member, &a, "needs_you").await["mode"], "needs_you");
    call(&owner, "devices.set_agents", scope(json!({}))).await;
    assert!(notices(&member).await.is_empty());
    assert_eq!(member.call(GET, json!({"id":a})).await.unwrap_err().code, Code::NotFound);
    assert_eq!(member.call(SET, change(&a, &exact, "nothing")).await.unwrap_err().code, Code::NotFound);

    call(&owner, "devices.set_agents", scope(Value::Null)).await;
    let elsewhere =
        create(&owner, "workspaces.create", json!({"name":"Other fixture","kind":"business"})).await;
    let outside = k.ctx(peer.actor.clone(), Some(&elsewhere));
    assert_eq!(outside.call(GET, json!({"id":a})).await.unwrap_err().code, Code::NotFound);
    let removed = preference(&member, &a).await;
    call(&owner, "devices.set_workspaces", json!({"id":device(&member),"workspaces":[elsewhere]})).await;
    assert!(member.call("runs.notices", json!({})).await.is_err());
    assert!(member.call(GET, json!({"id":a})).await.is_err());
    call(&owner, "devices.set_workspaces", json!({"id":device(&member),"workspaces":[ws]})).await;
    assert_eq!(preference(&member, &a).await["mode"], "inherit");
    assert_eq!(member.call(SET, change(&a, &removed, "nothing")).await.unwrap_err().code, Code::Conflict);

    k.db()
        .write(|tx| {
            tx.execute("UPDATE devices SET role='viewer' WHERE id=?", [device(&member)])?;
            Ok(())
        })
        .unwrap();
    assert!(
        member.call(GET, json!({"id":a})).await.is_err(),
        "old member context cannot read after downgrade"
    );
    assert!(member.call(SET, change(&a, &removed, "nothing")).await.is_err());
    call(&owner, "agents.archive", json!({"id":a})).await;
    assert_eq!(peer.call(GET, json!({"id":a})).await.unwrap_err().code, Code::NotFound);
    assert!(notices(&peer).await.is_empty());
}
