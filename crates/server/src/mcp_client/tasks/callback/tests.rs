//! No DNS or sockets. Use the real key, vault, workspace, queue and revocation
//! machinery with just a synthetic run identity in place of a provider.
use super::*;
use crate::ServerModule;
use chausar_kernel::people::agents::AgentInWorkspace;
use chausar_kernel::{Actor, Autonomy, Clock, Module, Reach, Role, testkit};
use serde_json::Value;
use std::sync::Arc;

const URL: &str = "https://receiver.example.test/fictional";

struct Fixture(Autonomy);
#[async_trait::async_trait]
impl Module for Fixture {
    fn name(&self) -> &'static str {
        "callback_fixture"
    }

    fn register(&self, s: &mut Setup) {
        let level = self.0;
        s.autonomy(move |_, _, _| Ok(level));
        s.provide(Arc::new(AgentInWorkspace(|_, _, agent| Ok(agent == "agt_sample"))));
        s.provide(Arc::new(McpTaskWork {
            agent: |_, _, _, _| Ok(Some("agt_sample".into())),
            revoke: |_, _| Ok(()),
        }));
    }
}

fn open(level: Autonomy) -> Kernel {
    testkit::open(
        testkit::temp_home(),
        Clock::manual(testkit::START),
        vec![Box::new(ServerModule::default()), Box::new(Fixture(level))],
    )
}

#[test]
fn reject_unsafe_or_ambiguous_receivers_before_any_lookup() {
    for raw in [
        "http://example.test",
        "https://user@receiver.example.test",
        "https://@receiver.example.test",
        "https://receiver.example.test:444/path",
        "https://localhost",
        "https://a.localhost.",
        "https://127.1",
        "https://[::1]",
        "https://[::ffff:192.168.1.1]",
        "https://169.254.169.254",
        "https://0x7f000001",
        "https://10.0.0.1",
        "https://host.example.test?key=fixture",
        "https://host.example.test/#fragment",
        "https://example.test\\other",
        "https://example.test\n/path",
    ] {
        assert!(destination(raw).is_err(), "{raw}");
    }
    assert_eq!(destination("https://receiver.example.test:443/fictional").unwrap().as_str(), URL);
}

#[tokio::test]
async fn an_agent_workflow_or_paired_owner_cannot_authorize_a_receiver() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let k = open(level);
        let ws = testkit::first_workspace(&k);
        let owner = testkit::owner(&k);
        let workflow = Actor::Workflow {
            workflow_id: "wf_test".into(),
            run_id: "run_test".into(),
            step: None,
            reach: Some(Reach { autonomy: level, agents: vec![], tools: None, author: None }),
        };
        for ctx in [
            testkit::agent(&k, "agt_sample"),
            k.ctx(workflow, Some(&ws)),
            k.ctx(Actor::Person { device_id: "member".into(), role: Role::Member }, Some(&ws)),
            k.ctx(Actor::system(JOB), Some(&ws)),
            owner.clone().with_device(Some("phone"), true),
            owner.clone().with_remote_origin(true),
        ] {
            for (operation, input) in [
                (ENABLE, json!({"key_id":"mkey_sample","callback_url":URL})),
                (DISABLE, json!({"key_id":"mkey_sample"})),
            ] {
                assert_eq!(ctx.call(operation, input).await.unwrap_err().code, Code::Denied);
            }
        }
    }
}

async fn issue(owner: &Ctx) -> Client {
    let ws = owner.workspace().unwrap();
    let issued = owner
        .call(
            "devices.mcp_key_issue",
            json!({
                "name":"Sample reader", "device_id":"member","workspace_id":ws,"bot_ids":["agt_sample"],
            }),
        )
        .await
        .unwrap();
    let key =
        owner.read(|db| model_keys::mcp_credential(db, issued["id"].as_str().unwrap(), ws)).unwrap().unwrap();
    Client::connect(owner.k.clone(), key).unwrap()
}

