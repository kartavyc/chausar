mod common;

use chausar_kernel::{Code, testkit};
use chausar_providers::testkit::Scripted;
use common::{Desk, id};
use serde_json::{Value, json};

async fn chat(d: &Desk, title: &str, agents: &[&str]) -> String {
    id(&d.ok("conversations.create", json!({"title":title,"agent_ids":agents})).await)
}

fn shows(review: &Value, label: &str, text: &str) -> bool {
    review["shown"]
        .as_array()
        .unwrap()
        .iter()
        .any(|row| row["label"] == label && row["text"].as_str().is_some_and(|value| value.contains(text)))
}

#[tokio::test(flavor = "multi_thread")]
async fn removal_checks_the_review_and_preserves_shared_chats_tasks_and_files() {
    let d = Desk::new(Scripted::echo()).await;
    let agent = d.agent("Mira").await;
    let other = d.agent("Ishan").await;
    let private = chat(&d, "Private notes", &[&agent]).await;
    let shared = chat(&d, "Shared notes", &[&agent, &other]).await;
    let evidence = chat(&d, "Task evidence", &[&agent]).await;
    let source = chat(&d, "Chat with a branch", &[&agent]).await;
    let branch = id(&d.ok("conversations.branch", json!({"id":source,"title":"The branch"})).await);
    let task = id(&d.ok("tasks.create", json!({"title":"Prepare the synthetic receipts"})).await);
    d.k.db().write(|tx| {
        tx.execute(
            "UPDATE tasks SET conversation_id=?,agent_id=?,evidence='[{\"kind\":\"note\",\"text\":\"Checked\"}]'
             WHERE id=?",
            [&evidence, &agent, &task],
        )?;
        Ok(())
    }).unwrap();
    let ws = d.owner().workspace().unwrap().to_string();
    let path = d.home.dir(&format!("files/{ws}/Agents/Mira")).unwrap().join("owner.txt");
    std::fs::write(&path, "keep my file").unwrap();

    let r = d.ok("agents.remove_preview", json!({"id":agent})).await;
    assert!(shows(&r, "Goes", "Private notes"));
    assert!(shows(&r, "Stays", "linked folders"));
    for title in ["Shared notes", "Task evidence", "Chat with a branch", "The branch"] {
        assert!(shows(&r, "Chat kept", title), "{r:#}");
    }
    let added = chat(&d, "New private notes", &[&agent]).await;
    let old = json!({"id":agent,"reviewed":r["revision"]});
    assert_eq!(d.call("agents.remove", old.clone()).await.unwrap_err().code, Code::Conflict);
    d.ok("conversations.get", json!({"id":private})).await;

    let reviewed = d.ok("agents.remove_preview", json!({"id":agent})).await["revision"].clone();
    let input = json!({"id":agent,"reviewed":reviewed});
    d.k.db()
        .write(|tx| {
            tx.execute_batch(
                "CREATE TRIGGER pause_removal BEFORE DELETE ON agents
             BEGIN SELECT RAISE(ABORT, 'synthetic interruption'); END;",
            )?;
            Ok(())
        })
        .unwrap();
    assert!(d.call("agents.remove", input.clone()).await.is_err());
    d.ok("agents.get", json!({"id":agent})).await;
    d.ok("conversations.get", json!({"id":private})).await;
    d.k.db()
        .write(|tx| {
            tx.execute_batch("DROP TRIGGER pause_removal;")?;
            Ok(())
        })
        .unwrap();
    d.ok("agents.remove", input.clone()).await;
    // A disconnected owner can repeat their exact review after the engine restarts.
    let d = d.restart().await;
    d.ok("agents.remove", input).await;
    assert_eq!(d.call("agents.remove", old).await.unwrap_err().code, Code::NotFound);
    for cid in [private, added] {
        assert_eq!(d.call("conversations.get", json!({"id":cid})).await.unwrap_err().code, Code::NotFound);
    }
    for cid in [shared, evidence, source, branch] {
        d.ok("conversations.get", json!({"id":cid})).await;
    }
    assert_eq!(std::fs::read_to_string(path).unwrap(), "keep my file");
    let task = d.ok("tasks.get", json!({"id":task})).await;
    assert_eq!(task["evidence"][0]["text"], "Checked");
    assert!(task["agent_id"].is_null());
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn removal_preview_is_owner_only_and_cannot_offer_the_lead() {
    let d = Desk::new(Scripted::echo()).await;
    let agent = d.agent("Mira").await;
    let lead = id(&d.lead().await);
    let requester = testkit::agent(&d.k, &agent);
    assert_eq!(
        requester.call("agents.remove_preview", json!({"id":agent})).await.unwrap_err().code,
        Code::Denied
    );
    assert_eq!(
        d.call("agents.remove_preview", json!({"id":lead})).await.unwrap_err().code,
        Code::InvalidInput
    );
    assert_eq!(d.call("agents.remove", json!({"id":lead})).await.unwrap_err().code, Code::InvalidInput);
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_approved_removal_rolls_back_if_its_result_cannot_be_committed() {
    let d = Desk::new(Scripted::echo()).await;
    let agent = d.agent("Mira").await;
    let private = chat(&d, "Private notes", &[&agent]).await;
    let lead = id(&d.lead().await);
    let requester = testkit::agent(&d.k, &lead);
    let ask = requester.call("agents.remove", json!({"id":agent})).await.unwrap_err();
    assert_eq!(ask.code, Code::ApprovalRequired);
    let data = ask.data.unwrap();
    let id = data["approval_id"].as_str().unwrap();
    let req = d.ok("approvals.get", json!({"id":id})).await;
    d.k.db()
        .write(|tx| {
            tx.execute_batch(
                "CREATE TRIGGER interrupt_approval BEFORE UPDATE OF state ON approvals
             WHEN NEW.tool='agents.remove' AND NEW.state='done'
             BEGIN SELECT RAISE(ABORT, 'synthetic interruption'); END;",
            )?;
            Ok(())
        })
        .unwrap();
    d.ok("approvals.answer", json!({"id":id,"approve":true,"seen":req["facts"]["bound"]})).await;
    testkit::eventually("the approval recorded the failure", || {
        d.k.db().read(|db| chausar_kernel::approval::get(db, id)).unwrap().state
            == chausar_kernel::approval::ApprovalState::Failed
    })
    .await;
    d.ok("agents.get", json!({"id":agent})).await;
    d.ok("conversations.get", json!({"id":private})).await;
    d.k.shutdown().await;
}
