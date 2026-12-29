use super::*;
use chausar_kernel::rusqlite::OptionalExtension;
use chausar_kernel::{Role, SECOND, Vault, external, job};

#[tokio::test(flavor = "multi_thread")]
async fn task_callback_retry_stops_after_chat_access_is_lost_across_restart() {
    let brain = Scripted::new([answer("Private sample result")]);
    let desk = Desk::start_clients(brain.clone(), false, true).await;
    let ws = testkit::first_workspace(&desk.k);
    let owner = desk.ctx(&ws);
    let agent = bot(&owner, "Fictional guide").await;
    let (_, device) = desk.pair(&ws, "member").await;
    let (key, id) = issue(&desk, &device, &ws, &[&agent]).await;
    owner
        .call(
            "devices.mcp_callback_enable",
            json!({"key_id":id,"callback_url":"https://receiver.invalid/fixture"}),
        )
        .await
        .unwrap();

    // Start at the transport's binding boundary. A missing vault entry forces a
    // definite failure before DNS, even if a regression lets a retry through.
    let grant: String = owner
        .write(|tx| {
            let grant: String =
                tx.query_row("SELECT id FROM mcp_callbacks WHERE key_id=?", [&id], |r| r.get(0))?;
            assert!(Vault::remove_named(tx, &format!("mcp_callback:{grant}:address"))?);
            Ok(grant)
        })
        .unwrap();
    let member = Actor::Person { device_id: device.clone(), role: Role::Member };
    let sent = desk
        .k
        .ctx(member, Some(&ws))
        .with_remote_origin(true)
        .with_model_request(format!("mcp:{id}:req_fixture:callback:{grant}"))
        .call("messages.send", json!({"to":[agent],"text":"Private sample request"}))
        .await
        .unwrap();
    let run = sent["run_id"].as_str().unwrap();
    let pending = || -> Option<(String, i64)> {
        owner
            .read(|db| {
                Ok(db
                    .query_row(
                        "SELECT id,run_at FROM jobs WHERE kind='kernel.task_callback'
                         AND payload=? AND state='waiting'
                         AND EXISTS (SELECT 1 FROM receipts WHERE tool='tasks.callback' AND state='failed')",
                        [json!(run).to_string()],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?)
            })
            .unwrap()
    };
    testkit::eventually("a failed callback waiting for its retry", || pending().is_some()).await;
    let (job_id, retry) = pending().unwrap();
    assert_eq!(retry, desk.k.now() + 30 * SECOND);
    assert_eq!(follow(&desk, &key, run).await["structuredContent"]["state"], "done");
    owner
        .call("devices.set_agents", json!({"id":device,"workspace_id":ws,"agents":{(agent):"view"}}))
        .await
        .unwrap();
    assert_eq!(follow(&desk, &key, run).await, follow(&desk, &key, "run_missing").await);
    desk.k.shutdown().await;

    let clock = desk.k.clock().clone();
    clock.advance(retry - clock.now());
    let k = testkit::open(desk.k.home().clone(), clock, Desk::modules(brain.clone()));
    k.start().await.unwrap();
    testkit::eventually("callback retired after losing access", || {
        k.db().read(|db| job::get(db, &job_id)).unwrap().state == job::JobState::Done
    })
    .await;
    let receipts = k.db().read(|db| external::list(db, &ws, None, 10)).unwrap();
    assert_eq!(receipts.len(), 1);
    let receipt = &receipts[0];
    assert_eq!(receipt.tool, "tasks.callback");
    assert_eq!(receipt.state, external::ReceiptState::Failed);
    assert_eq!(receipt.attempts, 1);
    assert_eq!(receipt.request, json!({"id":receipt.key.strip_prefix("task_callback:").unwrap()}));
    assert_eq!(brain.seen().len(), 1);
    k.shutdown().await;
}
