//! Disposable engines, synthetic providers and the opt-in loopback listener.
use super::*;
use chausar_providers::{
    ProviderHub,
    models::{Api, Kind},
};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

fn events(desk: &Desk, key: &str, id: &str) -> RequestBuilder {
    desk.http.get(format!("{}/api/v1/tasks/{id}/events", desk.url)).bearer_auth(key)
}

async fn read(desk: &Desk, key: &str, id: &str) -> Value {
    good(desk.http.get(format!("{}/api/v1/tasks/{id}", desk.url)).bearer_auth(key).send().await.unwrap())
        .await
}

async fn post(desk: &Desk, key: &str, id: &str, body: &Value) -> Response {
    desk.http
        .post(format!("{}/api/v1/tasks/{id}/messages", desk.url))
        .bearer_auth(key)
        .json(body)
        .send()
        .await
        .unwrap()
}

fn tasks(text: &str) -> Vec<Value> {
    text.split("\n\n")
        .filter_map(|frame| {
            let data = frame.lines().find_map(|line| line.strip_prefix("data: "))?;
            assert!(frame.contains("event: task"), "{frame}");
            Some(serde_json::from_str(data).unwrap())
        })
        .collect()
}

async fn created(response: Response) -> Value {
    assert_eq!(response.status(), StatusCode::CREATED);
    response.json().await.unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn completed_task_has_one_new_scoped_turn_even_after_simultaneous_delivery() {
    let brain = Scripted::new([answer("Which fictional colour?")]);
    brain.then([answer("A blue sample.")]);
    let desk = Desk::start_clients(brain.clone(), false, true).await;
    let ws = testkit::first_workspace(&desk.k);
    let agent = bot(&desk.ctx(&ws), "Fictional designer").await;
    let (_, device) = desk.pair(&ws, "member").await;
    let (key, _) = issue(&desk, &device, &ws, &[&agent]).await;
    let id = submit(&desk, &key, &agent, "Private initial request").await;
    let response = events(&desk, &key, &id).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["cache-control"], "no-store");
    assert!(response.headers()["content-type"].to_str().unwrap().starts_with("text/event-stream"));
    let frames = tasks(&response.text().await.unwrap());
    let task = frames.last().unwrap();
    assert_eq!(task["status"], "completed");
    assert_eq!(task["id"], id);
    assert_eq!(task["output"], "Which fictional colour?");
    assert_eq!(&read(&desk, &key, &id).await, task);
    assert_eq!(
        tasks(&events(&desk, &key, &id).send().await.unwrap().text().await.unwrap()),
        vec![task.clone()]
    );
    assert!(!task.to_string().contains("Private initial request"));
    let body = json!({"input":"Use blue","revision":task["revision"]});
    let stale = json!({"input":"Use blue","revision":"old"});
    assert_eq!(post(&desk, &key, &id, &stale).await.status(), StatusCode::CONFLICT);
    let send = || post(&desk, &key, &id, &body);
    let (a, b) = tokio::join!(send(), send());
    let next = created(a).await;
    let child = next["id"].as_str().unwrap();
    assert_ne!(child, id);
    assert_eq!(created(b).await["id"], child);
    assert_eq!(created(send().await).await["id"], child);
    assert_eq!(
        post(&desk, &key, &id, &json!({"input":"Red","revision":task["revision"]})).await.status(),
        StatusCode::CONFLICT
    );
    assert_eq!(post(&desk, &key, child, &body).await.status(), StatusCode::CONFLICT);
    let end = tasks(&events(&desk, &key, child).send().await.unwrap().text().await.unwrap());
    assert_eq!(end.last().unwrap()["output"], "A blue sample.");
    let seen = brain.seen();
    assert_eq!(seen.len(), 2);
    assert!(seen[1].history.is_empty() && seen[1].tools.is_empty() && !seen[1].network);
    assert!(seen[1].text().contains("Which fictional colour?"));
    assert!(seen[1].text().contains("Use blue"));
    assert!(!seen[1].text().contains("Private initial request"));
    assert_eq!(
        desk.k
            .db()
            .read(|db| Ok(db.query_row(
                "SELECT count(*) FROM client_requests WHERE agent_id=?",
                [&agent],
                |r| r.get::<_, u32>(0)
            )?))
            .unwrap(),
        2
    );
    desk.k.shutdown().await;
}

