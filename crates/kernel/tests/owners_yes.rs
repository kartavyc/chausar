//! An operation kept to the owner's yes (`Op::owners_yes`): an agent or a workflow waits for the
//! owner every time, even for a read and even under a rule that allows everything; a rule that
//! refuses still refuses; people and the owner are not asked.

use chausar_kernel::approval::{self, Answer, ApprovalState};
use chausar_kernel::testkit::{self, agent, eventually, first_workspace, owner};
use chausar_kernel::*;
use serde_json::{Value, json};

struct Gather;
#[async_trait::async_trait]
impl Module for Gather {
    fn name(&self) -> &'static str {
        "gather_demo"
    }
    fn register(&self, s: &mut Setup) {
        s.ops.add(
            Op::read("demo.gather", "Gather everything about one person")
                .owners_yes("It puts everything about one person in one place."),
            |_: Ctx, v: Value| async move { Ok::<Value, Error>(json!({ "about": v["who"] })) },
        );
    }
}

fn yes(id: &str) -> Answer {
    Answer {
        id: id.into(),
        approve: true,
        note: None,
        remember: None,
        limits: None,
        input: None,
        seen: Some(testkit::seen(id)),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_gathers_only_with_the_owners_yes_each_time() {
    let k = testkit::kernel(vec![Box::new(Gather)]).await;
    let me = owner(&k);
    let all = json!({"policy": {"title": "Anything", "rule": "allow", "scope": {"tools": ["*"]}}});
    me.call("permissions.save", all).await.unwrap();

    let a = agent(&k, "agt_1");
    let e = a.call("demo.gather", json!({"who": "asha@example.test"})).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");
    let id = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
    let why = k.db().read(|c| approval::get(c, &id)).unwrap();
    assert!(serde_json::to_string(&why).unwrap().contains("everything about one person"), "{why:?}");
    approval::answer(&me, yes(&id)).await.unwrap();
    eventually("the agreed call to run", || {
        k.db().read(|c| approval::get(c, &id)).unwrap().state == ApprovalState::Done
    })
    .await;
    // The yes was for that call only.
    let again = a.call("demo.gather", json!({"who": "asha@example.test"})).await.unwrap_err();
    assert_eq!(again.code, Code::ApprovalRequired);

    // A refusing rule still refuses.
    let no = json!({"policy": {"title": "Never", "rule": "deny", "scope": {"tools": ["demo.gather"]}}});
    me.call("permissions.save", no).await.unwrap();
    assert_eq!(a.call("demo.gather", json!({})).await.unwrap_err().code, Code::Denied);

    // The owner and the people who work with them are not asked.
    assert!(me.call("demo.gather", json!({"who": "x"})).await.is_ok());
    let ws = first_workspace(&k);
    let viewer = k.ctx(Actor::Person { device_id: "dev_1".into(), role: Role::Viewer }, Some(&ws));
    assert!(viewer.call("demo.gather", json!({"who": "x"})).await.is_ok());
    k.shutdown().await;
}
