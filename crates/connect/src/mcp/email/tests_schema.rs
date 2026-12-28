use super::*;
use crate::mcp::{McpServerEvent, McpServerMachine, catalog, get};
use chausar_kernel::{Clock, Code, rusqlite::params, testkit};

fn server() -> McpServer {
    serde_json::from_value(json!({
        "id":"desk", "workspace_id":"ws", "name":"desk", "title":"Studio",
        "transport":{"kind":"http","url":"https://tools.example.invalid/slack"},
        "state":"ready", "tools":[], "enabled":true, "signed_in":false, "own_client":false,
        "origin":"owner","created_at":1,"updated_at":1
    }))
    .unwrap()
}

fn tool(name: &str, properties: Value) -> McpTool {
    serde_json::from_value(json!({
        "name":name,"tool":format!("mcp.desk.{}",crate::mcp::slug(name)),
        "input_schema":{"type":"object","properties":properties},
        "description":"send email","effect":"send","classified":false,"access_id":"access_test"
    }))
    .unwrap()
}

fn mail() -> McpTool {
    let text = json!({"type":"string"});
    let list = json!({"type":"array","items":text});
    tool(
        "microsoft_outlook-send-email",
        json!({
            "recipients":{"oneOf":[text,list]}, "cc":list,"bcc":text,
            "subject":{"type":["null","string"]},"messageBody":{"anyOf":[text,{"type":"null"}]},
            "replyThreadId":text, "includeSignature":{"type":"boolean"},"attachments":list
        }),
    )
}

fn line<'a>(rows: &'a [Shown], label: &str) -> &'a str {
    &rows.iter().find(|r| !r.written && r.label == label).unwrap().text
}

#[test]
fn mail_binds_declared_fields_keeps_single_and_list_copies_and_preserves_the_rest() {
    let mut s = server();
    let mut t = mail();
    let mut input = json!({"recipients":["a@example.test","b@example.test"],"cc":["c@example.test"],
        "bcc":"private@example.test","subject":"Update","messageBody":"Update","replyThreadId":"keep",
        "includeSignature":false,"attachments":[]});
    let rows = fields::review(&s, &t, &input).unwrap();
    assert_eq!(line(&rows, "To"), "a@example.test, b@example.test");
    assert_eq!(line(&rows, "Cc"), "c@example.test");
    assert_eq!(line(&rows, "Bcc"), "private@example.test");
    assert_eq!(line(&rows, "Message fields"), "recipients, cc, bcc, subject, messageBody");
    assert!(rows.iter().any(|r| r.written && r.text == "keep"));
    input["recipients"] = json!("one@example.test");
    input["cc"] = json!([]);
    for name in ["send-email", "replyToEmail", "GMAIL_SEND_EMAIL", "postmark_send_mail"] {
        t.name = name.into();
        let rows = fields::review(&s, &t, &input).unwrap();
        assert_eq!(line(&rows, "To"), "one@example.test");
        assert_eq!(line(&rows, "Message fields"), "recipients, bcc, subject, messageBody");
    }
    t.name = "send_message".into();
    assert!(fields::review(&s, &t, &input).is_none());
    s.transport =
        serde_json::from_value(json!({"kind":"http","url":"https://gmailmcp.googleapis.com/mcp"})).unwrap();
    assert!(fields::review(&s, &t, &input).is_some());
    s.title = "Discord".into();
    assert!(fields::review(&s, &t, &input).is_none());
}

#[test]
fn chat_requires_one_named_channel_and_one_body_on_an_exact_action() {
    let text = json!({"type":"string"});
    let mut t = tool("send_message", json!({"channelId":text,"message":text,"thread_ts":text}));
    let mut s = server();
    let input = json!({"channelId":"C1","message":"Hello","thread_ts":"123.4"});
    for name in ["send_message", "resend_message", "delete_slack_send_message", "slack_send_message_now"] {
        t.name = name.into();
        assert!(fields::review(&s, &t, &input).is_none());
    }
    for name in ["slack_send_message", "teamsPostMessage", "discord-post-message"] {
        t.name = name.into();
        let rows = fields::review(&s, &t, &input).unwrap();
        assert_eq!(line(&rows, "Chat channel"), "C1");
        assert_eq!(line(&rows, "Message fields"), "channelId, message");
        assert!(rows.iter().any(|r| r.written && r.text == "123.4"));
    }
    t.name = "postMessage".into();
    s.title = "Slack".into();
    assert!(fields::review(&s, &t, &input).is_some());
    for bad in [json!("C1,C2"), json!(" "), json!(["C1"]), json!("C1\nC2")] {
        let mut changed = input.clone();
        changed["channelId"] = bad;
        assert!(fields::review(&s, &t, &changed).is_none());
    }
}

