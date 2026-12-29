use super::*;

const ROOT: &str = "fixture-root-session";
const CHILD: &str = "private-child-session";
const PARENT_TOOL: &str = "private-parent-tool";

fn start() -> Value {
    json!({
        "sessionUpdate": "tool_call", "toolCallId": PARENT_TOOL,
        "title": "subagent", "kind": "other", "status": "in_progress",
        "rawInput": {"description": "private-description", "prompt": "private-prompt", "agent": "explore"}
    })
}

fn launched() -> Value {
    json!({
        "sessionUpdate": "tool_call_update", "toolCallId": PARENT_TOOL, "status": "completed",
        "rawOutput": {"output": "private-output", "metadata": {"status": "running", "sessionID": CHILD}}
    })
}

fn notice(kind: Value) -> Value {
    let mut params = json!({
        "rootSessionId": ROOT, "parentSessionId": ROOT, "childSessionId": CHILD,
        "depth": 1, "title": "private-description"
    });
    params.as_object_mut().unwrap().extend(kind.as_object().unwrap().clone());
    params
}

fn status(status: &str) -> Value {
    notice(json!({"type": "status", "status": status}))
}

fn tool(id: &str) -> Value {
    notice(json!({"type": "update", "update": {
        "sessionUpdate": "tool_call", "toolCallId": id, "kind": "execute", "status": "pending",
        "title": "private-command", "rawInput": {"command": "private-argument"}
    }}))
}

fn assert_report(event: TurnEvent, status: &str, calls: u32) -> Value {
    let event = json!(event);
    assert_eq!(event["type"], "helper");
    assert_eq!(
        event["report"],
        json!({"provider": "acp", "status": status, "calls": calls, "role": null, "actions": []})
    );
    assert!(!event.to_string().contains("private-"), "{event}");
    event["call"].clone()
}

#[test]
fn opencode_sends_live_progress_and_keeps_the_same_private_row_on_interruption() {
    let mut story = Story { opencode: true, ..Story::default() };
    assert!(matches!(story.on(&start()).as_slice(), [TurnEvent::ToolActivity]));
    assert!(story.child_update(ROOT, &status("created")).is_none());
    assert!(story.child_update(ROOT, &tool("private-early-tool")).is_none());

    let mut launch = story.on(&launched());
    assert_eq!(launch.len(), 1);
    let row = assert_report(launch.pop().unwrap(), "running", 1);
    assert!(story.on(&launched()).is_empty());

    let mut foreign = status("completed");
    foreign["rootSessionId"] = "other-root-session".into();
    assert!(story.child_update(ROOT, &foreign).is_none());
    let mut nested = tool("private-nested-tool");
    nested["depth"] = 2.into();
    assert!(story.child_update(ROOT, &nested).is_none());
    let child_words = notice(json!({"type": "update", "update": {
        "sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "private-result"}
    }}));
    assert!(story.child_update(ROOT, &child_words).is_none());
    assert!(story.answer().is_empty());

    let live = story.child_update(ROOT, &tool("private-live-tool")).unwrap();
    assert_eq!(assert_report(live, "running", 2), row);
    let repeat = notice(json!({"type": "update", "update": {
        "sessionUpdate": "tool_call_update", "toolCallId": "private-live-tool", "status": "completed"
    }}));
    assert!(story.child_update(ROOT, &repeat).is_none());
    let stop = story.child_update(ROOT, &status("interrupted")).unwrap();
    assert_eq!(assert_report(stop, "stopped", 2), row);
    assert!(story.child_update(ROOT, &status("completed")).is_none());
    assert!(story.child_update(ROOT, &tool("private-late-tool")).is_none());
    assert!(story.finish_tools(false).is_empty());
}

#[test]
fn opencode_hides_unlinked_and_declined_children() {
    let mut story = Story { opencode: true, ..Story::default() };
    assert!(story.child_update(ROOT, &status("created")).is_none());
    assert!(story.child_update(ROOT, &tool("private-early-tool")).is_none());
    story.on(&start());
    story.review_helper_launch(PARENT_TOOL);
    assert!(story.on(&launched()).is_empty());
    story.deny_tool(PARENT_TOOL, &start());
    assert!(story.on(&launched()).is_empty());
    assert!(story.child_update(ROOT, &status("failed")).is_none());
    assert!(story.finish_tools(true).is_empty());
}

