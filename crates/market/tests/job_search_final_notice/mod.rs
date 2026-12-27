use super::{modules, playbook, shown};
use chausar_kernel::{Ctx, testkit};
use chausar_market::{Modules, check, scratch_engine};
use serde_json::{Value, json};
use std::sync::Arc;

async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|error| panic!("{op}: {error:?}"))
}

#[tokio::test(flavor = "multi_thread")]
async fn earlier_mail_never_substitutes_for_an_unsent_final_notice() {
    let mut files = playbook();
    files.retain(|name, _| !name.starts_with("tests/") || name == "tests/the-story.yaml");
    let story = files.get_mut("tests/the-story.yaml").unwrap();
    story.truncate(story.find("  # The confirmed send is the evidence for the erasure request.").unwrap());

    let m: Modules = Arc::new(modules);
    let (k, home) = scratch_engine(&m).await;
    let report = check::check(&k, &files, &[]).await;
    let story = report.scenarios.iter().find(|s| s.id == "the-story").expect("the departure ran");
    assert_eq!((story.failed, story.blocked), (0, 0), "{}", shown(&report));

    let c = testkit::owner(&k);
    let installed = call(&c, "playbooks.installed", json!({})).await;
    let found = call(
        &c,
        "objects.query",
        json!({"type": "js_client", "where": [
            {"field": "state", "op": "eq", "value": "leaving"}
        ]}),
    )
    .await;
    let client = &found["rows"][0];
    assert_eq!(client["title"], "Nisha Rao");
    let about = json!({"type": "js_client", "id": client["id"]});
    let check_input = json!({
        "installation": installed["installations"][0]["installation"],
        "check": "was_told", "record": client["id"]
    });
    let check = || call(&c, "playbooks.run_check", check_input.clone());
    let save = |a: &Value, b: &Value| {
        call(
            &c,
            "objects.update",
            json!({"id": client["id"], "fields": {
                "final_notice_sequence": a, "final_notice_step": b
            }}),
        )
    };

    let notice = call(&c, "outreach.get", json!({"id": client["fields"]["final_notice_sequence"]})).await;
    let step = &notice["steps"][0];
    assert_eq!(step["id"], client["fields"]["final_notice_step"]);
    assert_eq!(notice["about"], about);
    assert_eq!(step["state"], "sent");
    assert_eq!(check().await["pass"], true);
    c.write(|tx| {
        tx.execute("UPDATE outreach_steps SET receipt_id=NULL WHERE id=?", [step["id"].as_str().unwrap()])?;
        Ok(())
    })
    .unwrap();
    assert_eq!(check().await["pass"], false);

    let prepare = || {
        call(
            &c,
            "outreach.start",
            json!({
                "recipient": {"address": notice["recipient"]["address"], "name": notice["recipient"]["name"], "channel": "email"},
                "from": notice["from"], "about": about,
                "purpose": notice["purpose"], "basis": notice["basis"], "approval": "each",
                "steps": [{"subject": step["subject"], "text": step["text"]}]
            }),
        )
    };
    let draft = prepare().await;
    let draft_step = &draft["steps"][0];
    assert_eq!(draft_step["state"], "draft");
    save(&draft["id"], &draft_step["id"]).await;
    assert_eq!(check().await["pass"], false);

    let skipped = call(&c, "outreach.skip", json!({"id": draft["id"], "step": draft_step["id"]})).await;
    assert_eq!(skipped["steps"][0]["state"], "skipped");
    let totals = call(&c, "outreach.about", about.clone()).await;
    assert_eq!(totals["waiting"], 0);
    assert!(totals["sent"].as_u64().unwrap() > 0);
    assert_eq!(check().await["pass"], false);

    let replacement = prepare().await;
    assert_ne!(replacement["id"], draft["id"]);
    save(&replacement["id"], &replacement["steps"][0]["id"]).await;
    let stopped = call(&c, "outreach.stop", json!({"id": replacement["id"]})).await;
    assert_eq!(stopped["steps"][0]["state"], "cancelled");
    assert_eq!(check().await["pass"], false);

    let sequences = call(&c, "outreach.list", json!({"about": about})).await;
    let invitation = sequences["sequences"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["subject"].as_str().is_some_and(|subject| subject.starts_with("A place has opened")))
        .expect("the earlier invitation was sent");
    let invitation = call(&c, "outreach.get", json!({"id": invitation["id"]})).await;
    assert_eq!(invitation["steps"][0]["state"], "sent");
    save(&invitation["id"], &invitation["steps"][0]["id"]).await;
    assert_eq!(check().await["pass"], false);

    // A failed preparation leaves no saved IDs. Caller-supplied totals or proof cannot fill them.
    save(&Value::Null, &Value::Null).await;
    let mut input = check_input.clone();
    input["with"] = json!({"outreach": {"waiting": 0, "sent": 1, "final_notice_confirmed": true}});
    assert_eq!(call(&c, "playbooks.run_check", input.clone()).await["pass"], false);

    // This is the rule still saved in installations made before the final notice was recorded.
    let delivery = files.get_mut("delivery.yaml").unwrap();
    *delivery = delivery
        .replace("outreach.final_notice_confirmed == true", "outreach.waiting == 0 and outreach.sent > 0");
    input["installation"] = Value::Null;
    input["files"] = json!(files);
    assert_eq!(call(&c, "playbooks.run_check", input).await["pass"], false);

    k.shutdown().await;
    let _ = std::fs::remove_dir_all(home);
}
