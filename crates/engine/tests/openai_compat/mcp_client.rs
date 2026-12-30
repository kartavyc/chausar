#[path = "callback_retry.rs"]
mod callback_retry;
#[path = "http_tasks.rs"]
mod http_tasks;
#[path = "key_limits.rs"]
mod key_limits;
#[path = "mcp_task_messages.rs"]
mod mcp_task_messages;
#[path = "script_access.rs"]
mod script_access;

use super::*;
use reqwest::RequestBuilder;

fn request(desk: &Desk, key: &str) -> RequestBuilder {
    desk.http
        .post(format!("{}/mcp/client", desk.url))
        .bearer_auth(key)
        .header("accept", "application/json, text/event-stream")
        .header("mcp-protocol-version", "2025-11-25")
}

fn rpc(method: &str, params: Value) -> Value {
    json!({"jsonrpc":"2.0","id":1,"method":method,"params":params})
}

async fn issue(desk: &Desk, member: &str, ws: &str, ids: &[&str]) -> (String, String) {
    let r = desk
        .op(
            &desk.owner,
            "devices.mcp_key_issue",
            json!({
                "name":"Fictional MCP client", "device_id":member, "workspace_id":ws, "bot_ids":ids,
            }),
        )
        .await;
    let cache = r.headers().get("cache-control").cloned();
    let r = good(r).await;
    assert_eq!(cache.as_ref().map(|v| v.as_bytes()), Some(b"no-store".as_slice()));
    (r["ok"]["key"].as_str().unwrap().to_owned(), r["ok"]["id"].as_str().unwrap().to_owned())
}

async fn call_tool(desk: &Desk, key: &str, name: &str, arguments: Value) -> Value {
    good(
        request(desk, key)
            .json(&rpc("tools/call", json!({"name":name,"arguments":arguments})))
            .send()
            .await
            .unwrap(),
    )
    .await
}

async fn submit(desk: &Desk, key: &str, agent: &str, message: &str) -> String {
    let r = call_tool(desk, key, "submit_task", json!({"agent_id":agent,"message":message})).await;
    r["result"]["structuredContent"]["run_id"].as_str().unwrap_or_else(|| panic!("{r}")).to_owned()
}

