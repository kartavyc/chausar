//! A pin belongs to one reviewed version and one agent step.
use super::{Actor, Code, Desk, Effort, Value, call, json, pick, testkit};

fn definition(d: &Desk) -> Value {
    json!({
        "nodes":[
            {"id":"clock","kind":"trigger","config":{"on":"schedule","schedule":{"every":"1h"}}},
            {"id":"brief","kind":"agent","config":{"prompt":"Prepare the first report","agent_id":d.agent["id"],"step_ai":pick()}},
            {"id":"ordinary","kind":"agent","config":{"prompt":"Prepare the second report","agent_id":d.agent["id"]}}
        ],
        "edges":[{"from":"clock","to":"brief"},{"from":"brief","to":"ordinary"}]
    })
}

async fn save(d: &Desk) -> Value {
    call(&d.owner, "workflows.save", json!({"title":"Two reports","definition":definition(d)})).await
}

async fn review(d: &Desk, w: &Value) -> Value {
    let v = call(&d.owner, "workflows.get", json!({"id":w["id"],"version":w["version"]})).await;
    json!({"id":w["id"],"version":w["version"],"hash":w["hash"],"read":true,"step_ai_review":v["step_ai_review"]})
}

async fn wait(d: &Desk, w: &Value, state: &str) {
    testkit::eventually(state, || {
        d.owner.read(|db| Ok(db.query_row(
            "SELECT EXISTS(SELECT 1 FROM workflow_runs WHERE workflow_id=? AND state=? AND cause->>'$.source'='schedule')",
            [w["id"].as_str().unwrap(), state], |row| row.get(0))?)).unwrap()
    }).await;
}

#[tokio::test]
async fn scheduled_steps_use_only_the_reviewed_choice_and_leave_other_chats_alone() {
    let d = Desk::new().await;
    let c = &d.owner;
    let chat = call(c, "conversations.create", json!({"agent_ids":[d.agent["id"]]})).await;
    let w = save(&d).await;
    assert!(c.call("workflows.run", json!({"id":w["id"]})).await.is_err());
    assert!(c.call("workflows.publish", json!({"id":w["id"],"read":true})).await.is_err());
    assert!(c.call("workflows.publish", json!({"id":w["id"],"hash":w["hash"]})).await.is_err());
    let view = call(c, "workflows.get", json!({"id":w["id"]})).await;
    assert!(view["reads"].to_string().contains("studio"));
    let stale = review(&d, &w).await;
    assert!(stale["step_ai_review"].is_string());
    call(c, "providers.allow_work", json!({"id":"studio","allowed":false})).await;
    call(c, "providers.allow_work", json!({"id":"studio","allowed":true})).await;
    assert_eq!(c.call("workflows.publish", stale).await.unwrap_err().code, Code::Conflict);
    call(c, "workflows.publish", review(&d, &w).await).await;
    c.k.clock().advance(super::HOUR);
    wait(&d, &w, "done").await;
    let pinned = d.other.last().unwrap();
    assert!(pinned.text().contains("first report"));
    assert_eq!((pinned.model.as_deref(), pinned.effort), (Some("notes"), Some(Effort::Low)));
    let ordinary = d.usual.last().unwrap();
    assert!(ordinary.text().contains("second report"));
    assert_eq!((ordinary.model.as_deref(), ordinary.effort), (Some("daily"), Some(Effort::High)));
    assert_eq!(call(c, "agents.get", json!({"id":d.agent["id"]})).await["provider_id"], "usual");
    assert!(call(c, "conversations.get", json!({"id":chat["id"]})).await["choice"].is_null());
    let mut plain = definition(&d);
    plain["nodes"][1]["config"].as_object_mut().unwrap().remove("step_ai");
    let edit = json!({"id":w["id"],"definition":plain});
    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        let a = call(c, "agents.create", json!({"name":level,"autonomy":level})).await;
        let agent = c.clone().with_actor(Actor::Agent {
            agent_id: a["id"].as_str().unwrap().into(),
            run_id: "run_test".into(),
        });
        for input in [edit.clone(), json!({"definition":definition(&d)})] {
            assert!(agent.call("workflows.save", input).await.is_err());
        }
    }
    let next = call(c, "workflows.save", edit).await;
    assert!(c.call("workflows.publish", json!({"id":w["id"], "hash":next["hash"]})).await.is_err());
    call(c, "workflows.publish", review(&d, &next).await).await;
    c.k.shutdown().await;
}