async fn create_task(desk: &Desk, key: &str, body: Value) -> String {
    let response = desk
        .http
        .post(format!("{}/api/v1/tasks", desk.url))
        .bearer_auth(key)
        .json(&body)
        .send()
        .await
        .unwrap();
    created(response).await["id"].as_str().unwrap().to_owned()
}

// Hold each model response until the client has observed the preceding task event.
async fn model_request(listener: &TcpListener) -> (TcpStream, Value) {
    tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            let mut io = BufReader::new(listener.accept().await.unwrap().0);
            let mut line = String::new();
            io.read_line(&mut line).await.unwrap();
            let models = line.starts_with("GET /models ");
            assert!(models || line.starts_with("POST /chat/completions "), "{line}");
            let mut length = 0;
            loop {
                line.clear();
                assert!(io.read_line(&mut line).await.unwrap() > 0);
                if line == "\r\n" {
                    break;
                }
                let (name, value) = line.split_once(':').unwrap();
                if name.eq_ignore_ascii_case("content-length") {
                    length = value.trim().parse().unwrap();
                }
            }
            if models {
                io.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{\"data\":[{\"id\":\"sample\"}]}").await.unwrap();
                continue;
            }
            let mut body = vec![0; length];
            io.read_exact(&mut body).await.unwrap();
            return (io.into_inner(), serde_json::from_slice(&body).unwrap());
        }
    }).await.unwrap()
}

