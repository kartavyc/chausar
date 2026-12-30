//! File intake, agent output and a separately approved Inbox reply over loopback.
use super::*;

async fn publish_reply(c: &Ctx, trigger: Value, destination: &str) {
    c.k.clock().advance(6 * chausar_kernel::HOUR);
    // A mention alone grants no consent to write to the whole group.
    call(
        c,
        "consent.record",
        json!({
            "address":destination,"channel":trigger["channel"],"purpose":"reply","granted":true,
            "evidence":{"source":"test form","text":"Reply here about our estimates.","given_by":"person"}
        }),
    )
    .await;
    let agent = call(c, "agents.create", json!({"name":"Asha"})).await;
    let definition = json!({
        "nodes":[
            {"id":"start","kind":"trigger","config":trigger},
            {"id":"read","kind":"agent","config":{"agent_id":agent["id"],
                "prompt":"Summarize the attached quote.","context":{"files":"{{ trigger.attachments }}"}}},
            {"id":"reply","kind":"tool","retry":{"attempts":3,"delay_secs":1},
                "config":{"tool":"inbox.send","input":{
                    "thread_id":"{{ trigger.thread_id }}","route":"{{ trigger.event.reply_route }}",
                    "text":"{{ nodes.read.output.text }}","purpose":"reply"}}},
            {"id":"done","kind":"end","config":{"result":"{{ nodes.reply.output.message.external_id }}"}}
        ],
        "edges":[{"from":"start","to":"read"},{"from":"read","to":"reply"},{"from":"reply","to":"done"}]
    });
    let saved =
        call(c, "workflows.save", json!({"title":"Review incoming quotes","definition":definition})).await;
    call(c, "workflows.publish", json!({"id":saved["id"],"hash":saved["hash"]})).await;
    c.k.start().await.unwrap();
}

async fn pending_reply(c: &Ctx) -> Value {
    testkit::eventually("the reply needs approval", || {
        c.k.clock().advance(SECOND);
        assert_eq!(number(c, "SELECT count(*) FROM workflow_runs WHERE state='failed'"), 0);
        number(c, "SELECT count(*) FROM approvals WHERE tool='inbox.send' AND state='pending'") == 1
    })
    .await;
    let list = call(c, "approvals.list", json!({})).await;
    list.as_array()
        .unwrap()
        .iter()
        .find(|a| a["state"] == "pending" && a["tool"] == "inbox.send")
        .unwrap()
        .clone()
}

async fn approve(c: &Ctx, model: &Scripted, server: &TcpListener, destination: &str) -> Value {
    let pending = pending_reply(c).await;
    assert_eq!(model.seen().len(), 1);
    assert!(model.last().unwrap().text().contains("estimate.txt"));
    let input = &pending["input"];
    let view = call(c, "inbox.thread", json!({"id":input["thread_id"]})).await;
    assert_eq!(pending["actor"]["kind"], "workflow");
    assert_eq!(pending["facts"]["recipient"], destination);
    assert_eq!(view["thread"]["external_thread"], destination);
    assert_eq!(view["route"], input["route"]);
    assert_eq!(input["text"], "Reviewed.");
    assert_eq!(number(c, "SELECT count(*) FROM inbox_outbox"), 0);
    assert!(timeout(Duration::from_millis(50), server.accept()).await.is_err());
    call(
        c,
        "approvals.answer",
        json!({"id":pending["id"],"seen":testkit::seen(&pending["id"]),"approve":true}),
    )
    .await;
    input.clone()
}

async fn check_replay(c: &Ctx, server: &TcpListener, input: Value, expected: Option<&str>) {
    testkit::eventually("the send finishes or waits for its receipt", || {
        c.k.clock().advance(SECOND);
        assert_eq!(number(c, "SELECT count(*) FROM workflow_runs WHERE state='failed'"), 0);
        if expected.is_some() {
            number(c, "SELECT count(*) FROM workflow_runs WHERE state='done'") == 1
        } else {
            number(c, "SELECT count(*) FROM workflow_steps WHERE node_id='reply' AND wait_kind='receipt'")
                == 1
        }
    })
    .await;
    c.k.clock().advance(60 * SECOND);
    let retry = timeout(Duration::from_secs(3), c.call("inbox.send", input)).await.unwrap();
    assert_eq!(
        number(c, "SELECT count(*) FROM events WHERE topic='inbox' AND kind='sent'"),
        i64::from(expected.is_some())
    );
    let runs = call(c, "workflows.runs", json!({})).await;
    let run = json!({"id":runs["runs"][0]["id"]});
    if let Some(id) = expected {
        assert_eq!(call(c, "workflows.run_get", run).await["output"], id);
        assert_eq!(retry.unwrap()["message"]["external_id"], id);
        assert_eq!(
            number(
                c,
                "SELECT count(*) FROM inbox_outbox o JOIN receipts r ON r.id=o.receipt_id
                 WHERE o.state='sent' AND r.state='confirmed' AND r.attempts=1"
            ),
            1
        );
    } else {
        assert_eq!(
            c.call("workflows.run_retry", run).await.unwrap_err().code,
            chausar_kernel::Code::Conflict
        );
        assert_eq!(retry.unwrap_err().code, chausar_kernel::Code::Uncertain);
        assert_eq!(
            number(
                c,
                "SELECT count(*) FROM inbox_outbox o JOIN receipts r ON r.id=o.receipt_id
                 WHERE o.state='uncertain' AND r.state='uncertain' AND r.attempts=1"
            ),
            1
        );
    }
    assert_eq!(number(c, "SELECT count(*) FROM workflow_runs"), 1);
    assert_eq!(number(c, "SELECT count(*) FROM approvals WHERE tool='inbox.send' AND state<>'declined'"), 1);
    assert_eq!(number(c, "SELECT count(*) FROM inbox_outbox"), 1);
    assert!(timeout(Duration::from_millis(100), server.accept()).await.is_err());
    c.k.shutdown().await;
}

