use super::*;

async fn routine(c: &Ctx, agent: &Value, title: &str, prompt: &str, paused: bool) -> Value {
    let schedule =
        if paused { json!({"cron":"15 9 * * 4","timezone":"Asia/Kolkata"}) } else { json!({"every":"1w"}) };
    ok(
        c,
        "routines.save",
        json!({
            "title":title, "schedule":schedule, "paused":paused, "quiet":paused,
            "do":{"agent_id":agent["id"],"prompt":prompt}
        }),
    )
    .await
}

#[tokio::test]
async fn joined_owner_reviews_namesakes_and_schedules_and_imports_only_paused_copies_atomically() {
    let from = engine();
    let owner = joined(&from);
    let mut originals = vec![];
    for (name, instructions, title, paused) in [
        ("Kavya textiles", "Measure linen.", "Thursday trim", true),
        ("Kavya uniforms", "Count uniforms.", "Future stock count", false),
    ] {
        let ws = ok(&owner, "workspaces.create", json!({"name":name,"kind":"business"})).await;
        let source = from.ctx(Actor::Owner, ws["id"].as_str());
        let skill = ok(
            &source,
            "skills.save",
            json!({
                "name":"stock-count","description":"Check the ledger.","body":instructions
            }),
        )
        .await;
        let agent = ok(
            &source,
            "agents.create",
            json!({
                "name":"Finisher","role":"Textile lead","skills":[skill["id"]],"instructions":instructions
            }),
        )
        .await;
        let saved = routine(&source, &agent, title, instructions, paused).await;
        assert_eq!(saved["state"], if paused { "paused" } else { "active" });
        originals.push((ws["id"].clone(), agent["id"].clone(), saved["id"].clone()));
    }
    let (_, plain) = export(&owner).await;
    let bytes = std::fs::read(plain).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("Thursday trim"));
    let (out, path) = export_with(&owner, json!({"include_settings":false,"include_routines":true})).await;
    assert_eq!(out["routines"].as_array().unwrap().len(), 2);
    assert_eq!(out["skipped_routines"], 0);
    let bytes = std::fs::read(&path).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.contains("\"version\":3"));
    for (ws, agent, routine) in originals {
        for id in [ws, agent, routine] {
            assert!(!text.contains(id.as_str().unwrap()));
        }
    }
    for key in ["agent_id", "next_at", "hands", "anchor", "active", "paused", "history"] {
        assert!(!text.contains(key));
    }
    let to = engine();
    let dest = joined(&to);
    let existing = ok(&dest, "agents.create", json!({"name":"Finisher"})).await;
    let id = upload_to_desk(&to, &path);
    let p = ok(&dest, PREVIEW, json!({"file_id":id})).await;
    let agents = p["agents"].as_array().unwrap();
    let items = p["routines"].as_array().unwrap();
    assert_eq!(p["routines"], out["routines"]);
    assert_eq!(agents.len(), 2);
    for a in agents {
        assert_eq!(a["name"], "Finisher");
        assert_eq!(a["role"], "Textile lead");
        assert_eq!(a["skills"], json!(["stock-count"]));
        let instructions = match a["business"].as_str().unwrap() {
            "Kavya textiles" => "Measure linen.",
            "Kavya uniforms" => "Count uniforms.",
            _ => panic!("missing source business"),
        };
        assert_eq!(a["instructions"], instructions);
        let item = items.iter().find(|r| r["agent_key"] == a["key"]).unwrap();
        assert_eq!(item["prompt"], instructions);
        assert_eq!(item["business"], a["business"]);
        if item["title"] == "Thursday trim" {
            assert_eq!(item["schedule"], json!({"cron":"15 9 * * 4","timezone":"Asia/Kolkata"}));
        } else {
            assert_eq!(item["schedule"]["every"], "1w");
            assert!(item["schedule"]["timezone"].is_string());
        }
    }
    let mut input = json!({"file_id":id, "seen":p["seen"],"keys":[agents[1]["key"], agents[0]["key"]],
        "include_settings":false, "routine_keys":[items[0]["key"],items[1]["key"]]});
    for (field, bad) in [
        ("keys", json!([agents[0]["key"]])),
        ("routine_keys", json!(["missing"])),
        ("routine_keys", json!([items[0]["key"], items[0]["key"]])),
        ("seen", json!("stale")),
    ] {
        let mut forged = input.clone();
        forged[field] = bad;
        assert_eq!(dest.call(APPLY, forged).await.unwrap_err().code, Code::Conflict);
    }
    // Force failure after profiles, skills and the first routine have been written.
    dest.write(|tx| {
        tx.execute_batch(
            "CREATE TRIGGER fail_second BEFORE INSERT ON routines
            WHEN EXISTS(SELECT 1 FROM routines) BEGIN SELECT RAISE(ABORT,'fixture'); END;",
        )?;
        Ok(())
    })
    .unwrap();
    assert!(dest.call(APPLY, input.clone()).await.is_err());
    assert_eq!(ok(&dest, "routines.list", json!({})).await, json!([]));
    assert_eq!(ok(&dest, "skills.list", json!({})).await, json!([]));
    assert_eq!(
        ok(&dest, "agents.list", json!({}))
            .await
            .as_array()
            .unwrap()
            .iter()
            .filter(|a| a["name"] != existing["name"] && a["lead"] != true)
            .count(),
        0
    );
    dest.write(|tx| {
        tx.execute_batch("DROP TRIGGER fail_second")?;
        Ok(())
    })
    .unwrap();
    let added = ok(&dest, APPLY, input.clone()).await;
    assert_eq!(added["routines"].as_array().unwrap().len(), 2);
    let copies = ok(&dest, "agents.list", json!({})).await;
    let routines = ok(&dest, "routines.list", json!({})).await;
    assert_eq!(routines.as_array().unwrap().len(), 2);
    for r in routines.as_array().unwrap() {
        let item = items.iter().find(|i| i["title"] == r["title"]).unwrap();
        assert_eq!(r["schedule"], item["schedule"]);
        assert_eq!(r["quiet"], item["quiet"]);
        assert_eq!(r["state"], "paused");
        assert_eq!(r["origin"], "import");
        assert_eq!(r["hands"][0]["who"], "import");
        assert!(r["next_at"].is_null() && r["last"].is_null() && r["run_id"].is_null());
        let target = &r["do"]["agent_id"];
        assert_ne!(*target, existing["id"]);
        let agent = copies.as_array().unwrap().iter().find(|a| a["id"] == *target).unwrap();
        assert_eq!(agent["state"], "paused");
        assert_eq!(agent["instructions"], item["prompt"]);
        assert_eq!(r["do"], json!({"agent_id":target,"prompt":item["prompt"]}));
    }
    assert_eq!(dest.call(APPLY, input.clone()).await.unwrap_err().code, Code::Conflict);
    let another = upload_to_desk(&to, &path);
    let next = ok(&dest, PREVIEW, json!({"file_id":another})).await;
    input["file_id"] = json!(another);
    input["seen"] = next["seen"].clone();
    input["routine_keys"] = json!([items[0]["key"]]);
    assert_eq!(next["previous"], added);
    assert_eq!(dest.call(APPLY, input.clone()).await.unwrap_err().code, Code::Conflict);
    assert_eq!(ok(&dest, "routines.list", json!({})).await, routines);
    input["repeat"] = json!(true);
    assert_eq!(ok(&dest, APPLY, input).await["routines"], json!([items[0]["title"]]));
    assert_eq!(ok(&dest, "runs.list", json!({})).await, json!([]));
    let before = ok(&dest, "routines.list", json!({})).await;
    let restarted = open(testkit::power_cut(&to).home(&to).await);
    let owner = testkit::owner(&restarted);
    assert_eq!(ok(&owner, "routines.list", json!({})).await, before);
    assert_eq!(ok(&owner, "runs.list", json!({})).await, json!([]));
}

