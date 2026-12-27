//! Destructive channel actions require a current review and an interactive owner.
use chausar_agents::Agents;
use chausar_kernel::testkit::{self, eventually};
use chausar_kernel::{Actor, Code, Ctx, Role};
use chausar_providers::testkit::Scripted;
use serde_json::{Value, json};

const PREVIEW: &str = "conversations.clear_preview";
const CLEAR: &str = "conversations.clear";

async fn ok(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|err| panic!("{op}: {err:?}"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_the_owner_can_clear_the_reviewed_channel_and_audience() {
    let brain = Scripted::echo();
    let k = testkit::kernel(vec![
        Box::new(chausar_providers::testkit::module(brain)),
        Box::new(Agents),
        Box::new(chausar_server::ServerModule::default()),
    ])
    .await;
    let owner = testkit::owner(&k);
    let ws = owner.workspace().unwrap();
    let a = ok(&owner, "agents.lead", json!({})).await["id"].clone();
    let b = ok(&owner, "agents.create", json!({"name":"Mira"})).await["id"].clone();
    let roster = json!([a, b]);
    let create = json!({"title":"Pottery studio","agent_ids":roster});
    let chat = ok(&owner, "conversations.create", create.clone()).await["id"].clone();
    let other = ok(&owner, "conversations.create", create).await["id"].clone();
    let channel = json!({"id":chat});
    let room = json!({"conversation_id":chat});
    let sent = ok(&owner, "messages.send", json!({"conversation_id":chat,"text":"Workshop clay"})).await;
    let run = sent["run_id"].as_str().unwrap();
    eventually("the local scripted reply", || {
        owner
            .read(|db| Ok(db.query_row("SELECT state='done' FROM runs WHERE id=?", [run], |r| r.get(0))?))
            .unwrap()
    })
    .await;

    let first = ok(&owner, PREVIEW, channel.clone()).await;
    assert_eq!(first["readers"], json!([]));
    assert_eq!(owner.call(CLEAR, channel.clone()).await.unwrap_err().code, Code::Conflict);
    let old = json!({"id":chat,"revision":first["revision"]});
    assert_eq!(
        owner.call(CLEAR, json!({"id":other,"revision":first["revision"]})).await.unwrap_err().code,
        Code::Conflict
    );

    // A real device grant in this engine. The device still cannot read the review or clear history.
    k.db()
        .write(|tx| {
            for (id, role) in [("dev_mina", "member"), ("dev_visitor", "viewer")] {
                tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces) VALUES(?1,?1,?2,?1,0,?3)",
                chausar_kernel::rusqlite::params![id, role, json!([ws]).to_string()],
            )?;
            }
            Ok(())
        })
        .unwrap();
    assert_eq!(owner.call(CLEAR, old).await.unwrap_err().code, Code::Conflict);
    let full = ok(&owner, PREVIEW, channel.clone()).await;
    assert_eq!(full["readers"].as_array().unwrap().len(), 2);
    ok(&owner, "devices.set_agents", json!({"id":"dev_visitor","workspace_id":ws,"agents":{}})).await;
    assert_eq!(
        owner.call(CLEAR, json!({"id":chat,"revision":full["revision"]})).await.unwrap_err().code,
        Code::Conflict
    );
    let latest = ok(&owner, PREVIEW, channel.clone()).await;
    assert_eq!(latest["readers"][0]["device_id"], "dev_mina");
    let request = json!({"id":chat,"revision":latest["revision"]});

    let rules = json!({"policy":{"title":"Fixture standing permission","rule":"allow",
        "scope":{"tools":[CLEAR,PREVIEW],"agent_ids":[a]},"limits":{"count_per_day":10}}});
    ok(&owner, "permissions.save", rules).await;
    let agent = testkit::agent(&k, a.as_str().unwrap());
    let actors = [
        k.ctx(Actor::Person { device_id: "dev_mina".into(), role: Role::Member }, Some(ws)),
        k.ctx(Actor::Person { device_id: "dev_visitor".into(), role: Role::Viewer }, Some(ws)),
        k.ctx(
            Actor::Workflow { workflow_id: "wf_fixture".into(), run_id: run.into(), step: None, reach: None },
            Some(ws),
        ),
        owner.clone().with_model_request("synthetic".into()),
        owner.clone().with_actor(Actor::system("fixture")),
    ];
    for who in &actors {
        assert!(who.call(PREVIEW, channel.clone()).await.is_err());
        assert_ne!(who.call(CLEAR, request.clone()).await.unwrap_err().code, Code::ApprovalRequired);
    }
    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        ok(&owner, "agents.update", json!({"id":a,"autonomy":level})).await;
        assert_eq!(json!(agent.autonomy().unwrap()), level);
        assert_eq!(agent.call(PREVIEW, channel.clone()).await.unwrap_err().code, Code::Denied, "{level}");
        assert_ne!(
            agent.call(CLEAR, request.clone()).await.unwrap_err().code,
            Code::ApprovalRequired,
            "{level}"
        );
    }

    let remote = ok(&owner, "workspaces.create", json!({"name":"Another studio","kind":"business"})).await;
    let away = k.ctx(Actor::Owner, remote["id"].as_str());
    assert_eq!(away.call(PREVIEW, channel.clone()).await.unwrap_err().code, Code::NotFound);
    assert_eq!(away.call(CLEAR, request.clone()).await.unwrap_err().code, Code::NotFound);
    assert_eq!(ok(&owner, "messages.list", room.clone()).await.as_array().unwrap().len(), 2);

    ok(&owner, CLEAR, request.clone()).await;
    let kept = ok(&owner, "conversations.get", channel).await;
    assert_eq!(kept["agent_ids"], roster);
    assert_eq!(kept["title"], "Pottery studio");
    assert_eq!(ok(&actors[0], "messages.list", room.clone()).await, json!([]));
    assert!(actors[1].call("messages.list", room).await.is_err());
    assert_eq!(owner.call(CLEAR, request).await.unwrap_err().code, Code::Conflict);
}
