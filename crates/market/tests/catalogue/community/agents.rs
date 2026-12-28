use super::{Code, Ctx, Desk, Value, json, ok, other, revision, submit};

async fn procedure(c: &Ctx, name: &str, body: &str) -> Value {
    ok(c, "skills.save", json!({"name":name,"description":"Review a brief.","body":body})).await
}

async fn prompt(c: &Ctx, agent: &Value, words: &str, paused: bool) -> Value {
    ok(
        c,
        "routines.save",
        json!({
            "title":"Friday review","schedule":{"cron":"15 17 * * 5"},
            "do":{"agent_id":agent,"prompt":words},"paused":paused,"quiet":true,"catch_up":"skip"
        }),
    )
    .await
}

async fn draft(d: &Desk) -> Value {
    let skill = procedure(&d.c, "brief-check", "Check the proposed next step.").await;
    let omit = procedure(&d.c, "other-check", "Omitted skill marker.").await;
    let a = d
        .ok(
            "agents.create",
            json!({
                "name":"Brief editor","instructions":"Use @brief-check for project briefs.",
                "tools":["objects.query"],"skills":[skill["id"],omit["id"]],"autonomy":"suggest",
                "wait_for_ai":true,"plan_first":true,"budget":{"turns":3},"network":true
            }),
        )
        .await;
    let r = prompt(&d.c, &a["id"], "Review this week's briefs.", true).await;
    prompt(&d.c, &a["id"], "Omitted routine marker.", true).await;
    json!({"kind":"agent","item":a["id"],"version":"1.0.0","changes":"Brief review",
        "skill_ids":[skill["id"]],"routine_ids":[r["id"]]})
}

async fn publish(c: &Ctx, buyer: &Ctx, draft: &Value) -> (Value, Value) {
    let pending = submit(c, draft).await;
    let review = ok(buyer, "market.review_files", revision(&pending)).await;
    ok(buyer, "market.review", json!({"revision":revision(&pending),"decision":"approve"})).await;
    let mut request = json!({"source":pending["source"],"kind":"agent","id":pending["package_id"]});
    let page = ok(buyer, "market.get", request.clone()).await;
    assert_eq!(page["about"]["files"], review["files"]);
    request["content"] = page["content"].clone();
    (pending, request)
}

