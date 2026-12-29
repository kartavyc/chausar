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

#[tokio::test(flavor = "multi_thread")]
async fn old_screens_cancelled_calls_and_reused_ids_cannot_bypass_review() {
    use chausar_kernel::kernel::ClientConnection;
    use tokio_util::sync::CancellationToken;
    let d = Desk::new(Scripted::echo()).await;
    let agent = d.agent("Mira").await;
    let private = chat(&d, "A private file", &[&agent]).await;
    let target = json!({"id":agent});
    let scripted = d.agent("Scripted").await;
    let chat_by_script = chat(&d, "From a local script", &[&scripted]).await;
    d.owner()
        .with_client_connection(ClientConnection::new(CancellationToken::new()))
        .with_local_script()
        .call("agents.remove", json!({"id":scripted}))
        .await
        .unwrap();
    assert_eq!(
        d.call("conversations.get", json!({"id":chat_by_script})).await.unwrap_err().code,
        Code::NotFound
    );
    let paired = d.owner().with_paired(true);
    let desktop = d.owner().with_client_connection(ClientConnection::new(CancellationToken::new()));
    for caller in [&paired, &desktop] {
        assert_eq!(caller.call("agents.remove", target.clone()).await.unwrap_err().code, Code::Conflict);
    }
    let review = d.ok("agents.remove_preview", target.clone()).await;
    let input = json!({"id":agent,"reviewed":review["revision"]});
    let cancel = CancellationToken::new();
    cancel.cancel();
    assert_eq!(
        d.owner().with_cancel(cancel).call("agents.remove", input.clone()).await.unwrap_err().code,
        Code::Cancelled
    );
    d.ok("conversations.get", json!({"id":private})).await;
    assert_eq!(d.ok("agents.removal_status", input.clone()).await["removed"], json!([]));
    d.k.db()
        .write(|tx| {
            tx.execute("CREATE TABLE original_agent AS SELECT * FROM agents WHERE id=?", [&agent])?;
            Ok(())
        })
        .unwrap();
    paired.call("agents.remove", input.clone()).await.unwrap();
    let d = d.restart().await;
    let receipt = d.ok("agents.removal_status", input.clone()).await;
    assert_eq!(receipt["removed"][0]["deleted_chats"], 1);
    assert!(!receipt.to_string().contains("A private file"));
    assert_eq!(
        d.ok("agents.removal_status", json!({"id":agent,"reviewed":"unrelated"})).await["removed"],
        json!([])
    );
    d.k.db()
        .write(|tx| {
            tx.execute("INSERT INTO agents SELECT * FROM original_agent", [])?;
            Ok(())
        })
        .unwrap();
    for old in [target.clone(), input] {
        assert_eq!(d.call("agents.remove", old).await.unwrap_err().code, Code::Conflict);
    }
    d.ok("agents.get", target).await;
    assert_eq!(
        testkit::agent(&d.k, &agent).call("agents.removal_status", json!({})).await.unwrap_err().code,
        Code::Denied
    );
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn same_clock_edit_invalidates_agent_and_chat_reviews_even_when_the_counts_match() {
    use chausar_agents::{
        message,
        types::{Part, Sender},
    };
    let d = Desk::new(Scripted::echo()).await;
    let agent = d.agent("Mira").await;
    let private = chat(&d, "Proofs", &[&agent]).await;
    let ws = testkit::first_workspace(&d.k);
    let msg = d
        .owner()
        .write(|tx| {
            message::insert(
                tx,
                message::NewMessage::new(&ws, &private, &Sender::Owner, vec![Part::text("first version")]),
            )
        })
        .unwrap();
    let review = d.ok("agents.remove_preview", json!({"id":agent})).await;
    let chat_review = d.ok("conversations.remove_preview", json!({"id":private})).await;
    assert_eq!(chat_review["messages"], 1);
    d.k.db()
        .write(|tx| {
            tx.execute("UPDATE messages SET text='edited on a frozen clock' WHERE id=?", [&msg])?;
            Ok(())
        })
        .unwrap();
    for (op, id, revision) in [
        ("agents.remove", &agent, &review["revision"]),
        ("conversations.remove", &private, &chat_review["revision"]),
    ] {
        assert_eq!(d.call(op, json!({"id":id,"reviewed":revision})).await.unwrap_err().code, Code::Conflict);
    }
    d.ok("agents.get", json!({"id":agent})).await;
    let next = d.ok("conversations.remove_preview", json!({"id":private})).await;
    assert!(!next.to_string().contains("frozen clock"));
    d.ok("conversations.remove", json!({"id":private,"reviewed":next["revision"]})).await;
    assert_eq!(d.call("conversations.get", json!({"id":private})).await.unwrap_err().code, Code::NotFound);
    d.k.shutdown().await;
}
