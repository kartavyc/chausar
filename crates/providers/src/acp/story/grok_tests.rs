use super::*;

fn work() -> PathBuf {
    PathBuf::from(if cfg!(windows) { r"C:\fictional-grok-work" } else { "/fictional-grok-work" })
}

fn grok() -> Story {
    Story { grok: true, network: true, roots: vec![work()], ..Story::default() }
}

#[test]
fn native_search_updates_show_live_progress_and_keep_one_transcript_step_per_call() {
    let mut story = grok();
    let web = json!({ "sessionUpdate": "tool_call", "toolCallId": "web", "title": "Search", "kind": "fetch",
        "status": "pending", "_meta": { "x.ai/tool": { "name": "web_search" } },
        "rawInput": { "query": "Juniper field notes", "debug": "private detail" } });
    assert_eq!(story.allows(&web), Verdict::Fetch);
    assert!(story.on(&web).is_empty());
    let running = json!({ "sessionUpdate": "tool_call_update", "toolCallId": "web", "status": "in_progress",
        "_meta": { "fixture/trace": true } });
    assert!(matches!(story.on(&running).as_slice(), [TurnEvent::ToolActivity, TurnEvent::Notice { text }]
        if text == "Grok is searching the web."));
    assert!(story.on(&running).is_empty());
    let x = json!({ "sessionUpdate": "tool_call", "toolCallId": "x", "title": "x_search", "kind": "search",
        "status": "in_progress", "rawInput": { "query": "Juniper observatory" } });
    assert!(
        matches!(story.on(&x).as_slice(), [TurnEvent::Notice { text }] if text == "Grok is searching X.")
    );
    let end = |id| {
        json!({ "sessionUpdate": "tool_call_update", "toolCallId": id,
        "status": "completed", "rawOutput": { "count": 2 } })
    };
    assert!(story.on(&end("x")).is_empty());
    assert!(story.on(&end("web")).is_empty());
    let saved = story.finish_tools(true);
    assert!(matches!(saved.as_slice(), [
        TurnEvent::ToolStarted { call: web, name: web_name, input, .. },
        TurnEvent::ToolEnded { call: web_end, ok: true, .. },
        TurnEvent::ToolStarted { call: x, name: x_name, .. },
        TurnEvent::ToolEnded { call: x_end, ok: true, .. },
    ] if web == "web" && web_end == web && web_name == "grok.web_search"
        && input == &json!({"query": "Juniper field notes"})
        && x == "x" && x_end == x && x_name == "grok.x_search"));
    assert!(story.answer().is_empty());
}

#[test]
fn native_search_display_does_not_change_permission_or_report_other_tools_as_grok() {
    let start = json!({ "sessionUpdate": "tool_call", "toolCallId": "one", "title": "web_search", "kind": "fetch",
        "status": "pending", "rawInput": { "query": "private fixture query" } });
    let update =
        |status| json!({ "sessionUpdate": "tool_call_update", "toolCallId": "one", "status": status });
    for (is_grok, network, held) in [(false, true, false), (true, false, false), (true, true, true)] {
        let mut story = Story { grok: is_grok, network, held, ..grok() };
        if is_grok {
            assert!(matches!(story.allows(&start), Verdict::No(_)));
        }
        assert!(story.on(&start).is_empty());
        assert!(matches!(story.on(&update("in_progress")).as_slice(), [TurnEvent::ToolActivity]));
        story.on(&update("completed"));
        let saved = story.finish_tools(true);
        if is_grok {
            assert!(saved.is_empty());
        } else {
            assert!(
                matches!(saved.as_slice(), [TurnEvent::ToolStarted { name, .. }, TurnEvent::ToolEnded { .. }]
                if name == "open_page")
            );
        }
    }
    let mut story = grok();
    story.on(&start);
    story.deny_tool("one", &start);
    assert!(matches!(story.on(&update("in_progress")).as_slice(), [TurnEvent::ToolActivity]));
    story.on(&update("completed"));
    assert!(story.finish_tools(true).is_empty());
}

