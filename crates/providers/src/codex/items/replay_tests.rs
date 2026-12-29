use super::*;

#[test]
fn replayed_and_misrouted_events_cannot_finish_or_reopen_work() {
    let mut map = Mapper::of("live");
    for end in [
        json!({"turn":{"status":"completed"}}),
        json!({"turnId":"live","turn":{"id":"old","status":"completed"}}),
    ] {
        assert_eq!(map.on("turn/completed", &end).1, None);
    }
    let call = json!({"turnId":"live","itemId":"tool","item":{"id":"tool","type":"mcpToolCall","status":"completed"}});
    assert_eq!(map.on("item/started", &call).0.len(), 1);
    assert!(map.on("item/started", &call).0.is_empty());
    assert_eq!(map.on("item/completed", &call).0.len(), 1);
    assert!(map.on("item/started", &call).0.is_empty());
    assert!(map.on("item/completed", &call).0.is_empty());
    assert!(map.on("item/mcpToolCall/progress", &call).0.is_empty());
    assert_eq!(map.trace.returned, 1);
    assert!(map.trace.open.is_empty());
    let end = json!({"turn":{"id":"live","status":"completed","items":[
        {"id":"progress","type":"agentMessage","text":"Working","phase":"commentary"}]}});
    assert!(map.on("turn/completed", &end).0.is_empty());
    assert!(map.answer.is_empty());
}

#[test]
fn count_equal_sized_requests_once_each_without_charging_past_history() {
    let mut map = Mapper::of("live");
    for total in [1000, 1000, 1011, 1000] {
        map.on(
            "thread/tokenUsage/updated",
            &json!({"turnId":"live","tokenUsage":{
            "modelContextWindow": 500,"total":{"totalTokens":total},
            "last":{"inputTokens":10,"cachedInputTokens":6,"outputTokens":1,"totalTokens":11}}}),
        );
    }
    assert_eq!(map.usage.input_tokens, 20);
    assert_eq!(map.usage.cached_tokens, 12);
    assert_eq!(map.usage.output_tokens, 2);
    assert_eq!(map.usage.context_tokens, Some(11));
    assert_eq!(map.usage.context_window, Some(500));
}

#[test]
fn helper_snapshot_recovers_missed_updates_even_on_parent_error() {
    let mut map = Mapper::of("live");
    let spawn = json!({"id":"private-call","type":"collabAgentToolCall","tool":"spawnAgent",
        "status":"completed","receiverThreadIds":["private-child"],"prompt":"private-prompt"});
    let wait = json!({"id":"wait","type":"collabAgentToolCall","tool":"wait","status":"completed",
        "agentsStates":{"private-child":{"status":"errored","message":"private-result"},
                        "other":{"status":"completed"}}});
    let end = json!({"turn":{"id":"live","status":"failed","items":[spawn,wait]}});
    let (events, finish) = map.on("turn/completed", &end);
    assert!(matches!(finish, Some(Finish::Failed(_))));
    let saved = json!(events);
    assert_eq!(events.len(), 2);
    assert_eq!(saved[0]["report"]["status"], "launched");
    assert_eq!(saved[1]["report"]["status"], "failed");
    assert_eq!(saved[1]["call"], saved[0]["call"]);
    assert!(!saved.to_string().contains("private"));
    assert!(map.on("turn/completed", &end).0.is_empty());
    assert!(map.on("item/started", &json!({"turnId":"live","item":spawn})).0.is_empty());
    assert!(!map.resumable());
}
