//! Task revisions and access are shared with the public HTTP task interface.
use super::*;
use chausar_server::devices::Sessions;

#[tokio::test(flavor = "multi_thread")]
async fn answer_only_the_reviewed_question_then_follow_up_once_without_inheriting_tools() {
    let brain = Scripted::new([
        call("messages.ask", json!({"question":"Which sample?","options":["Blue","Red"]})),
        answer("Waiting for a sample."),
    ]);
    brain.then([answer("Blue sample selected.")]).then([answer("Sample described.")]);
    let desk = Desk::start_clients(brain.clone(), false, true).await;
    let ws = testkit::first_workspace(&desk.k);
    let agent = bot(&desk.ctx(&ws), "Fictional guide").await;
    let (_, device) = desk.pair(&ws, "member").await;
    let (key, _) = issue(&desk, &device, &ws, &[&agent]).await;
    let (peer, _) = issue(&desk, &device, &ws, &[&agent]).await;
    let start = call_tool(
        &desk,
        &key,
        "submit_task",
        json!({
            "agent_id":agent,"message":"Private initial request","allow_questions":true,"wait_seconds":8
        }),
    )
    .await;
    let task = &start["result"]["structuredContent"];
    assert_eq!(task["status"], "needs_input");
    assert_eq!(task["question"], "Which sample?");
    assert_eq!(task["options"], json!(["Blue", "Red"]));
    assert!(task["result"].is_null() && !start.to_string().contains("qst_"));
    let run = task["run_id"].as_str().unwrap();
    testkit::eventually("question waiting", || run_state(&desk, run).as_deref() == Some("waiting")).await;
    let public = good(
        desk.http.get(format!("{}/api/v1/tasks/{run}", desk.url)).bearer_auth(&key).send().await.unwrap(),
    )
    .await;
    assert_eq!(task["revision"], public["revision"]);
    let reply = json!({"run_id":run,"message":"Blue","revision":public["revision"],"wait_seconds":8});
    let send = async |token: &str, body| call_tool(&desk, token, "send_task_message", body).await;
    let denied = send(&peer, reply.clone()).await;
    assert_eq!(denied["result"]["isError"], true);
    let mut missing = reply.clone();
    missing["run_id"] = json!("run_missing");
    assert_eq!(denied, send(&peer, missing).await);
    for field in ["question_id", "allow_questions", "agent_id", "tools", "callback_url"] {
        let mut forged = reply.clone();
        forged[field] = json!("forbidden");
        assert_eq!(send(&key, forged).await["error"]["code"], -32602);
    }
    let done = send(&key, reply.clone()).await;
    let done = &done["result"]["structuredContent"];
    assert_eq!(done["run_id"], run);
    assert_eq!(done["result"], "Blue sample selected.");
    assert_eq!(send(&key, reply).await["result"]["isError"], true);

    let follow_up =
        json!({"run_id":run,"message":"Describe it","revision":done["revision"],"wait_seconds":8});
    let child = send(&key, follow_up.clone()).await;
    let child = &child["result"]["structuredContent"];
    assert_ne!(child["run_id"], run);
    assert_eq!(child["result"], "Sample described.");
    assert_eq!(send(&key, follow_up.clone()).await["result"]["structuredContent"], *child);
    let mut changed = follow_up;
    changed["message"] = json!("Change it");
    assert_eq!(send(&key, changed).await["result"]["isError"], true);
    let seen = brain.seen();
    assert_eq!(seen.len(), 3);
    assert_eq!(seen[0].tools, ["messages.ask"]);
    assert!(seen[2].tools.is_empty() && seen[2].history.is_empty());
    assert!(!seen[2].network && !seen[2].own_tools && !seen[2].had_mcp);
    assert!(seen[2].text().contains("Blue sample selected.") && seen[2].text().contains("Describe it"));
    assert!(!seen[2].text().contains("Private initial request"));
    desk.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn waits_are_bounded_before_submission_and_revocation_interrupts_an_active_wait() {
    let brain = Scripted::replying(|_| vec![say("Private partial text"), Step::Hang]);
    let desk = Desk::start_clients(brain.clone(), false, true).await;
    let ws = testkit::first_workspace(&desk.k);
    let agent = bot(&desk.ctx(&ws), "Fictional editor").await;
    let (_, device) = desk.pair(&ws, "member").await;
    let (key, id) = issue(&desk, &device, &ws, &[&agent]).await;
    let start = |seconds: Value| {
        call_tool(
            &desk,
            &key,
            "submit_task",
            json!({"agent_id":agent,"message":"Hold the task","wait_seconds":seconds}),
        )
    };
    for invalid in [json!(-1), json!(601), json!(0.5), json!("1"), Value::Null] {
        assert_eq!(start(invalid).await["error"]["code"], -32602);
    }
    let sessions = desk.k.ext::<Sessions>().unwrap();
    let occupied: Vec<_> = (0..20).map(|_| sessions.open(&id).0).collect();
    assert_eq!(start(json!(1)).await["result"]["isError"], true);
    for slot in occupied {
        sessions.close(&id, slot);
    }
    assert!(brain.seen().is_empty());

    let before = tokio::time::Instant::now();
    let task = start(json!(1)).await;
    assert!(before.elapsed() >= Duration::from_secs(1));
    assert_eq!(task["result"]["structuredContent"]["status"], "working");
    assert!(!task.to_string().contains("Private partial text"));
    let run = task["result"]["structuredContent"]["run_id"].as_str().unwrap();
    let pending = call_tool(&desk, &key, "get_task", json!({"run_id":run,"wait_seconds":600}));
    let stop = async {
        testkit::eventually("client waiting before stop", || sessions.count(&id) == 1).await;
        let actor = Actor::Person { device_id: device.clone(), role: chausar_kernel::Role::Member };
        desk.k.ctx(actor, Some(&ws)).call("runs.stop", json!({"id":run})).await.unwrap();
    };
    let (cancelled, ()) = tokio::join!(pending, stop);
    let cancelled = &cancelled["result"]["structuredContent"];
    assert_eq!(cancelled["status"], "cancelled");
    assert_eq!(cancelled["state"], "stopped");
    assert!(cancelled["result"].is_null());

    let run = submit(&desk, &key, &agent, "Hold another task").await;
    let wait = request(&desk, &key)
        .json(&rpc(
            "tools/call",
            json!({
                "name":"get_task","arguments":{"run_id":run,"wait_seconds":600}
            }),
        ))
        .send();
    let revoke = async {
        testkit::eventually("client waiting", || sessions.count(&id) == 1).await;
        good(desk.op(&desk.owner, "devices.mcp_key_revoke", json!({"id":id})).await).await;
    };
    let (response, ()) = tokio::join!(wait, revoke);
    let response = response.unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert!(!response.text().await.unwrap().contains("Private partial text"));
    assert_eq!(run_state(&desk, &run).as_deref(), Some("stopped"));
    assert_eq!(sessions.count(&id), 0);
    desk.k.shutdown().await;
}