#[tokio::test]
async fn unsafe_or_unsupported_routines_are_counted_without_leaking_text_or_copying_a_partial_action() {
    let from = engine();
    let owner = testkit::owner(&from);
    let a = setup(&owner).await;
    let safe = routine(&owner, &a, "Safe", "Count pages.", false).await;
    routine(&owner, &a, "Private", "password=fixture-only", true).await;
    routine(&owner, &a, "Link", "Read https://example.invalid/private", true).await;
    ok(
        &owner,
        "routines.save",
        json!({"title":"One time","schedule":{"at":"2031-03-01T09:00"},
        "do":{"agent_id":a["id"],"prompt":"Skip this."},"paused":true}),
    )
    .await;
    ok(
        &owner,
        "routines.save",
        json!({"title":"Skip missed","schedule":{"every":"1h"},
        "do":{"agent_id":a["id"],"prompt":"Skip this."},"catch_up":"skip","paused":true}),
    )
    .await;
    for extra in [
        json!({"origin":"playbook:example"}),
        json!({"check":{"op":"agents.list","only_if":"not_empty"}}),
        json!({"do":{"op":"agents.list","input":{}}}),
    ] {
        let mut input = json!({"title":"Unsupported","schedule":{"every":"2h"},
            "do":{"agent_id":a["id"],"prompt":"Skip this."},"paused":true});
        input.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        ok(&owner, "routines.save", input).await;
    }
    let (out, path) = export_with(&owner, json!({"include_settings":false,"include_routines":true})).await;
    assert_eq!(out["skipped_routines"], 7);
    assert_eq!(out["routines"].as_array().unwrap().len(), 1);
    let bytes = std::fs::read(&path).unwrap();
    for marker in
        ["fixture-only", "example.invalid", "Skip this.", "Private", "One time", "Skip missed", "Unsupported"]
    {
        assert!(!String::from_utf8_lossy(&bytes).contains(marker));
        assert!(!out.to_string().contains(marker));
    }
    let to = engine();
    let dest = testkit::owner(&to);
    let id = transfer::receive_file(&to, &path).unwrap();
    let preview = ok(&dest, PREVIEW, json!({"file_id":id})).await;
    assert_eq!(preview["skipped_routines"], 7);
    // A different valid ZIP of the same length must also invalidate the review.
    ok(
        &owner,
        "routines.save",
        json!({
            "id":safe["id"], "title":"Safe", "schedule":safe["schedule"],
            "do":{"agent_id":a["id"],"prompt":"Count books."}
        }),
    )
    .await;
    let (_, edited) = export_with(&owner, json!({"include_settings":false,"include_routines":true})).await;
    let uploaded = transfer::path_of(&to, &id).unwrap();
    assert_eq!(std::fs::metadata(&edited).unwrap().len(), bytes.len() as u64);
    std::fs::copy(edited, &uploaded).unwrap();
    let mut stale = choice(&id, &preview);
    stale["routine_keys"] = json!([preview["routines"][0]["key"]]);
    assert_eq!(dest.call(APPLY, stale).await.unwrap_err().code, Code::Conflict);
    std::fs::copy(&path, uploaded).unwrap();
    let added = ok(&dest, APPLY, choice(&id, &preview)).await;
    assert!(added.get("routines").is_none());
    assert_eq!(ok(&dest, "routines.list", json!({})).await, json!([]));
}
