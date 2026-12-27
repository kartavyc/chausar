use super::*;

#[tokio::test]
async fn one_view_one_run_and_a_fresh_outline() {
    let Some(k) = kernel().await else { return };
    let (base, _, seen) = fixture::serve().await;
    fixture::known(&k, &base);
    let agent = testkit::agent(&k, "agent_a");
    let tab = open(&agent, &format!("{base}/form")).await;
    let s = snap(&agent, &tab).await;
    assert!(s["snapshot_id"].is_string(), "{s}");
    let input = json!({"tab":tab, "snapshot_id":s["snapshot_id"], "snapshot":true,"steps":[
        {"do":"type","ref":find(&s,"textbox","Your name"),"text":"Asha"},
        {"do":"type","ref":find(&s,"textbox","Message"),"text":"नमस्ते"},
        {"do":"select","ref":find(&s,"combobox","Topic"),"values":["Support"]},
        {"do":"wait","text":"Your name"}
    ]});
    let preview = k.ops().get("browser.run_steps").unwrap().shown(&agent, &input).await;
    assert!(preview.iter().any(|line| line.label == "Step 1" && line.text.contains("Your name")));
    assert!(preview.iter().any(|line| line.written && line.text == "नमस्ते"));
    assert!(preview.iter().all(|line| !line.text.contains(s["snapshot_id"].as_str().unwrap())));
    for caller in [testkit::owner(&k), testkit::agent(&k, "other")] {
        caller.call("browser.run_steps", input.clone()).await.unwrap_err();
    }
    let result = agent.call("browser.run_steps", input.clone()).await.unwrap();
    assert_eq!(result["completed"], 4, "{result}");
    assert_eq!(result["status"], "finished");
    assert_eq!(result["page"]["snapshot"]["untrusted"], true);
    assert!(result["page"]["snapshot_id"].is_string());
    assert_ne!(s["snapshot_id"], result["page"]["snapshot_id"]);
    assert_eq!(agent.call("browser.run_steps", input).await.unwrap_err().code, Code::Conflict);
    assert!(seen.all().iter().all(|x| !x.starts_with("submit")));
    stop(&k).await;
}

#[tokio::test]
async fn approval_is_for_one_action_without_repeating_previous_steps() {
    let Some(k) = kernel().await else { return };
    let (base, _, seen) = fixture::serve().await;
    fixture::known(&k, &base);
    let agent = testkit::agent(&k, "agent_a");
    let owner = testkit::owner(&k);
    let tab = open(&agent, &format!("{base}/form")).await;
    let s = snap(&agent, &tab).await;
    let name = find(&s, "textbox", "Your name");
    let input = json!({"tab":tab,"snapshot_id":s["snapshot_id"],"steps":[
        {"do":"type","ref":name,"text":"Asha"},
        {"do":"click","ref":find(&s,"button","Send message")},
        {"do":"type","ref":name,"text":"Should never run"}
    ]});
    let error = agent.call("browser.run_steps", input.clone()).await.unwrap_err();
    assert_eq!(error.code, Code::ApprovalRequired, "{error:?}");
    let data = error.data.unwrap();
    assert_eq!(data["completed"], 1);
    assert_eq!(data["stopped_step"], 2);
    assert_eq!(data["retry_sequence"], false);
    let approval = owner.call("approvals.get", json!({"id":data["approval_id"]})).await.unwrap();
    assert_eq!(approval["tool"], "browser.send");
    assert_eq!(agent.call("browser.run_steps", input).await.unwrap_err().code, Code::Conflict);
    assert!(seen.all().iter().all(|x| !x.starts_with("submit")));
    stop(&k).await;
}

#[tokio::test]
async fn reject_unknown_actions_and_refs_before_acting_and_stop_at_navigation() {
    let Some(k) = kernel().await else { return };
    let (base, _, _) = fixture::serve().await;
    fixture::known(&k, &base);
    let agent = testkit::agent(&k, "agent_a");
    let tab = open(&agent, &format!("{base}/")).await;
    let s = snap(&agent, &tab).await;
    let contact = find(&s, "link", "Contact");
    let click = json!({"do":"click","ref":contact});
    for steps in [
        json!([click, {"do":"click","ref":"e999999"}]),
        json!([click, {"do":"evaluate","text":"no"}]),
        json!([click, {"do":"click","ref":contact,"target":{"name":"bad"}}]),
        json!([]),
        json!(vec![click.clone(); 17]),
    ] {
        agent
            .call("browser.run_steps", json!({"tab":tab,"snapshot_id":s["snapshot_id"],"steps":steps}))
            .await
            .unwrap_err();
    }
    let input = json!({"tab":tab,"snapshot_id":s["snapshot_id"],"steps":[click,click]});
    let result = agent.call("browser.run_steps", input).await.unwrap();
    assert_eq!(result["completed"], 1);
    assert_eq!(result["status"], "tab_changed");
    assert!(snap(&agent, &tab).await["url"].as_str().unwrap().ends_with("/form"));
    stop(&k).await;
}

#[tokio::test]
async fn a_failed_wait_and_a_handoff_both_invalidate_the_view() {
    let Some(k) = kernel().await else { return };
    let (base, _, _) = fixture::serve().await;
    fixture::known(&k, &base);
    let agent = testkit::agent(&k, "agent_a");
    let owner = testkit::owner(&k);
    let tab = open(&agent, &format!("{base}/")).await;
    let s = snap(&agent, &tab).await;
    let mut input = json!({"tab":tab,"snapshot_id":s["snapshot_id"],"steps":[
        {"do":"scroll","dy":20},
        {"do":"wait","text":"never present","timeout_ms":30},
        {"do":"click","ref":find(&s,"link","Contact")}
    ]});
    let error = agent.call("browser.run_steps", input.clone()).await.unwrap_err();
    assert_eq!(error.data.unwrap()["completed"], 1);
    assert_eq!(agent.call("browser.run_steps", input.clone()).await.unwrap_err().code, Code::Conflict);
    let fresh = snap(&agent, &tab).await;
    assert_eq!(fresh["url"], s["url"]);
    input["snapshot_id"] = fresh["snapshot_id"].clone();
    owner.call("browser.take", json!({"tab":tab})).await.unwrap();
    assert_eq!(agent.call("browser.run_steps", input.clone()).await.unwrap_err().code, Code::NotAllowedNow);
    owner.call("browser.hand_back", json!({"tab":tab})).await.unwrap();
    assert_eq!(agent.call("browser.run_steps", input).await.unwrap_err().code, Code::Conflict);
    stop(&k).await;
}
