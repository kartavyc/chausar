use super::*;

async fn choose(c: &Ctx, agent: Option<&str>, choice: &str) {
    let previous = c.call("agents.script_access", json!({"agent_id":agent})).await.unwrap();
    c.call("agents.set_script_access", json!({"previous":previous,"choice":choice})).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn shared_keys_observe_live_overrides_and_never_gain_another_agent() {
    let brain = Scripted::replying(|turn| {
        if turn.text().contains("Wait for paper") { vec![Step::Hang] } else { vec![answer("Sample ready")] }
    });
    let desk = Desk::start_clients(brain.clone(), true, true).await;
    let ws = testkit::first_workspace(&desk.k);
    let c = desk.ctx(&ws);
    let target = bot(&c, "Print manager").await;
    let peer = bot(&c, "Archive manager").await;
    let excluded = bot(&c, "Outside manager").await;
    let (_, device) = desk.pair(&ws, "member").await;
    let (mcp, _) = issue(&desk, &device, &ws, &[&target, &peer]).await;
    let (model, _) = desk.key(&device, &ws, &[&target, &peer]).await;
    let waiting = submit(&desk, &mcp, &target, "Wait for paper").await;
    testkit::eventually("a client task is active", || brain.seen().iter().any(|t| t.run_id == waiting)).await;
    choose(&c, Some(&peer), "on").await;
    choose(&c, None, "off").await;
    assert_eq!(run_state(&desk, &waiting).as_deref(), Some("stopped"));
    assert_eq!(follow(&desk, &mcp, &waiting).await, follow(&desk, &mcp, "run_missing").await);
    let list = good(desk.list(&model).await).await;
    assert_eq!(list["data"].as_array().unwrap().len(), 1);
    assert_eq!(list["data"][0]["id"], peer);
    let list = call_tool(&desk, &mcp, "list_agents", json!({})).await;
    let listed = list["result"]["structuredContent"]["agents"].as_array().unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0]["id"], peer);
    for op in ["devices.mcp_key_issue", "devices.model_key_issue"] {
        assert_eq!(
            c.call(
                op,
                json!({"name":"Stale selection","device_id":device,"workspace_id":ws,"bot_ids":[target,peer]})
            )
            .await
            .unwrap_err()
            .code,
            chausar_kernel::Code::Denied
        );
    }
    let settings = c.call("devices.client_key_settings", json!({})).await.unwrap();
    assert_eq!(settings["keys_in_use"], 2);
    assert!(settings["scripts_off"].as_array().unwrap().contains(&json!(target)));
    let routine = c
        .call(
            "routines.save",
            json!({
                "title":"Count stock","schedule":{"every":"1h"},"paused":true,
                "do":{"agent_id":target,"prompt":"Count paper."}
            }),
        )
        .await
        .unwrap();
    assert_eq!(
        run_routine(&desk, &desk.owner, &ws, &json!({"id":routine["id"]})).send().await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
    choose(&c, Some(&excluded), "on").await;
    for agent in [&target, &excluded] {
        assert_eq!(desk.ask(&model, agent, "Unavailable", false).await.status(), StatusCode::NOT_FOUND);
        let blocked =
            call_tool(&desk, &mcp, "submit_task", json!({"agent_id":agent,"message":"Unavailable"})).await;
        assert_eq!(blocked["result"]["isError"], true);
    }
    assert_eq!(brain.seen().len(), 1);
    good(desk.ask(&model, &peer, "Archive this", false).await).await;
    let manual = c.call("routines.run_now", json!({"id":routine["id"]})).await.unwrap();
    routine_done(&desk, &manual["id"], &target).await;
    choose(&c, Some(&target), "on").await;
    good(desk.ask(&model, &target, "New stock", false).await).await;
    assert_eq!(run_state(&desk, &waiting).as_deref(), Some("stopped"));
    assert_eq!(
        c.read(|db| Ok(db.query_row(
            "SELECT count(*) FROM client_requests WHERE agent_id=?",
            [&target],
            |r| r.get::<_, i64>(0)
        )?))
        .unwrap(),
        2
    );
    desk.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn disabling_script_work_withdraws_its_pending_tool_decision() {
    check_approval(false).await;
    check_approval(true).await;
}

async fn check_approval(approved: bool) {
    let brain =
        Scripted::new([call("files.write", json!({"path":"labels.txt","text":"sample"})), answer("Done")]);
    let desk = Desk::start_clients(brain, false, false).await;
    let ws = testkit::first_workspace(&desk.k);
    let c = desk.ctx(&ws);
    let target = bot(&c, "Fictional typesetter").await;
    c.call(
        "permissions.save",
        json!({"policy":{"title":"Check type","rule":"ask",
        "scope":{"tools":["files.write"],"agent_ids":[target]}}}),
    )
    .await
    .unwrap();
    let routine = c
        .call(
            "routines.save",
            json!({
                "title":"Print test","schedule":{"every":"1h"},"paused":true,
                "do":{"agent_id":target,"prompt":"Make a label."}
            }),
        )
        .await
        .unwrap();
    choose(&c, None, "off").await;
    choose(&c, Some(&target), "on").await;
    good(run_routine(&desk, &desk.owner, &ws, &json!({"id":routine["id"]})).send().await.unwrap()).await;
    testkit::eventually("a separate approval is required", || {
        c.read(|db| {
            Ok(db
                .prepare("SELECT 1 FROM approvals WHERE state='pending' AND tool='files.write'")?
                .exists([])?)
        })
        .unwrap()
    })
    .await;
    let approvals = c.call("approvals.list", json!({"state":"pending"})).await.unwrap();
    let id = &approvals[0]["id"];
    let answer = json!({"id":id,"approve":true,"seen":testkit::seen(id)});
    if approved {
        desk.k
            .db()
            .write(|tx| {
                tx.execute_batch(
                    "CREATE TRIGGER hold_approval AFTER INSERT ON jobs WHEN NEW.kind='kernel.approved_call'
             BEGIN UPDATE jobs SET run_at=NEW.run_at+60000 WHERE id=NEW.id; END",
                )?;
                Ok(())
            })
            .unwrap();
        assert_eq!(c.call("approvals.answer", answer.clone()).await.unwrap()["state"], "approved");
    }
    choose(&c, Some(&target), "default").await;
    choose(&c, None, "on").await;
    assert_eq!(
        c.call("approvals.get", json!({"id":id})).await.unwrap()["state"],
        if approved { "failed" } else { "withdrawn" }
    );
    if approved {
        desk.k.clock().advance(60_001);
        testkit::eventually("the stale approval job finished", || {
            c.read(|db| {
                Ok(db.prepare(
            "SELECT 1 FROM jobs WHERE kind='kernel.approved_call' AND payload->>'$.id'=? AND state='done'"
        )?.exists([id.as_str().unwrap()])?)
            })
            .unwrap()
        })
        .await;
    } else {
        assert!(c.call("approvals.answer", answer).await.is_err());
    }
    assert!(c.call("files.read", json!({"path":"labels.txt"})).await.is_err());
    desk.k.shutdown().await;
}
