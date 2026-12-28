//! Disposable engines and scripted text-only turns on the opt-in loopback listener.
use super::*;
use chausar_agents::{
    message::{self, NewMessage},
    run::{
        self,
        waits::{self, WaitKind},
    },
    types::{Part, Sender},
};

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

// Model clients cannot invoke tools. Seed the same card and owner wait that messages.ask
// writes, without granting a provider permission to call it or any other tool.
fn ask(desk: &Desk, id: &str, text: &str) -> String {
    let q = chausar_kernel::new_id("qst");
    desk.k
        .db()
        .write(|tx| {
            let run = run::get(tx, id)?;
            let sender = Sender::Agent { agent_id: run.agent_id.clone() };
            let mut m = NewMessage::new(&run.workspace_id, &run.conversation_id, &sender, vec![]);
            m.run = Some((id, run.turn));
            let message = message::insert(tx, m)?;
            message::append(
                tx,
                &message,
                Some(&q),
                &Part::Question {
                    id: q.clone(),
                    text: text.into(),
                    options: vec!["Blue".into(), "Red".into()],
                    multiple: false,
                    answer: None,
                    answered_by: None,
                    gone: None,
                },
            )?;
            waits::on(tx, &run, WaitKind::Owner, &format!("question:{q}"), text, None)?;
            Ok(())
        })
        .unwrap();
    q
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_reviewed_open_question_is_answered_in_place() {
    let brain = Scripted::replying(|_| vec![Step::Hang]);
    let desk = Desk::start_clients(brain.clone(), false, true).await;
    let ws = testkit::first_workspace(&desk.k);
    let agent = bot(&desk.ctx(&ws), "Fictional guide").await;
    let (_, device) = desk.pair(&ws, "member").await;
    let (key, _) = issue(&desk, &device, &ws, &[&agent]).await;
    let id = submit(&desk, &key, &agent, "Hold this turn").await;
    testkit::eventually("the turn started", || !brain.seen().is_empty()).await;
    let mut stream = events(&desk, &key, &id).send().await.unwrap();
    let working = tasks(&next_text(&mut stream, "\n\n").await).pop().unwrap();
    assert_eq!(working["status"], "working");
    let reply = |task: &Value| json!({"input":"Blue","revision":task["revision"]});
    assert_eq!(post(&desk, &key, &id, &reply(&working)).await.status(), StatusCode::CONFLICT);
    let q = ask(&desk, &id, "Which sample?");
    let rest = tasks(&stream.text().await.unwrap());
    let task = rest.last().unwrap();
    assert_eq!(task["status"], "needs_input");
    assert_eq!(task["question"], "Which sample?");
    assert_eq!(task["options"], json!(["Blue", "Red"]));
    assert!(!task.to_string().contains(&q));
    let forged = json!({"input":"Blue","revision":task["revision"],"question_id":q});
    assert!(post(&desk, &key, &id, &forged).await.status().is_client_error());
    let body = reply(task);
    let second = submit(&desk, &key, &agent, "Another turn").await;
    testkit::eventually("the second turn started", || brain.seen().len() == 2).await;
    ask(&desk, &second, "Which sample?");
    assert_eq!(post(&desk, &key, &second, &body).await.status(), StatusCode::CONFLICT);
    assert_eq!(read(&desk, &key, &second).await["question"], "Which sample?");
    let resumed = created(post(&desk, &key, &id, &body).await).await;
    assert_eq!(resumed["id"], id);
    assert!(resumed["question"].is_null());
    assert_eq!(post(&desk, &key, &id, &body).await.status(), StatusCode::CONFLICT);
    ask(&desk, &id, "Which sample?");
    let fresh = read(&desk, &key, &id).await;
    assert_ne!(task["revision"], fresh["revision"]);
    assert_eq!(post(&desk, &key, &id, &body).await.status(), StatusCode::CONFLICT);
    let answer = desk
        .k
        .db()
        .read(|db| {
            Ok(db.query_row("SELECT body FROM message_parts WHERE item=?", [&q], |r| r.get::<_, String>(0))?)
        })
        .unwrap();
    let part: Value = serde_json::from_str(&answer).unwrap();
    assert_eq!(part["answer"], "Blue");
    assert_eq!(part["answered_by"], json!({"kind":"person","device_id":device}));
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
