use super::*;

const PATH: &str = "skills/reminder-ladder/SKILL.md";

async fn installed(d: &Desk) -> Value {
    let page = d.get("playbook", "overdue-payment-follow-up", Some("chausar")).await;
    let con = mailbox(d, &testkit::first_workspace(&d.k), "desk@juniper.example");
    start(&d.c, json!({"path": page["about"]["path"]}), &con).await
}

#[tokio::test]
async fn only_the_accepted_skill_travels_even_when_the_edit_only_removes_lines() {
    let d = desk().await;
    let c = &d.c;
    let book = installed(&d).await;
    let inst = &book["installation"];
    let id = item(&book, "skill:reminder-ladder");
    let skill = ok(c, "skills.get", json!({"id":id})).await;
    let initial = &skill["proposed"];
    let body = initial["body"].as_str().unwrap();
    let removed = body.lines().find(|l| l.starts_with("After step 4 ")).unwrap();
    let shorter = body.replace(removed, "");
    ok(c, "skills.accept", json!({"id":id,"version":initial["version"],"body":shorter})).await;
    let look = ok(c, "market.export_look", json!({"installation":inst})).await;
    let change = look["changed"].as_array().unwrap().iter().find(|f| f["path"] == PATH).unwrap();
    assert_eq!(change["lines"], json!([]));
    let seen = json!({"installation":inst, "seen":look["fingerprint"]});
    let file = ok(c, "market.export", seen.clone()).await;
    let package: Value = serde_json::from_str(file["text"].as_str().unwrap()).unwrap();
    let text = package["files"][PATH].as_str().unwrap();
    let (header, saved, _) = chausar_market::load::front_matter(text).unwrap();
    assert!(header.contains("name: reminder-ladder"));
    assert_eq!(saved, shorter);

    let mut edit = json!({"id":id,"name":skill["name"],"description":initial["description"],
        "body":format!("{shorter}\nRead the invoice history first.")});
    ok(c, "skills.save", edit.clone()).await;
    assert!(c.call("market.export", seen).await.is_err());
    // A new proposal beside the accepted version must never become part of the download.
    edit["origin"] = skill["origin"].clone();
    edit["body"] = json!("A pending suggestion.");
    let pending = ok(c, "skills.save", edit.clone()).await;
    assert_eq!(pending["proposed"]["body"], edit["body"]);
    let look = ok(c, "market.export_look", json!({"installation":inst})).await;
    let file = ok(c, "market.export", json!({"installation":inst,"seen":look["fingerprint"]})).await;
    let text = file["text"].as_str().unwrap();
    assert!(text.contains("Read the invoice history first."));
    assert!(!text.contains("A pending suggestion."));

    edit.as_object_mut().unwrap().remove("origin");
    // The exact connection identifier in accepted text is checked like any other change.
    let connections = ok(c, "connections.list", json!({})).await;
    edit["body"] = json!(format!("{shorter}\nUse {}.", connections[0]["id"].as_str().unwrap()));
    ok(c, "skills.save", edit).await;
    let look = ok(c, "market.export_look", json!({"installation":inst})).await;
    assert!(
        look["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["path"] == PATH && f["kind"] == "account" && f["blocks"] == true)
    );
    assert!(c.call("market.export", json!({"installation":inst,"seen":look["fingerprint"]})).await.is_err());
}

#[tokio::test]
async fn a_missing_skill_or_agent_stops_review_and_download() {
    for (op, key) in [("skills.remove", "skill:reminder-ladder"), ("agents.remove", "agent:desk-lead")] {
        let d = desk().await;
        let c = &d.c;
        let book = installed(&d).await;
        let request = json!({"installation":book["installation"]});
        let look = ok(c, "market.export_look", request.clone()).await;
        ok(c, op, json!({"id":item(&book, key)})).await;
        let missing = c.call("market.export_look", request.clone()).await.unwrap_err();
        assert_eq!(missing.code, chausar_kernel::Code::NotFound);
        let download = json!({"installation":book["installation"],"seen":look["fingerprint"]});
        assert_eq!(c.call("market.export", download).await.unwrap_err().code, missing.code);
    }
}

#[tokio::test]
async fn rejecting_the_only_version_does_not_restore_it_during_export() {
    let d = desk().await;
    let book = installed(&d).await;
    let id = item(&book, "skill:reminder-ladder");
    ok(&d.c, "skills.reject", json!({"id":id})).await;
    assert!(d.c.call("market.export_look", json!({"installation":book["installation"]})).await.is_err());
}