async fn follow(desk: &Desk, key: &str, run: &str) -> Value {
    call_tool(desk, key, "get_task", json!({"run_id":run})).await["result"].clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_enabled_loopback_endpoint_accepts_mcp_client_keys() {
    let off = Desk::start_clients(Scripted::echo(), false, false).await;
    let ws = testkit::first_workspace(&off.k);
    let active = bot(&off.ctx(&ws), "Offline assistant").await;
    let (_, device) = off.pair(&ws, "member").await;
    let (key, _) = issue(&off, &device, &ws, &[&active]).await;
    let ping = rpc("ping", json!({}));
    assert_eq!(request(&off, &key).json(&ping).send().await.unwrap().status(), StatusCode::NOT_FOUND);
    off.k.shutdown().await;

    let desk = Desk::start_clients(Scripted::echo(), true, true).await;
    let ws = testkit::first_workspace(&desk.k);
    let active = bot(&desk.ctx(&ws), "Local assistant").await;
    let (member, member_id) = desk.pair(&ws, "member").await;
    let (key, key_id) = issue(&desk, &member_id, &ws, &[&active]).await;
    let (model, model_id) = desk.key(&member_id, &ws, &[&active]).await;
    let (paired_owner, _) = desk.pair(&ws, "owner").await;
    for rejected in [&desk.owner, &member, &model, &paired_owner] {
        let r = request(&desk, rejected).json(&ping).send().await.unwrap();
        assert_eq!(r.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(r.headers()["www-authenticate"], "Bearer realm=\"chausar-mcp\"");
    }
    assert_eq!(desk.op(&key, "people.me", json!({})).await.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(desk.rpc(&key).await.1["error"]["code"], "auth_required");
    assert_eq!(desk.list(&key).await.status(), StatusCode::UNAUTHORIZED);
    let runtime = desk.http.post(format!("{}/mcp", desk.url)).bearer_auth(&key).json(&ping);
    assert_eq!(runtime.send().await.unwrap().status(), StatusCode::UNAUTHORIZED);

    for (header, value) in [
        ("forwarded", "for=127.0.0.1"),
        ("x-forwarded-for", "127.0.0.1"),
        ("x-chausar-relay", "local"),
        ("x-chausar-workspace", "ws_other"),
        ("authorization", "Bearer unrelated"),
        ("host", "example.test:4680"),
    ] {
        let r = request(&desk, &key).header(header, value).json(&ping).send().await.unwrap();
        assert_eq!(r.status(), StatusCode::UNAUTHORIZED);
    }
    let browser = request(&desk, &key).header("origin", "http://127.0.0.1:9999").json(&ping);
    assert_eq!(browser.send().await.unwrap().status(), StatusCode::FORBIDDEN);
    let remote =
        Config { mcp_client: true, allow_remote: true, ..Config::local("0.0.0.0:4680".parse().unwrap()) };
    assert!(chausar_server::check_reach(&remote).is_err());

    for unauthorized in [&member, &paired_owner] {
        assert_eq!(
            desk.op(unauthorized, "devices.mcp_keys", json!({})).await.status(),
            StatusCode::FORBIDDEN
        );
    }
    let remote_issue = desk
        .http
        .post(format!("{}/api/op/devices.mcp_key_issue", desk.url))
        .bearer_auth(&desk.owner)
        .header("x-forwarded-for", "127.0.0.1")
        .json(&json!({"name":"Forwarded","device_id":member_id,"workspace_id":ws,"bot_ids":[active]}));
    assert_eq!(remote_issue.send().await.unwrap().status(), StatusCode::FORBIDDEN);

    let keys = good(desk.op(&desk.owner, "devices.mcp_keys", json!({})).await).await;
    assert_eq!(keys["ok"].as_array().unwrap().len(), 1);
    assert_eq!(keys["ok"][0]["id"], key_id);
    assert!(keys["ok"][0].get("key").is_none() && keys["ok"][0].get("token_hash").is_none());
    assert!(!keys.to_string().contains(&key));
    good(desk.op(&desk.owner, "devices.model_key_revoke", json!({"id":key_id})).await).await;
    good(desk.op(&desk.owner, "devices.mcp_key_revoke", json!({"id":model_id})).await).await;
    assert_eq!(desk.list(&model).await.status(), StatusCode::OK);
    let hello = request(&desk, &key).json(&rpc("initialize", json!({"protocolVersion":"2025-06-18"})));
    assert_eq!(good(hello.send().await.unwrap()).await["result"]["protocolVersion"], "2025-06-18");
    let list = request(&desk, &key).json(&rpc("tools/list", json!({})));
    let tools = good(list.send().await.unwrap()).await;
    let names: Vec<_> =
        tools["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["list_agents", "submit_task", "get_task", "send_task_message"]);
    for tool in &tools["result"]["tools"].as_array().unwrap()[1..] {
        let wait = &tool["inputSchema"]["properties"]["wait_seconds"];
        assert_eq!(wait["default"], 0);
        assert_eq!(wait["maximum"], 600);
    }
    assert_eq!(
        tools["result"]["tools"][3]["inputSchema"]["required"],
        json!(["run_id", "message", "revision"])
    );
    let get = desk.http.get(format!("{}/mcp/client", desk.url)).bearer_auth(&key);
    assert_eq!(get.send().await.unwrap().status(), StatusCode::METHOD_NOT_ALLOWED);
    let oversized = request(&desk, &key).json(&rpc("ping", json!({"padding":"x".repeat(1024 * 1024)})));
    assert_eq!(oversized.send().await.unwrap().status(), StatusCode::PAYLOAD_TOO_LARGE);
    desk.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn mcp_clients_submit_text_only_and_can_follow_only_their_own_runs() {
    let brain = Scripted::replying(|turn| {
        if turn.text().contains("Hold synthetic task") {
            return vec![Step::Hang];
        }
        vec![
            call("files.write", json!({"path":"forbidden.txt","text":"Never written"})),
            answer("Synthetic final answer"),
        ]
    });
    let desk = Desk::start_clients(brain.clone(), false, true).await;
    let ws = testkit::first_workspace(&desk.k);
    let c = desk.ctx(&ws);
    let mut agents = Vec::new();
    for autonomy in ["suggest", "prepare", "within_limits", "autonomous"] {
        let id = c
            .call("agents.create", json!({"name":autonomy, "autonomy":autonomy,"network":true}))
            .await
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        agents.push(id);
    }
    let excluded = bot(&c, "Excluded assistant").await;
    let (member, device) = desk.pair(&ws, "member").await;
    let ids: Vec<_> = agents.iter().map(String::as_str).collect();
    let (a, a_id) = issue(&desk, &device, &ws, &ids).await;
    let (b, _) = issue(&desk, &device, &ws, &ids).await;
    let listing = call_tool(&desk, &a, "list_agents", json!({})).await;
    let listed = listing["result"]["structuredContent"]["agents"].as_array().unwrap();
    assert_eq!(listed.len(), agents.len());
    assert!(listed.iter().all(|a| agents.iter().any(|id| a["id"] == id.as_str())));

    let unknown =
        call_tool(&desk, &a, "submit_task", json!({"agent_id":excluded,"message":"Excluded"})).await;
    assert_eq!(unknown["result"]["isError"], true);
    let extra = call_tool(
        &desk,
        &a,
        "submit_task",
        json!({
            "agent_id":agents[0],"message":"No permissions from the client","tools":["files.write"],
        }),
    )
    .await;
    assert_eq!(extra["error"]["code"], -32602);
    let notice = request(&desk, &a).json(&json!({
        "jsonrpc":"2.0","method":"tools/call",
        "params":{"name":"submit_task","arguments":{"agent_id":agents[0],"message":"Never runs"}},
    }));
    assert_eq!(notice.send().await.unwrap().status(), StatusCode::ACCEPTED);
    assert!(brain.seen().is_empty());

    for (i, agent) in agents.iter().enumerate() {
        let run = submit(&desk, &a, agent, &format!("Synthetic task {i}")).await;
        testkit::eventually("MCP task completed", || run_state(&desk, &run).is_some_and(|s| s == "done"))
            .await;
        let task = follow(&desk, &a, &run).await;
        let task = &task["structuredContent"];
        assert!(task["revision"].is_string());
        assert_eq!(
            task,
            &json!({
                "run_id":run,"state":"done","result":"Synthetic final answer",
                "status":"completed","revision":task["revision"],"question":null,
            })
        );
        assert_eq!(follow(&desk, &b, &run).await, follow(&desk, &b, "run_missing").await);
    }
    let b_run = submit(&desk, &b, &agents[0], "Independent synthetic task").await;
    testkit::eventually("independent MCP task completed", || {
        run_state(&desk, &b_run).is_some_and(|s| s == "done")
    })
    .await;
    let conversation: String = desk
        .k
        .db()
        .read(|db| Ok(db.query_row("SELECT conversation_id FROM runs WHERE id=?", [&b_run], |r| r.get(0))?))
        .unwrap();
    let appended = desk.op(&member, "agents.ask", json!({
        "conversation_id":conversation,"agent_id":agents[0],"prompt":"Never appended","background":true,
    })).await;
    assert_eq!(appended.status(), StatusCode::BAD_REQUEST);
    let seen = brain.seen();
    assert_eq!(seen.len(), agents.len() + 1);
    for turn in &seen {
        assert!(turn.text().contains("<outside source=\"model client\">"));
        assert!(turn.history.is_empty());
        assert!(turn.tools.is_empty() && !turn.network && !turn.own_tools && !turn.had_mcp);
        assert_eq!(turn.results.len(), 1);
        assert!(turn.results[0].is_err());
    }

    let a_run = submit(&desk, &a, &agents[0], "Hold synthetic task from A").await;
    let b_pending = submit(&desk, &b, &agents[0], "Hold synthetic task from B").await;
    testkit::eventually("both MCP tasks working", || {
        let seen = brain.seen();
        [&a_run, &b_pending].iter().all(|id| seen.iter().any(|turn| &turn.run_id == *id))
    })
    .await;
    assert!(follow(&desk, &a, &a_run).await["structuredContent"]["result"].is_null());
    good(desk.op(&desk.owner, "devices.mcp_key_revoke", json!({"id":a_id})).await).await;
    assert_eq!(run_state(&desk, &a_run).as_deref(), Some("stopped"));
    assert_eq!(run_state(&desk, &b_pending).as_deref(), Some("working"));
    assert_eq!(
        request(&desk, &a).json(&rpc("ping", json!({}))).send().await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(desk.op(&member, "people.me", json!({})).await.status(), StatusCode::OK);

    c.call(
        "devices.set_agents",
        json!({"id":device,"workspace_id":ws,"agents":{(agents[0].clone()):"view"}}),
    )
    .await
    .unwrap();
    let listed = call_tool(&desk, &b, "list_agents", json!({})).await;
    assert_eq!(listed["result"]["structuredContent"]["agents"], json!([]));
    assert_eq!(run_state(&desk, &b_pending).as_deref(), Some("stopped"));
    assert_eq!(follow(&desk, &b, &b_run).await, follow(&desk, &b, "run_missing").await);
    desk.k.shutdown().await;
}

fn run_state(desk: &Desk, run: &str) -> Option<String> {
    desk.k.db().read(|db| Ok(db.query_row("SELECT state FROM runs WHERE id=?", [run], |r| r.get(0))?)).ok()
}

#[tokio::test(flavor = "multi_thread")]
async fn model_and_mcp_requests_share_the_hour_even_when_keys_change() {
    let desk = Desk::start_clients(Scripted::echo(), true, true).await;
    let ws = testkit::first_workspace(&desk.k);
    let c = desk.ctx(&ws);
    let target = bot(&c, "Fictional editor").await;
    let peer = bot(&c, "Fictional artist").await;
    let (_, device) = desk.pair(&ws, "member").await;
    let (model, _) = desk.key(&device, &ws, &[&target, &peer]).await;
    let (mcp, _) = issue(&desk, &device, &ws, &[&target]).await;
    let used = || {
        desk.k
            .db()
            .read(|db| {
                Ok(db.query_row("SELECT count(*) FROM client_requests WHERE agent_id=?", [&target], |r| {
                    r.get::<_, u32>(0)
                })?)
            })
            .unwrap()
    };
    good(desk.list(&model).await).await;
    let bad = call_tool(&desk, &mcp, "submit_task", json!({"agent_id":target,"message":""})).await;
    assert!(bad["result"]["isError"] == true || bad["error"].is_object());
    assert_eq!(used(), 0);
    for _ in 0..28 {
        desk.k.db().write(|tx| chausar_server::admit_client_request(tx, &target)).unwrap();
    }
    good(desk.ask(&model, &target, "A sample caption", false).await).await;
    let run = submit(&desk, &mcp, &target, "A sample note").await;
    assert_eq!(used(), 30);
    let (rotated, _) = desk.key(&device, &ws, &[&target]).await;
    assert_eq!(
        desk.ask(&rotated, &target, "Another caption", false).await.status(),
        StatusCode::TOO_MANY_REQUESTS
    );
    let refused =
        call_tool(&desk, &mcp, "submit_task", json!({"agent_id":target,"message":"Another note"})).await;
    assert_eq!(refused["result"]["isError"], true);
    assert!(refused["result"]["content"][0]["text"].as_str().unwrap().contains("hourly limit"));
    assert_eq!(follow(&desk, &mcp, &run).await["structuredContent"]["run_id"], run);
    good(desk.ask(&model, &peer, "For the second agent", false).await).await;
    assert_eq!(used(), 30);
    c.call("devices.set_client_request_limit", json!({"per_hour":60,"expected_per_hour":30})).await.unwrap();
    good(desk.ask(&rotated, &target, "Allowed after the change", false).await).await;
    assert_eq!(used(), 31);
    desk.k.shutdown().await;
}

fn run_routine(desk: &Desk, token: &str, ws: &str, input: &Value) -> RequestBuilder {
    desk.http
        .post(format!("{}/api/op/routines.run_now", desk.url))
        .bearer_auth(token)
        .header("x-chausar-workspace", ws)
        .json(input)
}

async fn routine_done(desk: &Desk, run: &Value, agent: &str) {
    testkit::eventually("the routine finished on its agent", || {
        desk.k
            .db()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM routine_log AS log
                 JOIN conversations AS c ON c.routine_run_id=log.run_id
                 JOIN runs AS r ON r.conversation_id=c.id
                 WHERE log.run_id=? AND log.outcome='done' AND r.agent_id=?)",
                    [run.as_str().unwrap(), agent],
                    |r| r.get(0),
                )?)
            })
            .unwrap()
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn local_routine_scripts_share_the_configured_agent_limit() {
    let desk = Desk::start_clients(Scripted::echo(), true, true).await;
    let ws = testkit::first_workspace(&desk.k);
    let c = desk.ctx(&ws);
    let target = bot(&c, "Fictional script editor").await;
    let (_, member) = desk.pair(&ws, "member").await;
    let (viewer, _) = desk.pair(&ws, "viewer").await;
    let (model, _) = desk.key(&member, &ws, &[&target]).await;
    let (mcp, _) = issue(&desk, &member, &ws, &[&target]).await;
    let save = |title: &str, action: Value| json!({"title":title,"paused":true,"schedule":{"every":"3h"},"do":action});
    let routine = c
        .call(
            "routines.save",
            save(
                "Synthetic inventory",
                json!({
                    "agent_id":target, "prompt":"Count the fictional boxes."
                }),
            ),
        )
        .await
        .unwrap();
    let first = json!({"id":routine["id"],"key":"first-script-run"});
    let second = json!({"id":routine["id"],"key":"second-script-run"});
    let history = json!({"id":routine["id"]});
    let script = |input: &Value| run_routine(&desk, &desk.owner, &ws, input);
    let used = |agent: &str| {
        desk.k
            .db()
            .read(|db| {
                Ok(db.query_row("SELECT count(*) FROM client_requests WHERE agent_id=?", [agent], |r| {
                    r.get::<_, u32>(0)
                })?)
            })
            .unwrap()
    };

    for token in [&model, &mcp] {
        assert_eq!(
            run_routine(&desk, token, &ws, &first).send().await.unwrap().status(),
            StatusCode::UNAUTHORIZED
        );
    }
    assert_eq!(
        run_routine(&desk, &viewer, &ws, &first).send().await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        script(&json!({"id":routine["id"],"expected":"stale"})).send().await.unwrap().status(),
        StatusCode::CONFLICT
    );
    assert_eq!(used(&target), 0);
    assert_eq!(c.call("routines.history", history.clone()).await.unwrap(), json!([]));

    c.call("devices.set_client_request_limit", json!({"per_hour":60,"expected_per_hour":30})).await.unwrap();
    for _ in 0..57 {
        desk.k.db().write(|tx| chausar_server::admit_client_request(tx, &target)).unwrap();
    }
    good(desk.ask(&model, &target, "A sample caption", false).await).await;
    submit(&desk, &mcp, &target, "A sample note").await;
    assert_eq!(used(&target), 59);

    let run = good(script(&first).send().await.unwrap()).await["ok"]["id"].clone();
    routine_done(&desk, &run, &target).await;
    assert_eq!(used(&target), 60);
    assert_eq!(good(script(&first).send().await.unwrap()).await["ok"]["id"], run);
    let refused = script(&second).send().await.unwrap();
    assert_eq!(refused.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(refused.json::<Value>().await.unwrap()["error"]["code"], "rate_limited");
    assert_eq!(
        desk.ask(&model, &target, "Over the shared limit", false).await.status(),
        StatusCode::TOO_MANY_REQUESTS
    );
    let entries = c.call("routines.history", history).await.unwrap();
    assert_eq!(entries.as_array().unwrap().len(), 1);
    assert_eq!(entries[0]["run_id"], run);
    assert_eq!(entries[0]["source"], "manual");

    // The default lead has a separate allowance. Desktop's ordinary operation uses its socket.
    let lead_stats = c.call("agents.list", json!({})).await.unwrap();
    let lead = lead_stats.as_array().unwrap().iter().find(|a| a["lead"] == true).unwrap();
    let lead_id = lead["id"].as_str().unwrap();
    let peer = c
        .call("routines.save", save("Synthetic labels", json!({"prompt":"Count the labels."})))
        .await
        .unwrap();
    let peer_run = good(script(&json!({"id":peer["id"]})).send().await.unwrap()).await["ok"]["id"].clone();
    routine_done(&desk, &peer_run, lead_id).await;
    assert_eq!(used(lead_id), 1);
    let (mut socket, hello) = desk.rpc(&desk.owner).await;
    assert!(hello["hello"].is_object());
    socket
        .send(Message::Text(
            json!({"id":1,"op":"routines.run_now","input":{"id":routine["id"]},"workspace":ws})
                .to_string()
                .into(),
        ))
        .await
        .unwrap();
    let desktop_run = rpc_reply(&mut socket).await["ok"]["id"].clone();
    routine_done(&desk, &desktop_run, &target).await;
    assert_eq!(used(&target), 60);

    let half_hour = chausar_kernel::HOUR / 2;
    let scheduled = c
        .call(
            "routines.save",
            json!({
                "title":"Scheduled fictional count", "schedule":{"at":(desk.k.now() + half_hour).to_string()},
                "do":{"agent_id":target,"prompt":"Count the scheduled boxes."}
            }),
        )
        .await
        .unwrap();
    desk.k.clock().advance(half_hour);
    testkit::eventually("a scheduled routine can finish at the script limit", || {
        desk.k.db().read(|db| {
            Ok(db.prepare("SELECT 1 FROM routine_log WHERE routine_id=? AND source='schedule' AND outcome='done'")?
                .exists([scheduled["id"].as_str().unwrap()])?)
        }).unwrap()
    }).await;
    assert_eq!(used(&target), 60);

    desk.k.clock().advance(half_hour - 1);
    assert_eq!(script(&second).send().await.unwrap().status(), StatusCode::TOO_MANY_REQUESTS);
    desk.k.clock().advance(1);
    let new_run = good(script(&second).send().await.unwrap()).await["ok"]["id"].clone();
    assert_ne!(run, new_run);
    routine_done(&desk, &new_run, &target).await;
    assert_eq!(used(&target), 1);
    desk.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_local_routine_script_still_needs_the_agents_tool_approval() {
    let brain = Scripted::new([
        call("files.write", json!({"path":"fictional-label.txt","text":"Sample label"})),
        answer("Finished the test prompt."),
    ]);
    let desk = Desk::start_clients(brain, false, false).await;
    let ws = testkit::first_workspace(&desk.k);
    let c = desk.ctx(&ws);
    let target = bot(&c, "Fictional label editor").await;
    c.call(
        "permissions.save",
        json!({"policy":{"title":"Review sample labels","rule":"ask",
        "scope":{"tools":["files.write"],"agent_ids":[target]}}}),
    )
    .await
    .unwrap();
    let routine = c
        .call(
            "routines.save",
            json!({
                "title":"Review a label", "schedule":{"every":"3h"}, "paused":true,
                "do":{"agent_id":target,"prompt":"Draft a sample label."}
            }),
        )
        .await
        .unwrap();
    let start = run_routine(&desk, &desk.owner, &ws, &json!({"id":routine["id"]}));
    good(start.send().await.unwrap()).await;
    testkit::eventually("the script's routine asks for approval", || {
        desk.k
            .db()
            .read(|db| {
                Ok(db
                    .prepare("SELECT 1 FROM approvals WHERE state='pending' AND tool='files.write'")?
                    .exists([])?)
            })
            .unwrap()
    })
    .await;
    let pending = c.call("approvals.list", json!({"state":"pending"})).await.unwrap();
    assert_eq!(pending[0]["tool"], "files.write");
    let id = &pending[0]["id"];
    c.call("approvals.answer", json!({"id":id,"approve":false})).await.unwrap();
    assert_eq!(c.call("approvals.get", json!({"id":id})).await.unwrap()["state"], "declined");
    desk.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn standard_mcp_client_discovers_starts_and_follows_until_its_key_is_revoked() {
    // Exercise the production rmcp client, including its initialize handshake and
    // initialized notification, against the actual loopback HTTP endpoint.
    let brain = Scripted::replying(|turn| {
        if turn.text().contains("Hold the fictional task") {
            vec![Step::Hang]
        } else {
            vec![answer("Fictional task complete")]
        }
    });
    let desk = Desk::start_clients(brain.clone(), false, true).await;
    let ws = testkit::first_workspace(&desk.k);
    let owner = desk.ctx(&ws);
    let agent = bot(&owner, "Fictional protocol agent").await;
    let (_, device) = desk.pair(&ws, "member").await;
    let (key, key_id) = issue(&desk, &device, &ws, &[&agent]).await;
    // Give the external client its own home. The serving engine's owner
    // cannot read a member's private run, even through a tool result.
    let peer = testkit::kernel(vec![Box::new(chausar_connect::Connect::with(vec![]))]).await;
    let client = testkit::owner(&peer);
    let server = client
        .call(
            "mcp.add",
            json!({
                "name":"Task peer",
                "transport":{"kind":"http","url":format!("{}/mcp/client", desk.url),
                    "headers":{"Authorization":format!("Bearer {key}")}}
            }),
        )
        .await
        .unwrap();
    let id = &server["id"];
    let connected = client.call("mcp.test", json!({"id":id})).await.unwrap();
    assert_eq!(connected["state"], "ready");
    let names: Vec<_> =
        connected["tools"].as_array().unwrap().iter().map(|tool| tool["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["list_agents", "submit_task", "get_task", "send_task_message"]);
    for (tool, effect) in
        [("list_agents", "read"), ("submit_task", "act"), ("get_task", "read"), ("send_task_message", "act")]
    {
        client.call("mcp.classify", json!({"id":id,"tool":tool,"effect":effect})).await.unwrap();
    }
    let listed = client.call("mcp.task_peer.list_agents", json!({})).await.unwrap();
    assert_eq!(listed["structured"]["agents"][0]["id"], agent);
    let started = client
        .call(
            "mcp.task_peer.submit_task",
            json!({
                "agent_id":agent,"message":"Complete the fictional task","wait_seconds":8
            }),
        )
        .await
        .unwrap();
    let run = started["structured"]["run_id"].as_str().unwrap().to_owned();
    assert_eq!(started["structured"]["status"], "completed");
    assert_eq!(
        owner.call("runs.get", json!({"id":run})).await.unwrap_err().code,
        chausar_kernel::Code::NotFound
    );
    let followed = client.call("mcp.task_peer.get_task", json!({"run_id":run})).await.unwrap();
    assert_eq!(followed["structured"]["state"], "done");
    assert_eq!(followed["structured"]["result"], "Fictional task complete");

    let pending = client
        .call(
            "mcp.task_peer.send_task_message",
            json!({
                "run_id":run,"revision":followed["structured"]["revision"],
                "message":"Hold the fictional task","wait_seconds":0
            }),
        )
        .await
        .unwrap();
    let pending_run = pending["structured"]["run_id"].as_str().unwrap().to_owned();
    assert_ne!(pending_run, run);
    testkit::eventually("protocol client task is working", || {
        brain.seen().iter().any(|turn| turn.run_id == pending_run)
    })
    .await;
    let working = client.call("mcp.task_peer.get_task", json!({"run_id":pending_run})).await.unwrap();
    assert_eq!(working["structured"]["state"], "working");
    assert!(working["structured"]["result"].is_null());
    good(desk.op(&desk.owner, "devices.mcp_key_revoke", json!({"id":key_id})).await).await;
    assert_eq!(run_state(&desk, &pending_run).as_deref(), Some("stopped"));
    assert_eq!(
        request(&desk, &key).json(&rpc("ping", json!({}))).send().await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );
    assert!(client.call("mcp.task_peer.get_task", json!({"run_id":pending_run})).await.is_err());
    peer.shutdown().await;
    desk.k.shutdown().await;
}
