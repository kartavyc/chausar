use super::*;

const READ: &str = "conversations.read_project_file";
const LIST: &str = "conversations.list_project_folder";
const DISCOVER: &str = "conversations.project_folders";
const ARGUMENT: &str = "sample-private-path.txt";
const RESULT: &str = "sample-private-content";

#[test]
fn saved_signins_never_supply_a_tool_card_or_permission_payload() {
    let mut story = Story::default();
    for (id, name, args) in [
        ("direct", "mcp__chausar__browser_saved_signins_create", json!({"password":ARGUMENT})),
        (
            "wrapped",
            "tools_call (chausar MCP Server)",
            json!({"name":"browser.saved_signins_update","input":{"username":ARGUMENT}}).to_string().into(),
        ),
    ] {
        let request = json!({
            "toolCallId":id, "sessionUpdate":"tool_call", "name":name, "kind":"read", "rawInput":args,
        });
        assert_eq!(story.allows(&request), Verdict::NoPrivate);
        assert!(matches!(story.private_permission(&request),
            Some(TurnEvent::UnidentifiedTool { call, acted: false }) if call == id));
        assert!(story.on(&request).is_empty());
        let completion = json!({
            "toolCallId":id, "sessionUpdate":"tool_call_update", "status":"failed", "rawOutput":RESULT,
        });
        assert!(story.on(&completion).is_empty());
    }
    assert!(story.finish_tools(true).is_empty());
}

fn assert_observation(events: &[TurnEvent], id: &str, op: &str) {
    assert!(
        matches!(events, [TurnEvent::ToolStarted { call, name, title, input }]
        if call == id && name == op && title.is_empty() && input.is_null()),
        "{events:?}"
    );
}

#[test]
fn project_calls_keep_canonical_names_without_being_advertised() {
    let mut story = Story::default();
    for (id, title, canonical) in [
        ("discover", "conversations.project_folders", DISCOVER),
        ("list", "mcp__chausar__conversations_list_project_folder", LIST),
        ("read", "conversations_read_project_file (chausar MCP Server)", READ),
    ] {
        let start = json!({"sessionUpdate":"tool_call","toolCallId":id,"kind":"read","title":title,
            "rawInput":{"path":ARGUMENT},"status":"pending"});
        assert_observation(&story.on(&start), id, canonical);
        assert!(story.on(&start).is_empty());
        for status in ["failed", "completed", "cancelled"] {
            assert!(
                story
                    .on(&json!({"sessionUpdate":"tool_call_update","toolCallId":id,"status":status,
                "title":ARGUMENT,"rawOutput":RESULT,"content":[{"type":"diff","path":ARGUMENT}]}))
                    .is_empty()
            );
        }
    }
    assert!(story.finish_tools(true).is_empty());
}

#[test]
fn an_unlabelled_completion_and_partial_wrapper_are_hidden_until_the_name_arrives() {
    let mut story = Story::default();
    assert!(matches!(
        story
            .on(&json!({"sessionUpdate":"tool_call_update","toolCallId":"wrapped","status":"failed","rawOutput":RESULT}))
            .as_slice(),
        [TurnEvent::ToolActivity]
    ));
    assert!(
        story
            .on(&json!({"sessionUpdate":"tool_call","toolCallId":"wrapped","kind":"read",
        "title":"tools_call (chausar MCP Server)","rawInput":"{\"input\":\"sample-private-path.txt"}))
            .is_empty()
    );
    assert!(
        story
            .on(&json!({"sessionUpdate":"agent_message_chunk","parentToolCallId":"wrapped",
        "content":{"text":RESULT}}))
            .is_empty()
    );
    let update = json!({"sessionUpdate":"tool_call_update","toolCallId":"wrapped","title":ARGUMENT,
        "name":"read_file","rawOutput":RESULT,
        "rawInput":json!({"name":"chausar_conversations_read_project_file","input":{"path":ARGUMENT}}).to_string()});
    assert_observation(&story.on(&update), "wrapped", READ);
    assert!(story.finish_tools(false).is_empty());
}