#[test]
fn ambiguous_or_unsupported_messages_keep_the_generic_review() {
    let s = server();
    let input = json!({"recipients":"a@example.test","subject":"Hello","messageBody":"Text"});
    for (key, value) in [
        ("to", json!({"type":"string"})),
        ("channel", json!({"type":"string"})),
        ("text", json!({"type":"number"})),
        ("messageBody", json!({"type":"string","x-mcp-header":"destination"})),
        ("messageBody", json!({"type":"string","minLength":10})),
        ("messageBody", json!({"anyOf":[{"type":"string"},{"type":"object"}]})),
        ("messageBody", json!({"anyOf":[{"type":"string"},{"type":"string"}]})),
        ("bcc", json!({"type":"string","default":"extra@example.test"})),
        ("recipients", json!({"type":"array"})),
        ("subject", json!({})),
    ] {
        let mut t = mail();
        t.input_schema["properties"][key] = value;
        assert!(fields::review(&s, &t, &input).is_none(), "{key}");
    }
    for (key, value) in [
        ("recipients", json!("a@example.test,b@example.test")),
        ("recipients", json!([])),
        ("cc", json!(["c@example.test", 1])),
        ("bcc", json!("\nb@example.test")),
        ("messageBody", json!(" ")),
        ("subject", json!("Hello\nBcc: hidden@example.test")),
        ("attachments", json!(["one"])),
        ("to", json!("other@example.test")),
        ("is_html", json!(true)),
        ("from", json!("claim@example.test")),
        ("tools", json!([{}])),
    ] {
        let mut bad = input.clone();
        bad[key] = value;
        assert!(fields::review(&s, &mail(), &bad).is_none(), "{key}");
    }
}

// A synthetic cached catalogue. No session, transport, server or job runner.
#[tokio::test]
async fn edited_preview_and_handoff_refuse_stale_schema_account_or_connection() {
    let k = testkit::open(
        testkit::temp_home(),
        Clock::manual(testkit::START),
        vec![Box::new(crate::Connect::with(vec![]))],
    );
    let owner = testkit::owner(&k);
    let agent = testkit::agent(&k, "mail_test");
    let s = owner.call("mcp.add", json!({"name":"Desk","transport":server().transport})).await.unwrap();
    let id = s["id"].as_str().unwrap();
    let mut t = mail();
    let cache = |t: &McpTool| {
        owner
            .write(|tx| {
                tx.execute(
                    "UPDATE mcp_servers SET tools=? WHERE id=?",
                    params![catalog::checked(std::slice::from_ref(t))?, id],
                )?;
                tx.advance::<McpServerMachine>(id, McpServerEvent::Connect, None)?;
                Ok(())
            })
            .unwrap()
    };
    cache(&t);
    let input =
        json!({"recipients":"a@example.test","subject":"A","messageBody":"Original","replyThreadId":"same"});
    let ask = agent.call(&t.tool, input.clone()).await.unwrap_err();
    assert_eq!(ask.code, Code::ApprovalRequired);
    let request = ask.data.unwrap()["approval_id"].clone();
    let original = owner.call("approvals.get", json!({"id":request})).await.unwrap();
    let mut edit = input.clone();
    edit["messageBody"] = json!("Revised");
    let preview = owner.call("approvals.preview", json!({"id":request,"input":edit})).await.unwrap();
    let facts: Facts = serde_json::from_value(preview.clone()).unwrap();
    assert_eq!(line(&facts.shown, "Message"), "Revised");
    assert!(facts.recipient.is_none() && facts.recipients.is_empty() && facts.account.is_none());
    assert_ne!(preview["bound"], original["facts"]["bound"]);
    let verify = || {
        owner.read(|db| {
            let current = get(db, owner.workspace()?, id)?;
            check(db, &current, &current.tools[0], &facts)
        })
    };
    verify().unwrap();
    let answer = json!({"id":request,"input":edit,"approve":true,"seen":preview["bound"]});
    let mut wrong = answer.clone();
    wrong["input"]["replyThreadId"] = json!("different");
    assert_eq!(owner.call("approvals.answer", wrong).await.unwrap_err().code, Code::Conflict);
    for change in ["schema", "account", "connection"] {
        match change {
            "schema" => t.input_schema["properties"]["subject"]["description"] = json!("New meaning"),
            "account" => t.access_id = Some("another".into()),
            _ => owner
                .write(|tx| {
                    tx.execute("UPDATE mcp_servers SET event_epoch=event_epoch+1 WHERE id=?", [id])?;
                    Ok(())
                })
                .unwrap(),
        }
        cache(&t);
        assert_eq!(verify().unwrap_err().code, Code::Conflict);
        assert_eq!(owner.call("approvals.answer", answer.clone()).await.unwrap_err().code, Code::Conflict);
        t = mail();
    }
    for hint in ["read_only", "destructive"] {
        t.hint = Some(hint.into());
        cache(&t);
        assert!(owner.facts(&t.tool, &input).await.unwrap().1.shown.iter().all(|s| s.written));
    }
    let pending = owner.call("approvals.get", json!({"id":request})).await.unwrap();
    assert_eq!(pending["state"], "pending");
    assert_eq!(pending["input"], input);
    k.shutdown().await;
}
