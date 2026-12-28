use std::sync::Arc;

use chausar_kernel::policy::{AgentEmailAccess, AgentEmailGrant};
use chausar_kernel::testkit::{self, first_workspace, owner};
use chausar_kernel::{Actor, Code, Ctx, Effect, Error, Facts, Module, Op, Setup};
use serde_json::{Value, json};

const RECIPIENT: &str = "letter+proof@example.test";

struct PolicyFixture;

#[async_trait::async_trait]
impl Module for PolicyFixture {
    fn name(&self) -> &'static str {
        "agent_email_permission_fixture"
    }

    fn register(&self, setup: &mut Setup) {
        setup.provide(Arc::new(AgentEmailAccess(|_, _, agent, _| Ok(matches!(agent, "agt_1" | "agt_2")))));
        setup.hands(|_, actor| match actor {
            Actor::Agent { run_id, .. } if run_id == "run_shared" => Ok(vec!["agt_2".into()]),
            _ => Ok(vec![]),
        });
        for name in ["inbox.send", "inbox.follow_up", "gmail.send"] {
            setup.ops.add(
                Op::new(Effect::Send, name, "Check a synthetic destination").facts(|v| Facts {
                    connector: v["channel"].as_str().map(str::to_owned),
                    recipient: v["recipient"].as_str().map(str::to_owned),
                    recipients: v["copy"].as_str().map(str::to_owned).into_iter().collect(),
                    ..Facts::default()
                }),
                |ctx: Ctx, _: Value| async move { Ok::<Value, Error>(json!(ctx.agent_email_grant())) },
            );
        }
    }
}

fn grant() -> Value {
    json!({"agent_email": true, "policy": {
        "title": "One address for proofs", "rule": "allow",
        "scope": {"agent_ids":["agt_1"], "tools":["inbox.send"], "effects":["send"],
                  "recipients":[RECIPIENT], "connectors":["gmail"]}
    }})
}

#[tokio::test]
async fn scopes_one_inbox_send_and_rechecks_a_queued_delivery_after_withdrawal() {
    let k = testkit::kernel(vec![Box::new(PolicyFixture)]).await;
    let workspace = first_workspace(&k);
    let owner = owner(&k);
    let agent = testkit::agent(&k, "agt_1");
    let peer = testkit::agent(&k, "agt_2");
    let shared =
        k.ctx(Actor::Agent { agent_id: "agt_1".into(), run_id: "run_shared".into() }, Some(&workspace));
    let saved = owner.call("permissions.save", grant()).await.unwrap();
    assert_eq!(owner.call("permissions.save", grant()).await.unwrap()["id"], saved["id"]);
    let mail = json!({"channel":"gmail", "recipient":RECIPIENT});
    let proof: AgentEmailGrant =
        serde_json::from_value(agent.call("inbox.send", mail.clone()).await.unwrap()).unwrap();
    for (ctx, op, input) in [
        (&agent, "inbox.send", json!({"channel":"gmail", "recipient":"letter@example.test"})),
        (&agent, "inbox.send", json!({"channel":"gmail", "recipient":RECIPIENT,"copy":"other@example.test"})),
        (&agent, "inbox.send", json!({"channel":"mail", "recipient":RECIPIENT})),
        (&agent, "inbox.send", json!({"channel":"gmail"})),
        (&agent, "inbox.follow_up", mail.clone()),
        (&agent, "gmail.send", mail.clone()),
        (&peer, "inbox.send", mail.clone()),
        (&shared, "inbox.send", mail.clone()),
    ] {
        assert_eq!(ctx.call(op, input).await.unwrap_err().code, Code::ApprovalRequired);
    }
    let check = |to| owner.write(|tx| proof.check(&owner, tx, "gmail", to));
    check(RECIPIENT).unwrap();
    assert_eq!(check("letter@example.test").unwrap_err().code, Code::Denied);

    let ask = owner
        .call(
            "permissions.save",
            json!({"policy": {
                "title":"Review workspace mail", "rule":"ask", "scope":{"effects":["send"]}
            }}),
        )
        .await
        .unwrap();
    assert_eq!(agent.call("inbox.send", mail.clone()).await.unwrap_err().code, Code::ApprovalRequired);
    assert_eq!(check(RECIPIENT).unwrap_err().code, Code::Denied);
    assert_eq!(
        owner
            .call("permissions.remove", json!({"id":ask["id"],"agent_email_for":"agt_1"}))
            .await
            .unwrap_err()
            .code,
        Code::NotFound
    );
    owner.call("permissions.remove", json!({"id":ask["id"]})).await.unwrap();
    check(RECIPIENT).unwrap();
    let deny = owner
        .call(
            "permissions.save",
            json!({"policy": {
                "title":"Block this destination", "rule":"deny", "scope":{"recipients":[RECIPIENT]}
            }}),
        )
        .await
        .unwrap();
    assert_eq!(agent.call("inbox.send", mail.clone()).await.unwrap_err().code, Code::Denied);
    assert_eq!(check(RECIPIENT).unwrap_err().code, Code::Denied);
    owner.call("permissions.remove", json!({"id":deny["id"]})).await.unwrap();

    let unrelated = owner
        .call("workspaces.create", json!({"name":"Other print studio", "kind":"business"}))
        .await
        .unwrap();
    let elsewhere = k.ctx(Actor::Owner, unrelated["id"].as_str());
    assert_eq!(
        elsewhere
            .call("permissions.remove", json!({"id":saved["id"],"agent_email_for":"agt_1"}))
            .await
            .unwrap_err()
            .code,
        Code::NotFound
    );

    owner.call("permissions.remove", json!({"id":saved["id"],"agent_email_for":"agt_1"})).await.unwrap();
    assert_eq!(check(RECIPIENT).unwrap_err().code, Code::Denied);
    assert_eq!(agent.call("inbox.send", mail).await.unwrap_err().code, Code::ApprovalRequired);
}