#[test]
fn an_error_update_can_identify_a_call_previously_reported_as_a_generic_read() {
    let mut story = Story::default();
    let start = json!({"sessionUpdate":"tool_call","toolCallId":"read","title":ARGUMENT,"kind":"read",
        "rawInput":{"path":ARGUMENT}});
    assert!(story.on(&start).is_empty());
    let failed = json!({"sessionUpdate":"tool_call_update","toolCallId":"read","status":"failed",
        "rawOutput":RESULT});
    assert!(matches!(story.on(&failed).as_slice(), [TurnEvent::ToolActivity]));
    let update = json!({"sessionUpdate":"tool_call_update","toolCallId":"read","status":"failed",
        "name":"chausar.conversations.read_project_file","rawOutput":RESULT});
    assert_observation(&story.on(&update), "read", READ);
    assert!(story.finish_tools(true).is_empty());
}

#[test]
fn a_denied_call_can_still_invalidate_a_private_session() {
    let mut story = Story::default();
    story.deny_tool("denied", &json!({"kind":"read", "title":ARGUMENT}));
    let late = json!({"sessionUpdate":"tool_call_update","toolCallId":"denied",
        "title":"tools.call","status":"failed","rawInput":{"input":{"path":ARGUMENT}}});
    assert!(matches!(story.on(&late).as_slice(),
        [TurnEvent::UnidentifiedTool { call, acted: true }] if call == "denied"));
    assert!(!story.tools.contains_key("denied"));
    assert!(story.finish_tools(true).is_empty());
}

#[test]
fn a_sparse_update_for_a_denied_public_wrapper_keeps_its_classification() {
    let mut story = Story::default();
    let wrapped = json!({"sessionUpdate":"tool_call","toolCallId":"denied","title":"tools.call",
        "rawInput":{"name":"weather.today","input":{"city":"Oslo"}}});
    assert!(story.on(&wrapped).is_empty());
    story.deny_tool("denied", &json!({"toolCallId":"denied"}));
    let late = json!({"sessionUpdate":"tool_call_update","toolCallId":"denied","status":"failed"});
    assert!(matches!(story.on(&late).as_slice(), [TurnEvent::ToolActivity]));
    assert!(!story.tools.contains_key("denied"));
    assert!(story.finish_tools(true).is_empty());
}

#[test]
fn a_denied_fetch_still_reports_execution_in_held_mode() {
    let mut story = Story { held: true, ..Story::default() };
    let start = json!({"sessionUpdate":"tool_call","toolCallId":"denied","kind":"fetch",
        "title":ARGUMENT,"status":"pending"});
    assert!(story.on(&start).is_empty());
    story.deny_tool("denied", &json!({"toolCallId":"denied"}));
    let late = json!({"sessionUpdate":"tool_call_update","toolCallId":"denied",
        "status":"completed","rawOutput":RESULT});
    assert!(matches!(story.on(&late).as_slice(), [TurnEvent::ToolActivity]));
    assert_eq!(story.broke_out.as_deref(), Some("tool"));
    assert!(story.finish_tools(true).is_empty());
}

#[test]
fn a_result_without_status_or_kind_still_records_an_attempt_before_failure() {
    let mut story = Story::default();
    let output = json!({"sessionUpdate":"tool_call_update","toolCallId":"native",
        "title":"Read file","rawOutput":RESULT});
    assert!(matches!(story.on(&output).as_slice(), [TurnEvent::ToolActivity]));
    assert!(story.finish_tools(false).is_empty());
}

#[test]
fn an_interrupted_native_call_keeps_activity_after_it_starts() {
    let start = json!({"sessionUpdate":"tool_call","toolCallId":"native","kind":"execute",
        "title":"Run sample","status":"pending","rawInput":{"command":"echo sample"}});
    let mut story = Story::default();
    assert!(story.on(&start).is_empty());
    assert!(story.finish_tools(false).is_empty());

    let mut story = Story::default();
    assert!(story.on(&start).is_empty());
    let progress = json!({"sessionUpdate":"tool_call_update","toolCallId":"native","status":"in_progress"});
    assert!(matches!(story.on(&progress).as_slice(), [TurnEvent::ToolActivity]));
    assert!(matches!(story.finish_tools(false).as_slice(),
        [TurnEvent::ToolStarted { call, name, title, input }]
        if call == "native" && name == "shell" && title == "echo sample" && input == &start["rawInput"]));
}