#[tokio::test]
async fn a_reviewed_release_installs_only_selected_drafts_and_paused_prompts_once() {
    let d = Desk::new().await;
    let draft = draft(&d).await;
    let buyer = other(&d, "Receiving desk").await;
    let preview = d.ok("market.share_preview", draft.clone()).await;
    let raw = preview["files"].to_string();
    for omitted in [
        d.c.workspace().unwrap(),
        draft["item"].as_str().unwrap(),
        draft["skill_ids"][0].as_str().unwrap(),
        draft["routine_ids"][0].as_str().unwrap(),
        "Omitted skill marker",
        "Omitted routine marker",
        "network",
        "provider_id",
        "conversation_id",
    ] {
        assert!(!raw.contains(omitted), "{omitted}");
    }
    let template: Value = serde_json::from_str(preview["files"]["template.json"].as_str().unwrap()).unwrap();
    assert_eq!(template["skills"][0]["body"], "Check the proposed next step.");
    assert_eq!(template["routines"][0]["paused"], true);
    let (pending, request) = publish(&d.c, &buyer, &draft).await;
    assert_eq!(pending["fingerprint"], preview["fingerprint"]);
    assert_eq!(ok(&buyer, "routines.list", json!({})).await, json!([]));
    let installed = ok(&buyer, "market.install", request.clone()).await;
    let items = &installed["items"];
    assert_eq!(items.as_array().unwrap().len(), 3);
    let agent = ok(&buyer, "agents.get", json!({"id":items[0]["id"]})).await;
    let skill = ok(&buyer, "skills.get", json!({"id":items[1]["id"]})).await;
    let routine = ok(&buyer, "routines.get", json!({"id":items[2]["id"]})).await;
    assert_ne!(agent["id"], draft["item"]);
    assert_eq!(agent["skills"], json!([skill["id"]]));
    assert_eq!(agent["tools"], json!(["objects.query"]));
    assert_eq!(agent["autonomy"], "suggest");
    assert_eq!(agent["budget"]["turns"], 3);
    assert_eq!(agent["plan_first"], true);
    assert_eq!(agent["wait_for_ai"], true);
    assert_eq!(agent["network"], false);
    assert_ne!(skill["id"], draft["skill_ids"][0]);
    assert_eq!(skill["state"], "draft");
    assert!(skill["current"].is_null());
    assert_eq!(skill["proposed"]["body"], template["skills"][0]["body"]);
    assert!(skill["origin"].as_str().unwrap().starts_with("playbook:"));
    assert_eq!(routine["state"], "paused");
    assert!(routine["next_at"].is_null());
    assert_eq!(routine["do"], json!({"agent_id":agent["id"],"prompt":"Review this week's briefs."}));
    assert_eq!(routine["schedule"], json!({"cron":"15 17 * * 5"}));
    assert_eq!(routine["quiet"], true);
    assert_eq!(routine["catch_up"], "skip");
    assert!(!routine["hands"].as_array().unwrap().is_empty());
    let another = ok(&buyer, "agents.create", json!({"name":"Local writer"})).await;
    let offered = |id: &Value| {
        buyer
            .read(|db| {
                let a = chausar_agents::agent::in_workspace(db, buyer.workspace()?, id.as_str().unwrap())?;
                chausar_agents::skill::offered(db, &a)
            })
            .unwrap()
    };
    assert!(offered(&agent["id"]).is_empty());
    ok(&buyer, "skills.accept", json!({"id":skill["id"],"version":skill["proposed"]["version"]})).await;
    assert_eq!(offered(&agent["id"])[0].id, skill["id"].as_str().unwrap());
    assert!(offered(&another["id"]).is_empty());
    ok(&buyer, "agents.update", json!({"id":agent["id"],"skills":["@none"]})).await;
    assert_eq!(ok(&buyer, "market.install", request.clone()).await["items"], *items);
    assert_eq!(ok(&buyer, "agents.get", json!({"id":agent["id"]})).await["skills"], json!(["@none"]));
    assert_eq!(ok(&buyer, "routines.list", json!({})).await.as_array().unwrap().len(), 1);
    d.ok("market.withdraw", revision(&pending)).await;
    assert!(buyer.call("market.install", request).await.is_err());
    assert_eq!(ok(&buyer, "routines.get", json!({"id":routine["id"]})).await["state"], "paused");
    ok(&buyer, "market.remove", json!({"installation":installed["installation"]})).await;
    assert_eq!(ok(&buyer, "routines.list", json!({})).await, json!([]));
    assert_eq!(ok(&buyer, "skills.list", json!({})).await, json!([]));
    assert!(d.brain.seen().is_empty());
    d.k.shutdown().await;
}

#[tokio::test]
async fn no_selection_means_no_skills_even_with_a_local_namesake() {
    let d = Desk::new().await;
    let mut draft = draft(&d).await;
    let buyer = other(&d, "Another desk").await;
    let local = procedure(&buyer, "brief-check", "Do the local review.").await;
    let (_, request) = publish(&d.c, &buyer, &draft).await;
    assert!(buyer.call("market.install", request).await.is_err());
    assert_eq!(ok(&buyer, "skills.get", json!({"id":local["id"]})).await["current"], local["current"]);
    assert_eq!(ok(&buyer, "routines.list", json!({})).await, json!([]));
    draft.as_object_mut().unwrap().remove("skill_ids");
    draft.as_object_mut().unwrap().remove("routine_ids");
    draft["version"] = json!("1.1.0");
    let (_, request) = publish(&d.c, &buyer, &draft).await;
    let added = ok(&buyer, "market.install", request).await;
    assert_eq!(added["items"].as_array().unwrap().len(), 1);
    let agent = ok(&buyer, "agents.get", json!({"id":added["items"][0]["id"]})).await;
    assert_eq!(agent["skills"], json!(["@none"]));
    assert_eq!(ok(&buyer, "routines.list", json!({})).await, json!([]));
    d.k.shutdown().await;
}