#[tokio::test]
async fn asking_first_overrides_existing_allows_for_this_agents_inbox_email() {
    let k = testkit::kernel(vec![Box::new(PolicyFixture)]).await;
    let owner = owner(&k);
    let sender = testkit::agent(&k, "agt_1");
    let peer = testkit::agent(&k, "agt_2");
    let email = json!({"channel":"gmail", "recipient":RECIPIENT});
    let legacy =
        json!({"policy":{"title":"Previously allowed","rule":"allow","scope":{"recipients":[RECIPIENT]}}});
    owner.call("permissions.save", legacy).await.unwrap();
    assert!(sender.call("inbox.send", email.clone()).await.is_ok());
    let ask = json!({"agent_email": true, "policy":{
        "title":"Review inbox email","rule":"ask",
        "scope":{"tools":["inbox.send"], "effects":["send"], "agent_ids":["agt_1"], "connectors":["gmail","mail","outlook"]}
    }});
    assert_eq!(sender.call("permissions.save", ask.clone()).await.unwrap_err().code, Code::ApprovalRequired);
    let saved = owner.call("permissions.save", ask).await.unwrap();
    assert_eq!(sender.call("inbox.send", email.clone()).await.unwrap_err().code, Code::ApprovalRequired);
    assert!(peer.call("inbox.send", email.clone()).await.is_ok());
    assert!(sender.call("gmail.send", email.clone()).await.is_ok());
    owner.call("permissions.remove", json!({"id":saved["id"],"agent_email_for":"agt_1"})).await.unwrap();
    assert!(sender.call("inbox.send", email).await.is_ok());
}

#[tokio::test]
async fn rejects_a_domain_wildcard_a_cross_workspace_agent_and_a_scope_change() {
    let k = testkit::kernel(vec![Box::new(PolicyFixture)]).await;
    let owner = owner(&k);
    for (field, value, expected) in [
        ("recipients", json!(["@example.test"]), Code::InvalidInput),
        ("recipients", json!([]), Code::InvalidInput),
        ("tools", json!(["inbox.*"]), Code::InvalidInput),
        ("agent_ids", json!(["agt_1", "agt_2"]), Code::InvalidInput),
        ("agent_ids", json!(["agt_elsewhere"]), Code::NotFound),
    ] {
        let mut input = grant();
        input["policy"]["scope"][field] = value;
        assert_eq!(owner.call("permissions.save", input).await.unwrap_err().code, expected);
    }
    let saved = owner.call("permissions.save", grant()).await.unwrap();
    let scope_change = json!({"id":saved["id"],"policy":{"title":"Different scope", "rule":"allow", "scope":{"tools":["*"]}}});
    assert_eq!(owner.call("permissions.save", scope_change).await.unwrap_err().code, Code::Conflict);
}
