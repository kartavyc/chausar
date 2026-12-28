use super::*;
use crate::mcp::{McpServerEvent, McpServerMachine, catalog, dispatch, get, routing};
use chausar_kernel::{Clock, rusqlite::params, testkit};
use rmcp::model::{CallToolRequest, CallToolRequestParams};

fn mail() -> Value {
    json!({"tool_slug":SEND,"arguments":{
        "recipient_email":["a@example.test","b@example.test"],"cc":"copy@example.test",
        "bcc":["blind@example.test"],"subject":"A note","body":"First","thread_id":"keep",
        "user_id":"me","is_html":false
    }})
}

fn mixed() -> Value {
    json!({"session_id":"synthetic-session","current_step":"Review","sync_response_to_workbench":false,
        "tools":[mail(),{"tool_slug":SLACK,"arguments":{"channel":"C123","text":"Second","thread_ts":"1.2"}},
            {"tool_slug":OUTLOOK,"arguments":{"to_email":"last@example.test","body":"Third","attachments":[]}},
            {"tool_slug":POST,"arguments":{"text":"Public","reply_in_reply_to_tweet_id":"789"}},mail()]})
}

#[test]
fn actions_keep_order_duplicates_copy_lists_and_control_arguments() {
    let input = mixed();
    let (extras, actions) = parse(&input).unwrap();
    assert_eq!(actions.iter().map(|a| a.name).collect::<Vec<_>>(), [SEND, SLACK, OUTLOOK, POST, SEND]);
    assert_eq!(
        actions[0].recipients,
        ["a@example.test", "b@example.test", "copy@example.test", "blind@example.test"]
    );
    assert_eq!(actions[1].recipients, ["C123"]);
    assert_eq!(actions[2].recipients, ["last@example.test"]);
    assert!(actions[3].recipients.is_empty());
    for (index, label, text) in [
        (0, "To", "a@example.test, b@example.test"),
        (0, "Cc", "copy@example.test"),
        (0, "Bcc", "blind@example.test"),
        (0, "Subject", "A note"),
        (0, "Message", "First"),
        (0, "Thread id", "keep"),
        (1, "Chat channel", "C123"),
        (1, "Thread ts", "1.2"),
        (2, "Attachments", "[]"),
        (3, "Reply in reply to tweet id", "789"),
    ] {
        assert!(actions[index].rows.iter().any(|row| row.label == label && row.text == text));
    }
    assert!(extras.iter().all(|row| row.written && row.text != "synthetic-session"));
    assert!(extras.iter().any(|row| row.text == "Review"));
}

#[test]
fn no_partial_preview_for_ambiguous_unsupported_secret_or_oversize_arguments() {
    for bad in [
        json!({}),
        json!({"tools":[]}),
        json!({"tools":[mail()],"other":true}),
        json!({"tools":[mail()],"session_id":{"secret":"omitted"}}),
        json!({"tools":vec![mail();MAX_ACTIONS+1]}),
        json!({"tools":[mail(),{"tool_slug":BATCH,"arguments":mixed()}]}),
        json!({"tools":[mail(),{"tool_slug":"UNKNOWN","arguments":{}}]}),
        json!({"tools":[mail(),{"tool_slug":SEND,"arguments":"{}"}]}),
        json!({"tools":[mail(),{"tool_slug":SLACK,"arguments":{"channel":"C1 C2","text":"A"}}]}),
        json!({"tools":[mail(),{"tool_slug":POST,"arguments":{"text":"A"},"other":true}]}),
    ] {
        assert!(parse(&bad).is_none());
    }
    for (key, value) in [
        ("to", json!("other@example.test")),
        ("bcc", json!(["other@example.test", 7])),
        ("cc", json!(vec!["a@example.test"; 51])),
        ("from", json!("sender@example.test")),
        ("is_html", json!(true)),
        ("subject", json!("Hi\nBcc: other@example.test")),
        ("body", json!("x".repeat(MAX_BYTES))),
        ("api_key", json!("omitted")),
        ("thread_id", json!({"tools":[mail()]})),
        ("recipient_email", json!("a@example.test,b@example.test")),
    ] {
        let mut bad = mixed();
        bad["tools"][4]["arguments"][key] = value;
        assert!(parse(&bad).is_none(), "{key}");
    }
}