#[tokio::test]
async fn stale_and_imported_choices_require_repair_even_if_the_source_account_exists_here() {
    let d = Desk::new().await;
    let c = &d.owner;
    let w = save(&d).await;
    for bad in [
        json!({"step_ai":{"provider_id":"studio","model":"notes","effort":"medium"}}),
        json!({"step_ai":{"provider_id":"studio","model":"retired"}}),
        json!({"step_ai":{"provider_id":"{{ trigger.account }}","model":"notes"}}),
        json!({"step_ai":null}),
        json!({"conversation_id":"elsewhere"}),
    ] {
        let mut def = definition(&d);
        def["nodes"][1]["config"].as_object_mut().unwrap().extend(bad.as_object().unwrap().clone());
        assert_eq!(call(c, "workflows.validate", json!({"definition":def})).await["ok"], false);
    }
    let mut manual = definition(&d);
    manual["nodes"][0]["config"] = json!({"on":"manual"});
    assert_eq!(call(c, "workflows.validate", json!({"definition":manual})).await["ok"], false);
    let mut file = call(c, "workflows.export", json!({"id":w["id"]})).await;
    assert!(!file.to_string().contains("studio"));
    assert_eq!(file["definition"]["nodes"][1]["config"]["step_ai"], json!({"provider_id":"","model":""}));
    file["definition"] = definition(&d);
    let imported = call(c, "workflows.import", file).await;
    assert!(
        imported["problems"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["field"] == "step_ai" && p["severity"] == "error")
    );
    assert!(c.call("workflows.publish", review(&d, &imported).await).await.is_err());
    let mut changed = definition(&d);
    changed["nodes"][1]["config"]["prompt"] = json!("New work");
    call(c, "workflows.save", json!({"id":w["id"],"definition":changed})).await;
    assert_eq!(c.call("workflows.publish", review(&d, &w).await).await.unwrap_err().code, Code::Conflict);
    assert_eq!((d.usual.seen().len(), d.other.seen().len()), (1, 1));
    c.k.shutdown().await;
}

#[tokio::test]
async fn a_queued_step_cannot_use_a_revoked_account_or_a_newly_published_choice() {
    for change in ["revoke", "regrant", "republish"] {
        let d = Desk::new().await;
        let c = &d.owner;
        let w = save(&d).await;
        call(c, "workflows.publish", review(&d, &w).await).await;
        let held = d.queue(None).await;
        if change != "republish" {
            call(c, "providers.allow_work", json!({"id":"studio","allowed":false})).await;
            if change == "regrant" {
                call(c, "providers.allow_work", json!({"id":"studio","allowed":true})).await;
                let live = call(c, "workflows.get", json!({"id":w["id"]})).await;
                assert!(
                    live["problems"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|p| p["field"] == "step_ai" && p["severity"] == "warning")
                );
            }
        } else {
            let mut changed = definition(&d);
            changed["nodes"][1]["config"]["step_ai"] = json!({"provider_id":"usual","model":"daily"});
            let next = call(c, "workflows.save", json!({"id":w["id"],"definition":changed})).await;
            call(c, "workflows.publish", review(&d, &next).await).await;
        }
        drop(held);
        wait(&d, &w, "failed").await;
        assert_eq!((d.usual.seen().len(), d.other.seen().len()), (1, 1));
        c.k.shutdown().await;
    }
}
