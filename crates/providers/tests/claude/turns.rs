use super::*;

fn heard(p: &Place) -> Value {
    serde_json::from_str::<Value>(&std::fs::read_to_string(p.dir.path().join("heard")).unwrap()).unwrap()
        ["message"]["content"].clone()
}

fn args(log: &Value, flag: &str) -> Vec<String> {
    log["args"]
        .as_array()
        .unwrap()
        .windows(2)
        .filter(|pair| pair[0] == flag)
        .map(|pair| pair[1].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn stable_instructions_stay_out_of_history_across_resume_compact_and_replay() {
    let p = Place::new();
    let profile = "Profile A\nKeep these rules private.";
    let mut session = None;
    let mut files = std::collections::HashSet::new();
    for (i, instructions) in [profile, profile, "Profile B", "", "Profile C"].into_iter().enumerate() {
        let (mut req, _keep) = request(&format!("Message {i}"), &p.work(), Tools::none());
        req.system = instructions.into();
        req.own_tools = false;
        req.session = session;
        req.history.push(Past { from_agent: false, text: "Previous words".into() });
        let end = p.claude("shaped").turn(req, collect().0).await.unwrap();
        session = end.session;
        let log = p.log(i);
        assert_eq!(log["system"], instructions);
        assert_eq!(args(&log, "--system-prompt-snapshot"), ["off"]);
        assert_eq!(args(&log, "--resume"), if i == 0 { vec![] } else { vec![SESSION] });
        assert_eq!(args(&log, "--tools"), [""]);
        assert!(args(&log, "--add-dir").is_empty());
        let paths = args(&log, "--append-system-prompt-file");
        assert_eq!(paths.len(), usize::from(!instructions.is_empty()));
        for file in paths {
            assert!(!Path::new(&file).exists());
            assert!(files.insert(file));
        }
        assert!(!log["args"].to_string().contains("Profile"));
        let sent = heard(&p);
        assert!(!sent.to_string().contains("Profile"));
        assert_eq!(sent.to_string().matches("Previous words").count(), usize::from(i == 0));
        assert_eq!(sent.as_array().unwrap().last().unwrap()["text"], format!("Message {i}"));
        if i == 1 {
            assert_eq!(end.usage.cached_tokens, 0, "the same cumulative reads must not count twice");
        }
    }
    p.put(
        "compact",
        &json!({"notices":[{"type":"system","subtype":"compact_boundary","session_id":SESSION}],"result":{}})
            .to_string(),
    );
    let compacted = p.claude("compact").compact(&session.unwrap()).await.unwrap().unwrap();
    let log = p.log(5);
    assert!(args(&log, "--append-system-prompt-file").is_empty());
    assert_eq!(args(&log, "--system-prompt-snapshot"), ["off"]);
    assert!(args(&log, "--json-schema").is_empty());
    assert_eq!(heard(&p), json!([{"type":"text","text":"/compact"}]));

    // A missing session is replayed from the caller's history, with only current instructions.
    let (mut req, _keep) = request("Next", &p.work(), Tools::none());
    req.session = Some(compacted);
    req.system = profile.into();
    req.history.push(Past { from_agent: true, text: "Earlier answer".into() });
    req.output_schema = Some(shape());
    p.put("answer", r#"{"structured_output":{"n":4}}"#);
    let end = p.claude("lost-workflow").turn(req, collect().0).await.unwrap();
    assert_eq!(end.data, Some(json!({"n":4})));
    assert_eq!(args(&p.log(6), "--resume"), [SESSION]);
    assert!(args(&p.log(7), "--resume").is_empty());
    for i in [6, 7] {
        assert_eq!(p.log(i)["system"], profile);
        assert_eq!(args(&p.log(i), "--append-system-prompt-file").len(), 1);
    }
    let sent = heard(&p).to_string();
    assert_eq!(sent.matches("Earlier answer").count(), 1);
    assert!(!sent.contains("Profile"));
}

fn shape() -> Value {
    json!({"$schema":"https://json-schema.org/draft/2020-12/schema",
        "type":"object","required":["n"],"properties":{"n":{"type":"integer","maximum":5}},
        "additionalProperties":false})
}

#[tokio::test]
async fn only_the_validated_terminal_answer_can_reach_a_workflow() {
    for (answer, expected) in [
        (json!({"structured_output":{"n":4},"result":"{\"n\":5}"}), Some(4)),
        (json!({"result":"{\"n\":5}","user_message_uuid":null,"user_message_uuids":null}), Some(5)),
        (json!({"result":"```json\n{\"n\":4}\n```"}), Some(4)),
        (json!({"structured_output":{"n":6},"result":"{\"n\":4}"}), None),
        (json!({"structured_output":null,"result":"{\"n\":4}"}), None),
        (json!({"structured_output":{"n":4,"extra":true}}), None),
        (json!({"structured_output":{"n":"4"}}), None),
        (json!({"result":"{\"n\":4} {\"n\":5}"}), None),
        (json!({"result":"[{\"n\":4}"}), None),
        (json!({}), None),
        (
            json!({"subtype":"error_max_structured_output_retries","is_error":true,
                "structured_output":{"n":4},"result":"{\"n\":5}"}),
            None,
        ),
    ] {
        let p = Place::new();
        p.put("answer", &answer.to_string());
        let (mut req, _keep) = request("Count", &p.work(), Tools::none());
        req.own_tools = false;
        req.output_schema = Some(shape());
        let (tx, mut rx) = tokio::sync::mpsc::channel(32);
        let end = p.claude("workflow").turn(req, tx).await.unwrap();
        let data = expected.map(|n| json!({"n":n}));
        assert_eq!(end.data, data, "{answer}");
        assert_eq!(end.text, data.map(|d| d.to_string()).unwrap_or_default());
        assert_eq!(end.usage.cached_tokens, 500);
        assert!(end.session.is_some() && !p.has("run1"));
        while let Some(event) = rx.recv().await {
            assert!(
                !matches!(
                    event,
                    TurnEvent::Text { .. } | TurnEvent::TextDelta { .. } | TurnEvent::ToolStarted { .. }
                ),
                "{event:?}"
            );
        }
        let log = p.log(0);
        let schemas = args(&log, "--json-schema");
        assert_eq!(schemas.len(), 1);
        let mut wanted = shape();
        wanted.as_object_mut().unwrap().remove("$schema");
        assert_eq!(serde_json::from_str::<Value>(&schemas[0]).unwrap(), wanted);
        assert_eq!(args(&log, "--tools"), [""]);
        assert_eq!(args(&log, "--permission-mode"), ["default"]);
        assert_eq!(heard(&p), json!([{"type":"text","text":"Count"}]));
    }
}

#[tokio::test]
async fn stale_workflow_results_and_provider_failures_are_not_format_misses() {
    let p = Place::new();
    let (mut req, _keep) = request("Count", &p.work(), Tools::none());
    req.output_schema = Some(shape());
    let err = p.claude("uncorrelated").turn(req, collect().0).await.unwrap_err();
    assert_eq!(err.data.unwrap()["reason"], "protocol");
    for (extra, code) in [
        (json!({"session_id":"old"}), Code::Unavailable),
        (json!({"user_message_uuids":["stale"],"user_message_uuid":"stale"}), Code::Unavailable),
        (json!({"user_message_uuids":[]}), Code::Unavailable),
        (
            json!({"subtype":"error_max_structured_output_retries","is_error":true,"api_error_status":401}),
            Code::AuthRequired,
        ),
    ] {
        let p = Place::new();
        let mut result = json!({"structured_output":{"n":4}});
        result.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        p.put("answer", &result.to_string());
        let (mut req, _keep) = request("Next", &p.work(), Tools::none());
        req.output_schema = Some(shape());
        req.session = Some(format!("{SESSION}@chausar#0.0.0.0"));
        let error = p.claude("workflow").turn(req, collect().0).await.unwrap_err();
        assert_eq!(error.code, code);
        assert!(!p.has("run1"));
    }
}

#[tokio::test]
async fn only_a_turn_needing_a_file_opens_the_temporary_folder() {
    let p = Place::new();
    p.put("note", "private attachment");
    let path = p.dir.path().join("note");
    let file = Input::File { path: path.clone(), mime: "text/plain".into(), name: "note".into() };
    let (mut req, steer) = request("First", &p.work(), Tools::none());
    req.input.push(Input::Image { path: path.clone(), mime: "image/png".into() });
    steer.send(vec![Input::Text { text: "Also read this".into() }, file]).await.unwrap();
    let mut receipts = None;
    let end = p.claude("shaped").turn_tracked(req, collect().0, &mut receipts).await.unwrap();
    assert!(args(&p.log(0), "--add-dir").is_empty());
    assert_eq!(heard(&p)[1]["type"], "image");
    assert!(!receipts.unwrap().confirmed(0));
    assert_eq!(end.leftover.len(), 2);
    let (mut req, _keep) = request("Next", &p.work(), Tools::none());
    req.input = end.leftover;
    req.session = end.session;
    p.claude("shaped").turn(req, collect().0).await.unwrap();
    let log = p.log(1);
    let dirs = args(&log, "--add-dir");
    assert_eq!(dirs.len(), 1);
    assert_eq!(log["given"][0][1], "private attachment");
    assert_eq!(heard(&p)[0]["text"], "Also read this");
    assert!(heard(&p)[1]["text"].as_str().unwrap().contains(&dirs[0]));
    assert!(!Path::new(&dirs[0]).exists() && path.exists());
}