#[test]
fn media_results_use_only_a_bounded_file_name_from_the_matching_call() {
    let mut story = grok();
    let image = json!({ "sessionUpdate": "tool_call", "toolCallId": "image", "title": "Make art",
        "kind": "other", "status": "in_progress", "_meta": { "x.ai/tool": { "name": "image_gen" } },
        "rawInput": { "prompt": "sensitive-prompt", "path": "sensitive-input.png" } });
    assert!(matches!(story.allows(&image), Verdict::Ask(_)));
    story.on(&image);
    story.on(&json!({ "sessionUpdate": "tool_call_update", "toolCallId": "video", "status": "completed",
        "rawOutput": { "type": "ReferenceToVideo", "path": "generations/clip.webm" } }));
    story.on(&json!({ "sessionUpdate": "tool_call", "toolCallId": "video", "title": "Make video",
        "status": "pending", "kind": "other" }));
    story.on(&json!({ "sessionUpdate": "tool_call_update", "toolCallId": "image", "status": "completed",
        "title": "Media ready", "_meta": { "fixture/trace": true },
        "rawOutput": { "path": work().join("generations").join("रूप.PNG"), "token": "sensitive-token" },
        "content": [
            { "type": "diff", "path": "/private/account.db", "newText": "sensitive-diff" },
            { "type": "content", "content": { "type": "image", "data": "sensitive-bytes", "mimeType": "image/png" } }
        ] }));
    let events = story.finish_tools(true);
    assert!(matches!(events.as_slice(), [
        TurnEvent::ToolStarted { name: image, input: Value::Null, .. },
        TurnEvent::ToolEnded { call: image_end, ok: true, output: image_output },
        TurnEvent::ToolStarted { name: video, input: Value::Null, .. },
        TurnEvent::ToolEnded { call: video_end, ok: true, output: video_output },
    ] if image == "grok.image_gen" && image_end == "image" && image_output == &json!({"file_name": "रूप.PNG"})
        && video == "grok.reference_to_video" && video_end == "video" && video_output == &json!({"file_name": "clip.webm"})));
    let saved = json!(events).to_string();
    for private in ["sensitive-", "fictional-grok-work", "generations/", "account.db"] {
        assert!(!saved.contains(private));
    }
}

#[test]
fn unsafe_missing_and_failed_media_never_fall_back_to_raw_payloads() {
    let elsewhere = work().with_file_name("fictional-other-work").join("hidden.png");
    for (path, status) in [
        (json!(elsewhere), "completed"),
        (json!("../private.png"), "completed"),
        (json!("%2e%2e/private.png"), "completed"),
        (json!("https://example.invalid/private.png"), "completed"),
        (json!("file:///private.png"), "completed"),
        (json!("image.png?signature=private"), "completed"),
        (json!("image.png/"), "completed"),
        (json!("image.svg"), "completed"),
        (json!("image\u{202e}.png"), "completed"),
        (json!(format!("{}.png", "a".repeat(161))), "completed"),
        (Value::Null, "completed"),
        (json!("unused.png"), "failed"),
    ] {
        let mut story = grok();
        story.on(&json!({ "sessionUpdate": "tool_call", "toolCallId": "media", "title": "image_edit",
            "kind": "other", "status": status, "rawOutput": { "path": path, "error": "private detail" } }));
        assert!(matches!(story.finish_tools(true).as_slice(), [
            TurnEvent::ToolStarted { name, .. }, TurnEvent::ToolEnded { output, ok, .. },
        ] if name == "grok.image_edit" && output == &json!({"file_name": null}) && *ok == (status == "completed")));
    }
}

#[test]
fn mcp_and_private_tool_identities_take_precedence_over_grok_metadata() {
    let mut story = grok();
    story.on(&json!({ "sessionUpdate": "tool_call", "toolCallId": "wrapped", "title": "tools.call",
        "kind": "other", "status": "completed", "rawInput": { "name": "files.get", "input": {} },
        "_meta": { "x.ai/tool": { "name": "image_gen" } }, "rawOutput": { "path": "sample.png" } }));
    assert!(matches!(story.on(&json!({ "sessionUpdate": "tool_call", "toolCallId": "private",
        "title": "conversations.read_project_file", "kind": "other", "status": "in_progress",
        "_meta": { "x.ai/tool": { "name": "web_search" } } })).as_slice(),
        [TurnEvent::ToolStarted { name, input: Value::Null, .. }] if name == "conversations.read_project_file"));
    assert_eq!(story.allows(&json!({"toolCallId": "private"})), Verdict::NoPrivate);
    assert!(matches!(story.finish_tools(true).as_slice(), [
        TurnEvent::ToolStarted { name, .. }, TurnEvent::ToolEnded { output, .. },
    ] if name == "tools.call" && output == &json!({"path": "sample.png"})));
}