#[test]
fn opencode_accepts_child_status_after_the_launch_metadata() {
    let mut story = Story { opencode: true, ..Story::default() };
    story.on(&start());
    let launch = story.on(&launched()).pop().unwrap();
    let row = assert_report(launch, "running", 0);
    assert!(story.child_update(ROOT, &status("created")).is_none());
    let complete = story.child_update(ROOT, &status("completed")).unwrap();
    assert_eq!(assert_report(complete, "done", 0), row);
    assert!(story.child_update(ROOT, &status("running")).is_none());
    assert!(story.finish_tools(true).is_empty());
}

#[test]
fn opencode_late_child_updates_cannot_reopen_a_previous_turn() {
    let mut story = Story { opencode: true, ..Story::default() };
    assert!(story.child_update(ROOT, &tool("private-late-tool")).is_none());
    assert!(story.child_update(ROOT, &status("completed")).is_none());
    assert!(story.finish_tools(true).is_empty());
}

#[test]
fn opencode_review_releases_only_attributed_activity_and_safe_action_categories() {
    let mut story = Story { opencode: true, ..Story::default() };
    story.on(&start());
    story.review_helper_launch(PARENT_TOOL);
    assert!(story.on(&launched()).is_empty());
    let row = assert_report(story.finish_helper_review(PARENT_TOOL).unwrap(), "running", 0);
    let mut action = tool("private-tool");
    assert_eq!(assert_report(story.child_update(ROOT, &action).unwrap(), "running", 1), row);
    action["update"]["status"] = "in_progress".into();
    let live = json!(story.child_update(ROOT, &action).unwrap());
    assert_eq!(live["call"], row);
    assert_eq!(live["report"]["actions"], json!(["command"]));
    assert!(!live.to_string().contains("private"));
    assert!(story.child_update(ROOT, &action).is_none());
    let failed = json!(story.child_update(ROOT, &status("failed")).unwrap());
    assert_eq!(failed["call"], row);
    assert_eq!(failed["report"]["status"], "failed");
    assert_eq!(failed["report"]["calls"], 1);
    assert!(story.finish_tools(false).is_empty());
}

#[test]
fn acp_requires_delivered_permission_for_live_progress() {
    let mut story = Story::default();
    story.on(&start());
    story.review_helper_launch(PARENT_TOOL);
    let mut action = tool("private-tool")["update"].clone();
    action["parentToolCallId"] = PARENT_TOOL.into();
    action["status"] = "in_progress".into();
    assert!(story.on(&action).is_empty());
    let live = json!(story.finish_helper_review(PARENT_TOOL).unwrap());
    assert_eq!(live["report"]["actions"], json!(["command"]));
    assert_eq!(live["report"]["provider"], "acp");
    assert_eq!(live["report"]["role"], "explore");
    assert!(!live.to_string().contains("private"));
    assert!(story.on(&action).is_empty());
    let failed = json!(story.on(&json!({"sessionUpdate":"tool_call_update","toolCallId":PARENT_TOOL,
        "status":"failed","rawOutput":"private-output"})));
    assert_eq!(failed[0]["call"], live["call"]);
    assert_eq!(failed[0]["report"]["status"], "failed");
    assert!(!failed.to_string().contains("private"));
    assert!(story.finish_tools(false).is_empty());

    let mut denied = Story::default();
    denied.on(&start());
    denied.review_helper_launch(PARENT_TOOL);
    assert!(denied.on(&action).is_empty());
    denied.deny_tool(PARENT_TOOL, &start());
    assert!(denied.finish_helper_review(PARENT_TOOL).is_none());
    assert!(denied.on(&action).is_empty());
    assert!(denied.finish_tools(true).is_empty());
}

#[test]
fn a_helper_renamed_by_a_late_update_never_falls_back_to_raw_output() {
    let mut story = Story::default();
    story.on(&start());
    let renamed = json!({"sessionUpdate":"tool_call_update","toolCallId":PARENT_TOOL,
        "title":"tools.call","status":"completed","rawInput":{"name":"files.list"},
        "rawOutput":"private-output"});
    assert!(story.on(&renamed).is_empty());
    assert!(story.finish_tools(true).is_empty());
}