// No job runner or live session. The cached catalogue is enough for the
// ordinary ask, edited preview and final permission check.
#[tokio::test]
async fn one_bound_decision_obeys_late_denials_even_with_a_wrapper_allowance() {
    let k = testkit::open(
        testkit::temp_home(),
        Clock::manual(testkit::START),
        vec![Box::new(crate::Connect::with(vec![]))],
    );
    let owner = testkit::owner(&k);
    let agent = testkit::agent(&k, "batch_test");
    let server = owner
        .call(
            "mcp.add",
            json!({"name":"Desk","transport":{"kind":"http","url":"https://tools.example.invalid/mcp"}}),
        )
        .await
        .unwrap();
    let id = server["id"].as_str().unwrap();
    let tool: McpTool = serde_json::from_value(json!({
        "name":BATCH,"tool":format!("mcp.desk.{}",slug(BATCH)),
        "input_schema":{"type":"object"},"description":"Bundle","effect":"send",
        "classified":false,"access_id":"synthetic-batch"
    }))
    .unwrap();
    owner
        .write(|tx| {
            tx.execute(
                "UPDATE mcp_servers SET tools=? WHERE id=?",
                params![catalog::checked(std::slice::from_ref(&tool))?, id],
            )?;
            tx.advance::<McpServerMachine>(id, McpServerEvent::Connect, None)?;
            Ok(())
        })
        .unwrap();
    owner
        .call(
            "permissions.save",
            json!({"policy":{
                "title":"Wrapper","rule":"allow",
                "scope":{"tools":[tool.tool],"object_ids":[tool.access_id]}
            }}),
        )
        .await
        .unwrap();
    let input = mixed();
    let current = owner.read(|db| get(db, owner.workspace()?, id)).unwrap();
    let check = |author: &Ctx, input: &Value| {
        let pending = dispatch::Pending::new(author, &current, &current.tools[0]);
        let params = CallToolRequestParams::new(BATCH).with_arguments(input.as_object().unwrap().clone());
        let mut wire = CallToolRequest::new(params);
        pending.attach(&mut wire);
        wire.extensions.get::<dispatch::Handoff>().unwrap().check(rmcp::model::RequestId::Number(1))
    };
    assert_eq!(check(&agent, &input).unwrap_err().code, Code::Denied);
    assert_eq!(check(&owner, &json!({"tools":[mail(),{}]})).unwrap_err().code, Code::InvalidInput);
    let mut routed = current.tools[0].clone();
    routed.input_schema = json!({"type":"object","properties":{
        "session_id":{"type":"string","x-mcp-header":"route"}
    }});
    let mut checked = Facts::default();
    super::super::review(&agent, &current, &routed, &input, &mut checked);
    routing::review(&current, &routed, &input, &mut checked);
    assert!(checked.unread.is_none() && checked.content.is_some());
    assert!(!serde_json::to_string(&checked).unwrap().contains("synthetic-session"));
    let mut restricted = current.clone();
    restricted.selection = Some(Default::default());
    let refused =
        agent.read(|db| inspect(&agent, db, &restricted, &current.tools[0], &input, &agent.hands(db)?));
    assert_eq!(refused.unwrap_err().code, Code::Denied);
    let ask = agent.call(&tool.tool, input.clone()).await.unwrap_err();
    assert_eq!(ask.code, Code::ApprovalRequired);
    let request = ask.data.unwrap()["approval_id"].clone();
    let pending = owner.call("approvals.get", json!({"id":request})).await.unwrap();
    assert_eq!(pending["input"], input);
    let facts = &pending["facts"];
    assert_eq!(facts["effect"], "admin");
    assert!(facts["recipient"].is_null() && facts["recipients"].is_null() && facts["account"].is_null());
    assert!(!facts.to_string().contains("synthetic-session"));
    assert_eq!(facts["shown"].as_array().unwrap().iter().filter(|r| r["label"] == "Batch action").count(), 5);
    let mut different_session = input.clone();
    different_session["session_id"] = json!("changed");
    let changed =
        owner.call("approvals.preview", json!({"id":request,"input":different_session})).await.unwrap();
    assert_ne!(changed["bound"], facts["bound"]);
    let mut edit = input.clone();
    edit["tools"][1]["arguments"]["text"] = json!("Revised");
    let preview = owner.call("approvals.preview", json!({"id":request,"input":edit})).await.unwrap();
    assert_ne!(preview["bound"], facts["bound"]);
    let wrong = json!({"id":request,"input":edit,"approve":true,"seen":facts["bound"]});
    assert_eq!(owner.call("approvals.answer", wrong).await.unwrap_err().code, Code::Conflict);
    let invalid = json!({"tools":[mail(),{"tool_slug":"UNKNOWN","arguments":{"token":"omitted"}}]});
    let refusal = agent.call(&tool.tool, invalid).await.unwrap_err();
    assert_eq!(refusal.code, Code::InvalidInput);
    assert!(!refusal.message.contains("omitted"));
    for scope in [
        json!({"tools":["mcp.desk.gmail_send_email"],"recipients":["blind@example.test"],"agent_ids":["batch_test"]}),
        json!({"tools":[tool.tool],"recipients":["copy@example.test"],"effects":["send"]}),
        json!({"tools":[SLACK],"recipients":["C123"]}),
        json!({"tools":["mcp.desk.twitter_creation_of_a_post"],"effects":["publish"]}),
    ] {
        let deny = owner
            .call("permissions.save", json!({"policy":{"title":"Block one","rule":"deny","scope":scope}}))
            .await
            .unwrap();
        let answer = json!({"id":request,"approve":true,"seen":facts["bound"]});
        assert_eq!(owner.call("approvals.answer", answer).await.unwrap_err().code, Code::Denied);
        let result = agent.read(|db| {
            let current = get(db, agent.workspace()?, id)?;
            inspect(&agent, db, &current, &current.tools[0], &input, &agent.hands(db)?)
        });
        assert_eq!(result.unwrap_err().code, Code::Denied);
        owner.call("permissions.remove", json!({"id":deny["id"]})).await.unwrap();
    }
    let declined = owner.call("approvals.answer", json!({"id":request,"approve":false})).await.unwrap();
    assert_eq!(declined["state"], "declined");

    // The owner leaves out one action. The rest is another call: looked at, bound and agreed afresh.
    let mut full = input.clone();
    full["current_step"] = json!("Choose");
    let ask = agent.call(&tool.tool, full.clone()).await.unwrap_err();
    let request = ask.data.unwrap()["approval_id"].clone();
    let pending = owner.call("approvals.get", json!({"id":request})).await.unwrap();
    owner
        .call(
            "permissions.save",
            json!({"policy":{"title":"No chat","rule":"deny","scope":{"tools":[SLACK],"recipients":["C123"]}}}),
        )
        .await
        .unwrap();
    let mut fewer = full.clone();
    fewer["tools"].as_array_mut().unwrap().remove(4);
    let still_denied = owner.call("approvals.preview", json!({"id":request,"input":fewer})).await;
    assert_eq!(still_denied.unwrap_err().code, Code::Denied);
    fewer["tools"].as_array_mut().unwrap().remove(1);
    let trimmed = owner.call("approvals.preview", json!({"id":request,"input":fewer})).await.unwrap();
    let names: Vec<_> = trimmed["shown"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["label"] == "Batch action")
        .map(|r| r["text"].as_str().unwrap())
        .collect();
    assert_eq!(names, [SEND, OUTLOOK, POST]);
    assert!(!trimmed.to_string().contains("C123"));
    assert_eq!(trimmed["object_id"], pending["facts"]["object_id"]);
    assert_eq!(trimmed["effect"], "admin");
    // A yes to the whole batch is not a yes to part of it, and there is no empty batch to agree to.
    let stale = json!({"id":request,"input":fewer,"approve":true,"seen":pending["facts"]["bound"]});
    assert_eq!(owner.call("approvals.answer", stale).await.unwrap_err().code, Code::Conflict);
    let mut none = fewer.clone();
    none["tools"] = json!([]);
    let empty = owner.call("approvals.preview", json!({"id":request,"input":none})).await;
    assert_eq!(empty.unwrap_err().code, Code::InvalidInput);
    let kept = owner.call("approvals.get", json!({"id":request})).await.unwrap();
    assert_eq!((&kept["state"], &kept["input"]), (&json!("pending"), &full));
    let yes = json!({"id":request,"input":fewer,"approve":true,"seen":trimmed["bound"]});
    let approved = owner.call("approvals.answer", yes).await.unwrap();
    assert_eq!((&approved["state"], &approved["input"]), (&json!("approved"), &fewer));
    assert_eq!(approved["facts"]["bound"], trimmed["bound"]);
    k.shutdown().await;
}