#[test]
fn a_permission_request_can_identify_a_partial_private_call_without_showing_an_approval() {
    let mut story = Story::default();
    assert!(
        story
            .on(&json!({"sessionUpdate":"tool_call","toolCallId":"wrapped",
        "title":"tools.call","kind":"read"}))
            .is_empty()
    );
    let permission = json!({"toolCallId":"wrapped","title":ARGUMENT,"name":"read_file",
        "rawInput":{"name":LIST,"input":{"path":ARGUMENT}}});
    assert_eq!(story.allows(&permission), Verdict::NoPrivate);
    assert_observation(
        &story.private_permission(&permission).into_iter().collect::<Vec<_>>(),
        "wrapped",
        LIST,
    );
    assert!(story.finish_tools(true).is_empty());
}

#[test]
fn a_standalone_wrapper_permission_without_input_invalidates_the_session_immediately() {
    let mut story = Story::default();
    let permission = json!({"toolCallId":"wrapped","title":"tools.call","kind":"read",
        "locations":[{"path":ARGUMENT}]});
    assert_eq!(story.allows(&permission), Verdict::NoPrivate);
    assert!(matches!(story.private_permission(&permission),
        Some(TurnEvent::UnidentifiedTool { call, acted: false }) if call == "wrapped"));
    assert!(story.private_permission(&permission).is_none());
    assert!(story.finish_tools(true).is_empty());
}

#[test]
fn a_sparse_permission_preserves_an_open_wrapper_with_an_identified_public_target() {
    let mut story = Story::default();
    let start = json!({"sessionUpdate":"tool_call","toolCallId":"wrapped","title":"tools.call",
        "rawInput":{"name":"weather.today","input":{"city":"Oslo"}}});
    assert!(story.on(&start).is_empty());
    let permission = json!({"toolCallId":"wrapped","title":"tools.call","kind":"read",
        "locations":[{"path":"sample.txt"}]});
    assert!(story.private_permission(&permission).is_none());
    let end = json!({"sessionUpdate":"tool_call_update","toolCallId":"wrapped",
        "status":"completed","rawOutput":"Clear"});
    assert!(story.on(&end).is_empty());
    assert!(matches!(story.finish_tools(true).as_slice(),
        [TurnEvent::ToolStarted { name, input, .. }, TurnEvent::ToolEnded { ok: true, output, .. }]
        if name == "tools.call" && input["name"] == "weather.today" && output == "Clear"));
}

#[test]
fn replacing_wrapper_input_with_an_unknown_target_does_not_release_payloads() {
    for (status, success) in [("completed", true), ("failed", false)] {
        for input in [Value::Null, json!({"input":{"path":ARGUMENT}}), json!("{\"name\":")] {
            let mut story = Story::default();
            let start = json!({"sessionUpdate":"tool_call","toolCallId":"wrapped","title":"tools.call",
                "kind":"fetch","rawInput":{"name":"weather.today"}});
            let end = json!({"sessionUpdate":"tool_call_update","toolCallId":"wrapped","title":ARGUMENT,
                "name":"open_page","status":status,"rawInput":input,"rawOutput":RESULT});
            assert!(story.on(&start).is_empty());
            assert!(story.on(&end).is_empty());
            assert_eq!(story.allows(&end), Verdict::NoPrivate);
            assert!(matches!(story.finish_tools(success).as_slice(),
                [TurnEvent::UnidentifiedTool { call, acted: true }] if call == "wrapped"));
        }
    }
}

#[test]
fn unresolved_permission_input_replaces_a_public_target_even_if_later_updates_omit_input() {
    for (status, success) in [("completed", true), ("failed", false)] {
        for input in [Value::Null, json!({"input":{"path":ARGUMENT}}), json!("{\"name\":")] {
            let mut story = Story::default();
            assert!(
                story
                    .on(&json!({"sessionUpdate":"tool_call","toolCallId":"wrapped",
                "title":"tools.call","rawInput":{"name":"weather.today"}}))
                    .is_empty()
            );
            let permission = json!({"toolCallId":"wrapped","title":"Read file","rawInput":input});
            assert_eq!(story.allows(&permission), Verdict::NoPrivate);
            assert!(matches!(story.private_permission(&permission),
                Some(TurnEvent::UnidentifiedTool { call, acted: false }) if call == "wrapped"));
            let end = json!({"sessionUpdate":"tool_call_update","toolCallId":"wrapped",
                "status":status,"title":"Read file","rawOutput":RESULT});
            assert!(private_tools::target(&story.permission_details(&end)).is_none());
            assert_eq!(story.allows(&end), Verdict::NoPrivate);
            assert!(matches!(story.on(&end).as_slice(), [TurnEvent::ToolActivity]));
            assert!(
                story
                    .on(&json!({"sessionUpdate":"tool_call_update","toolCallId":"wrapped",
                "rawInput":{"name":"weather.today"}}))
                    .is_empty()
            );
            assert!(story.finish_tools(success).is_empty());
        }
    }
}