#[tokio::test]
async fn only_the_approved_key_and_address_can_bind_and_revocation_survives_reenrollment() {
    let k = open(Autonomy::Suggest);
    let c = testkit::owner(&k);
    let ws = c.workspace().unwrap();
    c.write(|tx| {
        tx.execute("INSERT INTO devices(id,name,role,token_hash,created_at) VALUES('member','Sample','member','hash',0)", [])?;
        tx.execute("CREATE TABLE runs(id TEXT PRIMARY KEY,workspace_id TEXT,key TEXT)", [])?;
        Ok(())
    }).unwrap();
    let client = issue(&c).await;
    let sibling = issue(&c).await;
    let url = destination(URL).unwrap();
    let select = || approved(&client, "agt_sample", &url);
    assert!(select().is_err());
    let enable = json!({"key_id":client.key.id,"callback_url":URL});
    let other = c.call("workspaces.create", json!({"name":"Other","kind":"business"})).await.unwrap();
    let foreign = k.ctx(Actor::Owner, other["id"].as_str());
    assert!(foreign.call(ENABLE, enable.clone()).await.is_err());
    c.call(ENABLE, enable.clone()).await.unwrap();
    let original = select().unwrap();
    let settings = c.call("devices.client_key_settings", json!({})).await.unwrap();
    let keys = settings["mcp"]["keys"].as_array().unwrap();
    assert_eq!(keys.len(), 2);
    for key in keys {
        assert_eq!(key["callback_enabled"], key["id"] == client.key.id);
    }
    let public = settings.to_string();
    assert!(!public.contains(URL) && !public.contains("whsec_") && !public.contains(&original));
    assert_eq!(c.call(ENABLE, enable.clone()).await.unwrap_err().code, Code::Conflict);
    assert!(approved(&sibling, "agt_sample", &url).is_err());
    assert!(approved(&client, "agt_other", &url).is_err());
    assert!(approved(&client, "agt_sample", &url.join("/other").unwrap()).is_err());
    let mut request = format!("model-client:mcp:{}:req_test", client.key.id);
    let run = "run_example";
    bind(&mut request, &original);
    c.write(|tx| {
        tx.execute("INSERT INTO runs VALUES(?,?,?)", params![run, ws, request])?;
        tx.execute("INSERT INTO runs VALUES('run_plain',?,'model-client:mcp:plain:req_sample')", [ws])?;
        Ok(())
    })
    .unwrap();
    let mut event = Event {
        seq: 1,
        workspace_id: Some(ws.into()),
        topic: "runs".into(),
        kind: "created".into(),
        entity_id: "run_plain".into(),
        data: Value::Null,
        actor: "fixture".into(),
        at: k.now(),
    };
    Watch.on_event(&k, &event).await.unwrap();
    event.entity_id = run.into();
    Watch.on_event(&k, &event).await.unwrap();
    Watch.on_event(&k, &event).await.unwrap();
    let jobs: Vec<String> = c
        .read(|db| {
            let mut q = db.prepare("SELECT payload FROM jobs WHERE kind=?")?;
            Ok(q.query_map([JOB], |r| r.get(0))?.collect::<chausar_kernel::rusqlite::Result<_>>()?)
        })
        .unwrap();
    assert_eq!(jobs, [json!(run).to_string()]);
    assert!(resume(&foreign, run).is_err());
    let (_, id, guard) = resume(&c, run).unwrap();
    assert_eq!(id, original);
    let old = secret(&client, &original).unwrap();
    c.call(DISABLE, json!({"key_id":client.key.id})).await.unwrap();
    assert!(guard.is_cancelled());
    let settings = c.call("devices.client_key_settings", json!({})).await.unwrap();
    assert!(settings["mcp"]["keys"].as_array().unwrap().iter().all(|key| key["callback_enabled"] == false));
    assert!(k.vault().get(&address(&original)).unwrap().is_none());
    assert!(k.vault().get(&signing_key(&original)).unwrap().is_none());
    c.call(ENABLE, enable).await.unwrap();
    let next = select().unwrap();
    assert_ne!(next, original);
    assert!(old.expose() != secret(&client, &next).unwrap().expose());
    assert!(resume(&c, run).is_err());
    c.call("devices.mcp_key_revoke", json!({"id":client.key.id})).await.unwrap();
    assert!(select().is_err());
    assert!(k.vault().get(&signing_key(&next)).unwrap().is_none());
    k.shutdown().await;
}