async fn slack_reply(response: Option<Value>, expected: Option<&str>) {
    let (c, model, server, id) = start().await;
    let mut trigger = quotes();
    trigger["mailbox"]["connection_id"] = id;
    trigger["has_files"] = json!(true);
    publish_reply(&c, trigger, "C1:100.001").await;
    let mut socket = window(&server, FILE_SCOPE).await;
    let message = share("101.002", "<@U9> quote", "orchard 42");
    let mut mention = message.clone();
    mention["payload"]["event"]["type"] = json!("app_mention");
    let mut sibling = share("102.003", "<@U9> unrelated", "different channel");
    sibling["payload"]["event"]["channel"] = json!("C2");
    deliver(&mut socket, vec![message.clone(), mention, sibling]).await;
    finish(socket).await;
    // A declined step can only resume through a new approval. It keeps
    // the same reviewed output and action key, without repeating the agent.
    let first = pending_reply(&c).await;
    call(
        &c,
        "approvals.answer",
        json!({"id":first["id"],"seen":testkit::seen(&first["id"]),"approve":false}),
    )
    .await;
    testkit::eventually("decline stopped the workflow", || {
        c.k.clock().advance(SECOND);
        number(&c, "SELECT count(*) FROM workflow_runs WHERE state='failed'") == 1
    })
    .await;
    call(&c, "workflows.run_retry", json!({"id":first["actor"]["run_id"]})).await;
    let input = approve(&c, &model, &server, "C1:100.001").await;
    assert_eq!(input, first["input"]);
    let prompt = model.last().unwrap().text();
    assert!(prompt.contains("orchard 42"));
    assert!(!prompt.contains("different channel"));
    let path = "POST /api/chat.postMessage ";
    let auth = "Bearer fictional-bot";
    let posted = match response {
        Some(body) => exchange(&server, path, auth, FILE_SCOPE, body).await,
        // Lose the connection after accepting the complete post.
        None => request(&server, path, auth).await.1,
    };
    assert_eq!(posted, json!({"channel":"C1","thread_ts":"100.001","text":"Reviewed."}));
    c.k.clock().advance(3601 * SECOND);
    let mut socket = window(&server, FILE_SCOPE).await;
    deliver(&mut socket, vec![message]).await;
    finish(socket).await;
    let now = c.k.now();
    testkit::eventually("redelivered poll committed", || {
        number(&c, "SELECT last_used_at FROM connections") >= now
    })
    .await;
    assert_eq!(number(&c, "SELECT count(*) FROM inbox_messages WHERE direction='in'"), 2);
    assert_eq!(number(&c, "SELECT count(*) FROM jobs WHERE kind='inbox.slack_route'"), 2);
    check_replay(&c, &server, input, expected).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn slack_returns_the_reviewed_output_once_to_the_original_thread() {
    slack_reply(
        Some(json!({"ok":true,"channel":"C1","ts":"103.004","message":{"thread_ts":"100.001"}})),
        Some("C1:103.004"),
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn slack_ambiguous_post_waits_for_review_without_resending() {
    for response in [
        json!({"ok":true,"channel":"C2","ts":"103.004","message":{"thread_ts":"100.001"}}),
        json!({"ok":true,"channel":"C1","ts":"103.004","message":{"thread_ts":"101.002"}}),
        json!({"ok":true,"channel":"C1","ts":"103.004"}),
        json!({"ok":true,"channel":"C1","ts":"103.004","message":{"thread_ts":"100.001","ts":"105.006"}}),
        json!({"ok":true,"channel":"C1","message":{"thread_ts":"100.001"}}),
        json!({"ok":false,"error":"internal_error"}),
        Value::Null,
    ] {
        slack_reply(Some(response), None).await;
    }
    slack_reply(None, None).await;
}

async fn connect_bot(
    adapter: Arc<dyn Connector>,
    destination: &str,
    identity_path: &str,
    auth: &str,
    identity: Value,
) -> (Ctx, Arc<Scripted>, TcpListener) {
    let channel = adapter.manifest().id.clone();
    let (c, model) = desk(adapter);
    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut config =
        json!({"base_url":format!("http://{}",server.local_addr().unwrap()),"poll_seconds":3600});
    let mut values = json!({"token":"fictional"});
    if channel == "discord" {
        config["channels"] = json!(destination);
        values["channels"] = json!(destination);
    }
    let step = call(&c, "connections.start", json!({"connector":channel,"config":config})).await;
    let id = &step["connection_id"];
    let (done, _) = tokio::join!(
        call(&c, "connections.finish", json!({"connection_id":id,"values":values})),
        exchange(&server, identity_path, auth, "", identity)
    );
    assert_eq!(done["connection"]["account"]["id"], "789");
    let trigger = json!({"on":"message","channel":channel,"sender":"123","has_files":true,
                       "mailbox":{"connection_id":id,"account_id":"789"}});
    publish_reply(&c, trigger, destination).await;
    (c, model, server)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn telegram_file_returns_one_reviewed_reply_to_the_direct_chat() {
    use chausar_connect::adapters::telegram::Telegram;
    for chat in [123, 456] {
        let (c, model, server) = connect_bot(
            Arc::new(Telegram::new()),
            "123",
            "POST /botfictional/getMe ",
            "",
            json!({"ok":true,"result":{"id":789,"username":"estimate_bot","first_name":"Studio"}}),
        )
        .await;
        let item = json!({"update_id":41,"message":{"message_id":88,"chat":{"type":"private","id":123},
            "from":{"id":123,"is_bot":false},"caption":"quote","date":c.k.now()/1000,
            "document":{"file_name":"estimate.txt","mime_type":"text/plain","file_id":"private-handle","file_size":123}}});
        exchange(&server, "POST /botfictional/getUpdates ", "", "", json!({"ok":true,"result":[item,item]}))
            .await;
        let input = approve(&c, &model, &server, "123").await;
        assert!(!model.last().unwrap().text().contains("private-handle"));
        let posted = exchange(
            &server,
            "POST /botfictional/sendMessage ",
            "",
            "",
            json!({"ok":true,"result":{"message_id":89,"chat":{"id":chat}}}),
        )
        .await;
        assert_eq!(posted, json!({"chat_id":"123","text":"Reviewed."}));
        assert_eq!(number(&c, "SELECT count(*) FROM inbox_messages WHERE direction='in'"), 1);
        check_replay(&c, &server, input, (chat == 123).then_some("123:89")).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn discord_file_mention_returns_one_reviewed_reply_to_the_watched_channel() {
    use chausar_connect::adapters::chat::Discord;
    const AUTH: &str = "Bot fictional";
    for channel in ["456", "999"] {
        let (c, model, server) = connect_bot(
            Arc::new(Discord::new()),
            "456",
            "GET /users/@me ",
            AUTH,
            json!({"id":"789","username":"Studio","bot":true}),
        )
        .await;
        exchange(
            &server,
            "GET /channels/456/messages?limit=100 ",
            AUTH,
            "",
            json!([{"id":"87","channel_id":"456"}]),
        )
        .await;
        testkit::eventually("Discord baseline", || {
            number(&c, "SELECT count(*) FROM connections WHERE cursor IS NOT NULL") == 1
        })
        .await;
        c.k.clock().advance(3601 * SECOND);
        let item = json!({"id":"88","channel_id":"456","author":{"id":"123"},"content":"<@789> quote",
            "mentions":[{"id":"789"}],"attachments":[{"filename":"estimate.txt","size":12,"content_type":"text/plain"}]});
        let mut other = item.clone();
        other["channel_id"] = json!("999");
        other["id"] = json!("89");
        exchange(
            &server,
            "GET /channels/456/messages?limit=100&after=87 ",
            AUTH,
            "",
            json!([item, item, other]),
        )
        .await;
        let input = approve(&c, &model, &server, "456").await;
        assert_eq!(
            number(&c, "SELECT count(*) FROM connections WHERE json_extract(cursor,'$.\"456\"')='88'"),
            1
        );
        let posted = exchange(
            &server,
            "POST /channels/456/messages ",
            AUTH,
            "",
            json!({"id":"90","channel_id":channel}),
        )
        .await;
        assert_eq!(posted["content"], "Reviewed.");
        assert_eq!(posted["allowed_mentions"], json!({"parse":[]}));
        assert_eq!(posted["enforce_nonce"], true);
        assert_eq!(number(&c, "SELECT count(*) FROM inbox_messages WHERE direction='in'"), 1);
        check_replay(&c, &server, input, (channel == "456").then_some("90")).await;
    }
}