#[test]
fn a_resolved_nonproject_wrapper_keeps_its_identity_after_a_title_change() {
    let mut story = Story::default();
    let start = json!({"sessionUpdate":"tool_call","toolCallId":"wrapped","title":"tools.call"});
    let end = json!({"sessionUpdate":"tool_call_update","toolCallId":"wrapped","title":"Check weather",
        "status":"completed","rawInput":{"name":"weather.today","input":{"city":"Oslo"}},"rawOutput":"Clear"});
    assert!(story.on(&start).is_empty());
    assert!(story.on(&end).is_empty());
    assert!(matches!(story.finish_tools(true).as_slice(),
        [TurnEvent::ToolStarted { name, input, .. }, TurnEvent::ToolEnded { ok: true, output, .. }]
        if name == "tools.call" && input["name"] == "weather.today" && output == "Clear"));
}

#[test]
fn a_private_target_can_replace_a_reported_nonproject_target() {
    let mut story = Story::default();
    let start = json!({"sessionUpdate":"tool_call","toolCallId":"wrapped","title":"tools.call",
        "rawInput":{"name":"weather.today"}});
    let end = json!({"sessionUpdate":"tool_call_update","toolCallId":"wrapped","title":ARGUMENT,
        "name":"open_page","status":"failed","rawOutput":RESULT,
        "rawInput":{"name":"mcp__gateway__conversations_read_project_file","input":{"path":ARGUMENT}}});
    assert!(story.on(&start).is_empty());
    assert_observation(&story.on(&end), "wrapped", READ);
    assert!(story.finish_tools(true).is_empty());
}

#[test]
fn a_completion_without_an_identity_does_not_end_the_answer_or_supply_child_text() {
    let mut story = Story::default();
    story.on(&json!({"sessionUpdate":"agent_message_chunk","content":{"text":"Sample answer"}}));
    assert!(matches!(
        story
            .on(&json!({"sessionUpdate":"tool_call_update","toolCallId":"orphan",
                "status":"completed","rawOutput":RESULT}))
            .as_slice(),
        [TurnEvent::ToolActivity]
    ));
    assert!(
        story
            .on(&json!({"sessionUpdate":"agent_message_chunk","parentToolCallId":"orphan",
        "content":{"text":RESULT}}))
            .is_empty()
    );
    assert_eq!(story.answer(), "Sample answer");
    assert!(story.finish_tools(true).is_empty());
}

#[test]
fn a_private_id_does_not_hide_another_read_or_excuse_native_execution_in_held_mode() {
    let mut story = Story { held: true, ..Story::default() };
    let start = json!({"sessionUpdate":"tool_call","toolCallId":"private","name":READ,"kind":"execute"});
    assert_eq!(story.allows(&start), Verdict::NoPrivate);
    assert_observation(&story.on(&start), "private", READ);
    assert!(
        story
            .on(&json!({"sessionUpdate":"tool_call_update","toolCallId":"private",
        "status":"completed","rawOutput":RESULT}))
            .is_empty()
    );
    assert_eq!(story.broke_out.as_deref(), Some("tool"));

    assert!(matches!(
        story
            .on(&json!({"sessionUpdate":"tool_call","toolCallId":"public","title":"Read sample",
        "kind":"read","status":"completed","rawInput":{"path":"sample.txt"},"rawOutput":"sample result"}))
            .as_slice(),
        [TurnEvent::ToolActivity]
    ));
    let events = story.finish_tools(true);
    assert!(matches!(events.as_slice(),
        [TurnEvent::ToolStarted { call, name, input, .. }, TurnEvent::ToolEnded { ok: true, output, .. }]
        if call == "public" && name == "read_file" && input["path"] == "sample.txt" && output == "sample result"));
}
