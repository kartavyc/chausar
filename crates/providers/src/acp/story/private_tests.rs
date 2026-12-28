use super::*;

const READ: &str = "conversations.read_project_file";
const LIST: &str = "conversations.list_project_folder";
const DISCOVER: &str = "conversations.project_folders";
const ARGUMENT: &str = "sample-private-path.txt";
const RESULT: &str = "sample-private-content";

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
    assert!(story.finish_tools().is_empty());
}

#[test]
fn an_unlabelled_completion_and_partial_wrapper_are_hidden_until_the_name_arrives() {
    let mut story = Story::default();
    for update in [
        json!({"sessionUpdate":"tool_call_update","toolCallId":"wrapped","status":"failed","rawOutput":RESULT}),
        json!({"sessionUpdate":"tool_call","toolCallId":"wrapped","kind":"read","title":"tools_call (chausar MCP Server)",
            "rawInput":"{\"input\":\"sample-private-path.txt"}),
    ] {
        assert!(story.on(&update).is_empty());
    }
    let update = json!({"sessionUpdate":"tool_call_update","toolCallId":"wrapped",
        "rawInput":json!({"name":"chausar_conversations_read_project_file","input":{"path":ARGUMENT}}).to_string()});
    assert_observation(&story.on(&update), "wrapped", READ);
    assert!(story.finish_tools().is_empty());
}

#[test]
fn an_error_update_can_identify_a_call_previously_reported_as_a_generic_read() {
    let mut story = Story::default();
    for update in [
        json!({"sessionUpdate":"tool_call","toolCallId":"read","title":ARGUMENT,"kind":"read",
            "rawInput":{"path":ARGUMENT}}),
        json!({"sessionUpdate":"tool_call_update","toolCallId":"read","status":"failed","rawOutput":RESULT}),
    ] {
        assert!(story.on(&update).is_empty());
    }
    let update = json!({"sessionUpdate":"tool_call_update","toolCallId":"read","status":"failed",
        "name":"chausar.conversations.read_project_file","rawOutput":RESULT});
    assert_observation(&story.on(&update), "read", READ);
    assert!(story.finish_tools().is_empty());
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
    let permission = json!({"toolCallId":"wrapped","rawInput":{"name":LIST,"input":{"path":ARGUMENT}}});
    assert_eq!(story.allows(&permission), Verdict::NoPrivate);
    assert_observation(
        &story.private_permission(&permission).into_iter().collect::<Vec<_>>(),
        "wrapped",
        LIST,
    );
    assert!(story.finish_tools().is_empty());
}

#[test]
fn a_completion_without_an_identity_does_not_end_the_answer_or_supply_child_text() {
    let mut story = Story::default();
    story.on(&json!({"sessionUpdate":"agent_message_chunk","content":{"text":"Sample answer"}}));
    assert!(
        story
            .on(&json!({"sessionUpdate":"tool_call_update","toolCallId":"orphan",
        "status":"completed","rawOutput":RESULT}))
            .is_empty()
    );
    assert!(
        story
            .on(&json!({"sessionUpdate":"agent_message_chunk","parentToolCallId":"orphan",
        "content":{"text":RESULT}}))
            .is_empty()
    );
    assert_eq!(story.answer(), "Sample answer");
    assert!(story.finish_tools().is_empty());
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

    assert!(
        story
            .on(&json!({"sessionUpdate":"tool_call","toolCallId":"public","title":"Read sample",
        "kind":"read","status":"completed","rawInput":{"path":"sample.txt"},"rawOutput":"sample result"}))
            .is_empty()
    );
    let events = story.finish_tools();
    assert!(matches!(events.as_slice(),
        [TurnEvent::ToolStarted { call, name, input, .. }, TurnEvent::ToolEnded { ok: true, output, .. }]
        if call == "public" && name == "read_file" && input["path"] == "sample.txt" && output == "sample result"));
}
