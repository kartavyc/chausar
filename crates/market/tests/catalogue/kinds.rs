//! Each kind all the way through: found, previewed, installed, used, updated, put back, removed.

use super::common::*;
use chausar_providers::testkit::{Scripted, answer, call};
use serde_json::json;

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_is_found_installed_used_updated_put_back_and_removed() {
    let brain = Scripted::replying(|s| {
        if s.results.is_empty() && s.text().contains("Who owes") {
            vec![call("money.receivables", json!({}))]
        } else {
            vec![answer("Nobody owes anything yet.")]
        }
    });
    let d = Desk::with(brain).await;

    // Found by words and by kind, from Chausar's own catalogue.
    let found = d.ok("market.search", json!({"query": "who owes", "kind": "agent"})).await;
    let row = found["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["id"] == "bookkeeper")
        .expect("bookkeeper listed");
    assert_eq!(row["identity"]["kind"], "built_in");
    assert!(row["installed"].is_null());

    // The page says what it may do, worst first, from its files.
    let page = d.get("agent", "bookkeeper", None).await;
    let effects: Vec<&str> =
        page["powers"].as_array().unwrap().iter().map(|p| p["effect"].as_str().unwrap()).collect();
    assert_eq!(effects.first(), Some(&"write"), "{effects:?}");
    assert!(
        page["powers"].to_string().contains("Record a payment")
            || page["powers"].to_string().contains("money.payment_record")
    );
    assert!(page["needs"].to_string().contains("skill/payment-reminder"));
    assert_eq!(page["files"].as_array().unwrap().len(), 3);

    // Installing brings its skill first and gives it to the agent; the agent starts asking first.
    let inst = d.install("agent", "bookkeeper", None, json!({})).await;
    assert_eq!(inst["with"], json!(["Payment reminder"]), "{inst:#}");
    let agent_id = inst["items"][0]["id"].as_str().unwrap().to_string();
    let a = d.ok("agents.get", json!({"id": agent_id})).await;
    assert_eq!(a["autonomy"], "prepare");
    assert_eq!(a["origin"], "market:agent/bookkeeper");
    assert_eq!(a["skills"].as_array().unwrap().len(), 1);
    let skills = d.ok("skills.list", json!({})).await;
    assert!(skills.to_string().contains("payment-reminder"));

    // Used: it works with its own instructions and tools.
    let out = d
        .ok(
            "agents.ask",
            json!({"agent_id": agent_id, "prompt": "Who owes us money?", "tools": ["money.receivables"]}),
        )
        .await;
    assert_eq!(out["text"], "Nobody owes anything yet.");
    let seen = d.brain.seen();
    assert!(seen.iter().any(|s| s.system.contains("You keep the books")), "instructions reached the model");
    assert!(seen.iter().any(|s| s.results.iter().any(|r| r.is_ok())), "the tool ran");

    // Listed as installed and working.
    let mine = d.ok("market.installed", json!({})).await;
    let me = mine["items"].as_array().unwrap().iter().find(|x| x["id"] == "bookkeeper").unwrap();
    assert_eq!(me["installed"]["health"]["state"], "working", "{me:#}");

    // Removing it archives the agent and keeps the skill it brought, and says so.
    let e =
        d.c.call("market.remove", json!({"installation": me["installed"]["installation"].as_str().unwrap()}))
            .await;
    let r = e.unwrap();
    assert!(r["stays"].as_str().unwrap().contains("archived"));
    assert_eq!(r["kept"], json!(["Payment reminder"]));
    assert_eq!(d.ok("agents.get", json!({"id": agent_id})).await["state"], "archived");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_update_keeps_the_owners_edits_and_going_back_restores_the_old_words() {
    let d = Desk::new().await;
    let (src, dir) = d.folder("ledgerline").await;
    let seed = [7u8; 32];
    let mut files = shipped("agents", "bookkeeper");
    write(&dir, files.clone(), ("ledgerline", "Ledgerline Books"), "1.0.0", Some(seed));
    let inst = d.install("agent", "bookkeeper", Some(&src), json!({})).await;
    let iid = inst["installation"].as_str().unwrap().to_string();
    let agent = inst["items"][0]["id"].as_str().unwrap().to_string();
    let page = d.get("agent", "bookkeeper", Some(&src)).await;
    assert_eq!(page["identity"]["kind"], "signed");

    // The owner changes the description; the publisher's next version changes the instructions
    // and the description.
    d.ok("agents.update", json!({"id": agent, "description": "My own words."})).await;
    files.insert("instructions.md".into(), format!("{}\n- Round nothing.\n", files["instructions.md"]));
    edit(&mut files, "agent.yaml", |a| a["description"] = json!("A newer line."));
    edit(
        &mut files,
        "package.yaml",
        |m| m["changes"] = json!([{"version": "1.1.0", "text": "Never rounds."}, {"version": "1.0.0", "text": "First version."}]),
    );
    write(&dir, files, ("ledgerline", "Ledgerline Books"), "1.1.0", Some(seed));
    std::fs::remove_dir_all(dir.join("bookkeeper-1.0.0")).unwrap();

    let page = d.get("agent", "bookkeeper", Some(&src)).await;
    assert_eq!(page["installed"]["version"], "1.0.0");
    assert_eq!(page["update"], "1.1.0");
    assert_eq!(page["update_changes"]["changes"][0]["text"], "Never rounds.");
    assert_eq!(page["update_changes"]["publisher_changed"], false);
    let up = d
        .ok("market.update", json!({"installation": iid, "content": page["update_changes"]["content"]}))
        .await;
    assert_eq!(up["version"], "1.1.0");
    assert!(up["notes"].to_string().contains("description"), "{}", up["notes"]);
    let a = d.ok("agents.get", json!({"id": agent})).await;
    assert!(a["instructions"].as_str().unwrap().contains("Round nothing"));
    assert_eq!(a["description"], "My own words.");

    let back = d.ok("market.rollback", json!({"installation": iid})).await;
    assert_eq!(back["version"], "1.0.0");
    let a = d.ok("agents.get", json!({"id": agent})).await;
    assert!(!a["instructions"].as_str().unwrap().contains("Round nothing"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_skill_is_installed_read_and_removed() {
    let d = Desk::new().await;
    let inst = d.install("skill", "payment-reminder", None, json!({})).await;
    assert_eq!(inst["health"]["state"], "working", "{inst:#}");
    let read = d.ok("skills.read", json!({"name": "payment-reminder"})).await;
    assert!(read.to_string().contains("Pick the tone by days late"));
    // A second install is refused; the owner's own skill of that name is never overwritten.
    let page = d.get("skill", "payment-reminder", None).await;
    let e =
        d.c.call(
            "market.install",
            json!({"kind": "skill", "id": "payment-reminder", "content": page["content"]}),
        )
        .await
        .unwrap_err();
    assert!(e.message.contains("already installed"), "{}", e.message);
    d.ok("market.remove", json!({"installation": inst["installation"]})).await;
    assert!(!d.ok("skills.list", json!({})).await.to_string().contains("payment-reminder"));
    d.ok("skills.save", json!({"name": "payment-reminder", "description": "Mine", "body": "My own steps."}))
        .await;
    let e =
        d.c.call(
            "market.install",
            json!({"kind": "skill", "id": "payment-reminder", "content": page["content"]}),
        )
        .await
        .unwrap_err();
    assert!(e.message.contains("already have a skill"), "{}", e.message);
    assert!(e.message.contains("Nothing was left behind"), "{}", e.message);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_skill_name_can_be_claimed_once_and_deliberately_revised() {
    let d = Desk::new().await;
    let page = d.get("skill", "role-fit", Some("chausar")).await;
    assert_eq!(page["skill_md"], shipped("skills", "role-fit")["SKILL.md"]);
    let create = json!({"skill_md": page["skill_md"], "create_only": true});
    let (a, b) = tokio::join!(d.c.call("skills.save", create.clone()), d.c.call("skills.save", create));
    let (first, conflict) = match (a, b) {
        (Ok(s), Err(e)) | (Err(e), Ok(s)) => (s, e),
        _ => panic!("only one create may claim the name"),
    };
    assert_eq!(conflict.code, chausar_kernel::Code::Conflict);
    assert_eq!(first["current"]["version"], 1);
    d.c.call("skills.save", json!({"id": first["id"], "name":"role-fit", "description":"Oops","body":"New text", "create_only":true})).await.unwrap_err();
    let retry =
        d.c.call(
            "market.install",
            json!({"kind":"skill","id":"role-fit","source":"chausar","content":page["content"]}),
        )
        .await
        .unwrap_err();
    assert_eq!(retry.code, chausar_kernel::Code::Conflict);
    let updated =
        d.ok("skills.save", json!({"name":"role-fit","description":"Mine","body":"Revised by owner"})).await;
    assert_eq!(updated["id"], first["id"]);
    assert_eq!(updated["current"]["version"], 2);
    assert_eq!(updated["current"]["body"], "Revised by owner");
}