async fn model_reply(mut socket: TcpStream, delta: Value, finish: &str) {
    let chunk = json!({"model":"sample","choices":[{"index":0,"delta":delta,"finish_reason":finish}]});
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {chunk}\n\ndata: [DONE]\n\n"
    );
    socket.write_all(response.as_bytes()).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn interactive_task_streams_a_tool_question_and_finishes_with_the_scoped_answer() {
    let desk = Desk::start_clients(Scripted::new([]), false, true).await;
    let ws = testkit::first_workspace(&desk.k);
    let agent = bot(&desk.ctx(&ws), "Fictional guide").await;
    let (_, device) = desk.pair(&ws, "member").await;
    let (key, key_id) = issue(&desk, &device, &ws, &[&agent]).await;
    let (sibling, _) = issue(&desk, &device, &ws, &[&agent]).await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let runtime = chausar_providers::testkit::PROVIDER;
    let provider = Api::new(runtime, "Fixture", Kind::Compatible, &url, Arc::new(|| Ok(None))).unwrap();
    desk.k.ext::<ProviderHub>().unwrap().add(runtime, "Fixture", Arc::new(provider));

    let id =
        create_task(&desk, &key, json!({"bot":agent,"input":"Pick a sample","allow_questions":true})).await;
    let mut stream = events(&desk, &key, &id).send().await.unwrap();
    let working = tasks(&next_text(&mut stream, "\n\n").await).pop().unwrap();
    assert_eq!(working["status"], "working");
    let reply = |task: &Value| json!({"input":"Blue","revision":task["revision"]});
    assert_eq!(post(&desk, &key, &id, &reply(&working)).await.status(), StatusCode::CONFLICT);

    let (socket, request) = model_request(&listener).await;
    assert_eq!(request["tools"].as_array().unwrap().len(), 1);
    let tool = &request["tools"][0]["function"];
    assert_eq!(tool["name"], "messages__ask");
    let fields = tool["parameters"]["properties"].as_object().unwrap();
    assert_eq!(fields.len(), 3);
    assert!(["question", "options", "multiple"].iter().all(|name| fields.contains_key(*name)));
    let args = json!({"question":"Which sample?","options":["Blue","Red"]});
    model_reply(
        socket,
        json!({"tool_calls":[{"index":0,"id":"choice","type":"function",
        "function":{"name":tool["name"],"arguments":args.to_string()}}]}),
        "tool_calls",
    )
    .await;
    let task = tasks(&stream.text().await.unwrap()).pop().unwrap();
    assert_eq!(task["id"], id);
    assert_eq!(task["status"], "needs_input");
    assert_eq!(task["question"], "Which sample?");
    assert_eq!(task["options"], json!(["Blue", "Red"]));
    assert_eq!(task["multiple"], false);
    assert!(!task.to_string().contains("qst_"));
    let (socket, request) = model_request(&listener).await;
    let result = request["messages"].as_array().unwrap().last().unwrap();
    assert_eq!(result["role"], "tool");
    assert_eq!(result["tool_call_id"], "choice");
    assert!(!result["content"].as_str().unwrap().contains("error"));
    model_reply(socket, json!({"content":"Waiting for your choice."}), "stop").await;
    testkit::eventually("waiting for the client", || run_state(&desk, &id).as_deref() == Some("waiting"))
        .await;
    assert_eq!(read(&desk, &key, &id).await["revision"], task["revision"]);
    let body = reply(&task);
    assert_eq!(events(&desk, &sibling, &id).send().await.unwrap().status(), StatusCode::NOT_FOUND);
    assert_eq!(post(&desk, &sibling, &id, &body).await.status(), StatusCode::NOT_FOUND);
    let mut forged = body.clone();
    forged["question_id"] = json!("qst_forged");
    assert!(post(&desk, &key, &id, &forged).await.status().is_client_error());
    let resumed = created(post(&desk, &key, &id, &body).await).await;
    assert_eq!(resumed["id"], id);
    assert!(resumed["question"].is_null());
    assert_eq!(post(&desk, &key, &id, &body).await.status(), StatusCode::CONFLICT);
    let stream = events(&desk, &key, &id).send().await.unwrap();
    let (socket, request) = model_request(&listener).await;
    let news = request["messages"].as_array().unwrap().last().unwrap();
    assert_eq!(news["role"], "user");
    assert!(
        news["content"]
            .as_str()
            .unwrap()
            .contains("<outside source=\"a person at a paired device\">\nBlue\n</outside>")
    );
    model_reply(socket, json!({"content":"The blue sample."}), "stop").await;
    let done = tasks(&stream.text().await.unwrap()).pop().unwrap();
    assert_eq!(done["id"], id);
    assert_eq!(done["status"], "completed");
    assert_eq!(done["output"], "The blue sample.");
    assert_eq!(read(&desk, &key, &id).await, done);
    let part: Value = desk
        .k
        .db()
        .read(|db| {
            Ok(db.query_row(
                "SELECT p.body FROM message_parts p JOIN messages m ON m.id=p.message_id
             WHERE m.run_id=? AND p.item GLOB 'qst_*'",
                [&id],
                |r| chausar_kernel::json_col(r, "body"),
            )?)
        })
        .unwrap();
    assert_eq!(part["answer"], "Blue");
    assert_eq!(part["answered_by"], json!({"kind":"person","device_id":device}));

    // A follow-up starts a separate task and cannot inherit the opt-in.
    let follow_up = json!({"input":"Describe it","revision":done["revision"]});
    let child = created(post(&desk, &key, &id, &follow_up).await).await;
    let child = child["id"].as_str().unwrap();
    assert_ne!(child, id);
    let (socket, request) = model_request(&listener).await;
    assert!(request.get("tools").is_none());
    good(desk.op(&desk.owner, "devices.mcp_key_revoke", json!({"id":key_id})).await).await;
    drop(socket);
    assert_eq!(run_state(&desk, child).as_deref(), Some("stopped"));
    assert_eq!(events(&desk, &key, &id).send().await.unwrap().status(), StatusCode::UNAUTHORIZED);
    assert_eq!(post(&desk, &key, &id, &follow_up).await.status(), StatusCode::UNAUTHORIZED);
    desk.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_reviewed_open_question_is_answered_in_place() {
    let brain = Scripted::replying(|_| {
        vec![
            call("files.write", json!({"path":"forbidden.txt","text":"Never written"})),
            call("messages.ask", json!({"question":"Attach a sample","file_name":"sample.txt"})),
            call("messages.ask", json!({"question":"Private sample","sensitive":true})),
            call("messages.ask", json!({"question":"What is your password?"})),
            call("messages.ask", json!({"question":"Which sample?"})),
            answer("Finished this turn."),
        ]
    });
    let desk = Desk::start_clients(brain.clone(), false, true).await;
    let ws = testkit::first_workspace(&desk.k);
    let agent = bot(&desk.ctx(&ws), "Fictional guide").await;
    let (_, device) = desk.pair(&ws, "member").await;
    let (key, key_id) = issue(&desk, &device, &ws, &[&agent]).await;
    let plain = create_task(&desk, &key, json!({"bot":agent,"input":"Default task"})).await;
    let last = |id: &str| events(&desk, &key, id).send();
    let task = tasks(&last(&plain).await.unwrap().text().await.unwrap()).pop().unwrap();
    assert_eq!(task["status"], "completed");
    let first = brain.last().unwrap();
    assert_eq!(first.results.len(), 5);
    assert!(first.tools.is_empty() && first.results.iter().all(Result::is_err));

    let start = || create_task(&desk, &key, json!({"bot":agent,"input":"Choose","allow_questions":true}));
    let id = start().await;
    let task = tasks(&last(&id).await.unwrap().text().await.unwrap()).pop().unwrap();
    assert_eq!(task["question"], "Which sample?");
    testkit::eventually("first question waiting", || run_state(&desk, &id).as_deref() == Some("waiting"))
        .await;
    let second = start().await;
    let other = tasks(&last(&second).await.unwrap().text().await.unwrap()).pop().unwrap();
    assert_eq!(other["question"], task["question"]);
    let body = json!({"input":"Blue","revision":task["revision"]});
    assert_eq!(post(&desk, &key, &second, &body).await.status(), StatusCode::CONFLICT);
    let resumed = created(post(&desk, &key, &id, &body).await).await;
    assert_eq!(resumed["id"], id);
    let fresh = tasks(&last(&id).await.unwrap().text().await.unwrap()).pop().unwrap();
    assert_eq!(fresh["question"], task["question"]);
    assert_ne!(fresh["revision"], task["revision"]);
    assert_eq!(post(&desk, &key, &id, &body).await.status(), StatusCode::CONFLICT);
    testkit::eventually("both questions waiting", || {
        [&id, &second].iter().all(|run| run_state(&desk, run).as_deref() == Some("waiting"))
    })
    .await;
    good(desk.op(&desk.owner, "devices.mcp_key_revoke", json!({"id":key_id})).await).await;
    assert_eq!(last(&id).await.unwrap().status(), StatusCode::UNAUTHORIZED);
    let answer = json!({"input":"Red","revision":fresh["revision"]});
    assert_eq!(post(&desk, &key, &id, &answer).await.status(), StatusCode::UNAUTHORIZED);
    for run in [&id, &second] {
        assert_eq!(run_state(&desk, run).as_deref(), Some("stopped"));
    }
    let seen = brain.seen();
    assert_eq!(seen.len(), 4);
    for turn in &seen[1..] {
        assert_eq!(turn.tools, ["messages.ask"]);
        assert!(!turn.network && !turn.own_tools && !turn.had_mcp);
        assert_eq!(turn.results.len(), 5);
        assert!(turn.results[..4].iter().all(Result::is_err));
        assert!(turn.results[4].is_ok());
    }
    desk.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn task_stream_and_reply_require_the_original_local_grant() {
    let desk = Desk::start_clients(Scripted::replying(|_| vec![Step::Hang]), true, true).await;
    let ws = testkit::first_workspace(&desk.k);
    let c = desk.ctx(&ws);
    let other = c.call("workspaces.create", json!({"name":"Second room","kind":"business"})).await.unwrap();
    let other = other["id"].as_str().unwrap();
    let agent = bot(&c, "Fictional clerk").await;
    let foreign = bot(&desk.ctx(other), "Fictional peer").await;
    let (member, device) = desk.pair(&ws, "member").await;
    let (_, peer) = desk.pair(&ws, "member").await;
    // Issue two independent workspace grants to the same device before revoking just one.
    c.call("devices.set_workspaces", json!({"id":device,"workspaces":[ws,other]})).await.unwrap();
    let (key, key_id) = issue(&desk, &device, &ws, &[&agent]).await;
    let (sibling, _) = issue(&desk, &device, &ws, &[&agent]).await;
    let (another, _) = issue(&desk, &peer, &ws, &[&agent]).await;
    let (other_key, _) = issue(&desk, &device, other, &[&foreign]).await;
    let (model, _) = desk.key(&device, &ws, &[&agent]).await;
    let id = submit(&desk, &key, &agent, "Confidential sample").await;
    let task = read(&desk, &key, &id).await;
    let body = json!({"input":"Never accepted","revision":task["revision"]});
    let chat =
        c.call("conversations.create", json!({"title":"Regular chat","agent_ids":[agent]})).await.unwrap();
    let ordinary = c
        .call(
            "messages.send",
            json!({"conversation_id":chat["id"],"text":"Private owner request","to":[agent]}),
        )
        .await
        .unwrap();
    let run = ordinary["run_id"].as_str().unwrap();
    assert_eq!(events(&desk, &key, run).send().await.unwrap().status(), StatusCode::NOT_FOUND);
    assert_eq!(post(&desk, &key, run, &body).await.status(), StatusCode::NOT_FOUND);
    for token in [&member, &model, &desk.owner] {
        assert_eq!(events(&desk, token, &id).send().await.unwrap().status(), StatusCode::UNAUTHORIZED);
        assert_eq!(post(&desk, token, &id, &body).await.status(), StatusCode::UNAUTHORIZED);
    }
    for token in [&sibling, &another, &other_key] {
        assert_eq!(events(&desk, token, &id).send().await.unwrap().status(), StatusCode::NOT_FOUND);
        assert_eq!(post(&desk, token, &id, &body).await.status(), StatusCode::NOT_FOUND);
    }
    for (name, value) in [
        ("x-forwarded-for", "127.0.0.1"),
        ("x-chausar-relay", "local"),
        ("origin", "http://127.0.0.1:9999"),
        ("x-chausar-workspace", other),
    ] {
        assert!(
            events(&desk, &key, &id).header(name, value).send().await.unwrap().status().is_client_error()
        );
    }
    let mut stream = events(&desk, &key, &id).send().await.unwrap();
    assert_eq!(stream.status(), StatusCode::OK);
    next_text(&mut stream, "\n\n").await;
    good(desk.op(&desk.owner, "devices.mcp_key_revoke", json!({"id":key_id})).await).await;
    let tail = stream.text().await.unwrap();
    assert!(tail.contains("event: error"));
    assert!(!tail.contains("Confidential sample"));
    assert_eq!(events(&desk, &key, &id).send().await.unwrap().status(), StatusCode::UNAUTHORIZED);
    assert_eq!(post(&desk, &key, &id, &body).await.status(), StatusCode::UNAUTHORIZED);
    let restricted = submit(&desk, &another, &agent, "Restricted sample").await;
    c.call("devices.set_agents", json!({"id":peer,"workspace_id":ws,"agents":{(agent.clone()):"view"}}))
        .await
        .unwrap();
    assert_eq!(events(&desk, &another, &restricted).send().await.unwrap().status(), StatusCode::NOT_FOUND);
    assert_eq!(post(&desk, &another, &restricted, &body).await.status(), StatusCode::NOT_FOUND);
    let second = submit(&desk, &sibling, &agent, "Second sample").await;
    c.call("devices.set_workspaces", json!({"id":device,"workspaces":[other]})).await.unwrap();
    c.call("devices.set_workspaces", json!({"id":device,"workspaces":[ws]})).await.unwrap();
    assert_eq!(events(&desk, &sibling, &second).send().await.unwrap().status(), StatusCode::UNAUTHORIZED);
    desk.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn task_callbacks_require_separate_owner_and_client_opt_in_before_work_starts() {
    let brain = Scripted::new([answer("Only the ordinary request ran.")]);
    let desk = Desk::start_clients(brain.clone(), false, true).await;
    let ws = testkit::first_workspace(&desk.k);
    let owner = desk.ctx(&ws);
    let agent = bot(&owner, "Fictional guide").await;
    let (member, device) = desk.pair(&ws, "member").await;
    let (key, id) = issue(&desk, &device, &ws, &[&agent]).await;
    let (sibling, _) = issue(&desk, &device, &ws, &[&agent]).await;
    let url = "https://receiver.invalid/fixture";
    let create = |token: &str| desk.http.post(format!("{}/api/v1/tasks", desk.url)).bearer_auth(token);
    let task = |address: &str| json!({"bot":agent, "input":"Never started", "callback_url":address});
    let enable = json!({"key_id":id,"callback_url":url});
    assert_eq!(create(&member).json(&task(url)).send().await.unwrap().status(), StatusCode::UNAUTHORIZED);
    assert_eq!(create(&key).json(&task(url)).send().await.unwrap().status(), StatusCode::NOT_FOUND);
    owner.call("devices.mcp_callback_enable", enable).await.unwrap();
    // Every case fails before DNS resolution, including a second key for the same member.
    for (token, address, expected) in [
        (&sibling, url, StatusCode::NOT_FOUND),
        (&key, "https://receiver.invalid/other", StatusCode::NOT_FOUND),
        (&key, "https://127.0.0.1", StatusCode::BAD_REQUEST),
        (&key, "https://receiver.invalid:8443/fixture", StatusCode::BAD_REQUEST),
    ] {
        let r = create(token).json(&task(address)).send().await.unwrap();
        assert_eq!(r.status(), expected);
        assert!(!r.text().await.unwrap().contains(address));
    }
    assert!(brain.seen().is_empty());
    let r = create(&key).json(&json!({"bot":agent,"input":"Ordinary task"})).send().await.unwrap();
    assert_eq!(r.headers()["cache-control"], "no-store");
    let plain = created(r).await;
    assert!(plain.get("callback_secret").is_none());
    let run = plain["id"].as_str().unwrap();
    let frames = tasks(&events(&desk, &key, run).send().await.unwrap().text().await.unwrap());
    assert_eq!(frames.last().unwrap()["output"], "Only the ordinary request ran.");
    assert_eq!(brain.seen().len(), 1);
    assert!(
        !owner
            .read(|db| Ok(db
                .prepare("SELECT 1 FROM runs WHERE id=? AND key GLOB '*:callback:*'")?
                .exists([run])?))
            .unwrap()
    );
    owner.call("devices.mcp_callback_disable", json!({"key_id":id})).await.unwrap();
    assert_eq!(create(&key).json(&task(url)).send().await.unwrap().status(), StatusCode::NOT_FOUND);
    desk.k.shutdown().await;
}