#[tokio::test]
async fn preview_rejects_unassigned_private_and_changed_inputs() {
    let d = Desk::new().await;
    let draft = draft(&d).await;
    let first = d.ok("market.share_preview", draft.clone()).await;
    assert!(
        d.c.call(
            "market.share_preview",
            json!({"kind":"skill","item":draft["skill_ids"][0],
        "version":"1.0.0","changes":"First","routine_ids":draft["routine_ids"]})
        )
        .await
        .is_err()
    );
    let foreign = other(&d, "Other studio").await;
    let outside = procedure(&foreign, "separate", "Use the other brief.").await;
    let unassigned = procedure(&d.c, "extra", "Unused procedure.").await;
    let other_agent = d.ok("agents.create", json!({"name":"Another editor"})).await;
    let wrong = prompt(&d.c, &other_agent["id"], "Another agent's work.", true).await;
    let running = prompt(&d.c, &draft["item"], "An active routine.", false).await;
    let private = prompt(&d.c, &draft["item"], "Review account_id=synthetic.", true).await;
    let chat = d.ok("conversations.create", json!({"title":"Private","agent_ids":[draft["item"]]})).await;
    let targeted = d.ok("routines.save",json!({"title":"Private prompt","schedule":{"every":"1d"},
        "do":{"agent_id":draft["item"],"conversation_id":chat["id"],"prompt":"Read the brief."},"paused":true})).await;
    for (key, id) in [
        ("skill_ids", &unassigned["id"]),
        ("skill_ids", &outside["id"]),
        ("routine_ids", &wrong["id"]),
        ("routine_ids", &running["id"]),
        ("routine_ids", &private["id"]),
        ("routine_ids", &targeted["id"]),
    ] {
        let mut rejected = draft.clone();
        rejected[key] = json!([id]);
        assert!(d.c.call("market.share_preview", rejected).await.is_err(), "{key} {id}");
    }
    procedure(&d.c, "brief-check", "Revised after review.").await;
    let stale = json!({"draft":draft,"fingerprint":first["fingerprint"]});
    assert_eq!(d.c.call("market.submit", stale).await.unwrap_err().code, Code::Conflict);
    procedure(&d.c, "brief-check", "A simulated password=synthetic-marker.").await;
    assert!(d.c.call("market.share_preview", draft.clone()).await.is_err());
    d.ok(
        "skills.save",
        json!({"name":"brief-check","description":"Read the brief.","body":"Read the extra file.",
        "files":[{"path":"example.md","text":"Extra text."}]}),
    )
    .await;
    assert!(d.c.call("market.share_preview", draft.clone()).await.is_err());
    procedure(&d.c, "brief-check", "Check the proposed next step.").await;
    d.ok("skills.switch", json!({"id":draft["skill_ids"][0],"on":false})).await;
    assert!(d.c.call("market.share_preview", draft).await.is_err());
    assert_eq!(d.ok("market.submissions", json!({})).await["items"], json!([]));
    d.k.shutdown().await;
}

#[tokio::test]
async fn changing_a_reviewed_template_cannot_smuggle_in_runnable_or_targeted_actions() {
    use chausar_market::catalog::{content, package};
    let d = Desk::new().await;
    let input = draft(&d).await;
    let reviewed = d.ok("market.share_preview", input).await;
    let original = package::parse(serde_json::from_value(reviewed["files"].clone()).unwrap()).unwrap();
    content::check(&original).unwrap();
    for (from, to) in [
        (r#""paused": true"#, r#""paused": false"#),
        (r#""quiet": true"#, r#""quiet": true, "conversation_id": "elsewhere""#),
        (r#""cron": "15 17 * * 5""#, r#""at": "2099-01-01T10:00""#),
        ("Review this week's briefs.", "{{ credentials }}"),
        (r#""autonomy": "suggest""#, r#""autonomy": "autonomous""#),
    ] {
        let mut changed = original.clone();
        let raw = changed.files.get_mut("template.json").unwrap();
        assert!(raw.contains(from));
        *raw = raw.replace(from, to);
        assert!(content::check(&changed).is_err(), "{to}");
    }
    let mut missing = original;
    missing.files.remove("template.json");
    assert!(content::check(&missing).is_err());
    d.k.shutdown().await;
}
