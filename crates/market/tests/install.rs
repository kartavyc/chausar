//! Installing the small engine-test playbook into a real engine: everything paused, activation
//! turns permissions on, a failed install can be removed, updates and rollbacks.

use chausar_kernel::testkit;
use chausar_market::{Market, load};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;

fn modules() -> Vec<Box<dyn chausar_kernel::Module>> {
    vec![
        Box::new(chausar_business::Business),
        Box::new(chausar_workflows::Workflows),
        Box::new(chausar_outreach::Outreach),
        Box::new(chausar_dashboards::Dashboards),
        Box::new(Market::new(modules)),
    ]
}

fn files() -> BTreeMap<String, String> {
    load::read_dir(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tidy-books")).unwrap()
}

fn answers() -> Value {
    json!({"business_name": "Tidy Books Test", "monthly_fee": "3000", "setup_fee": "1000", "hourly_rate": "800",
           "success_share": "5", "tax_rate": "18", "desk_mailbox": "con_desk", "part_months": "full"})
}

fn item<'a>(v: &'a Value, key: &str) -> &'a Value {
    v["items"].as_array().unwrap().iter().find(|i| i["key"] == key).unwrap_or_else(|| panic!("{key}: {v:#}"))
}

/// Preview, then install exactly what was previewed.
async fn install(c: &chausar_kernel::Ctx, files: &BTreeMap<String, String>, answers: &Value) -> Value {
    let p = c.call("playbooks.preview", json!({"files": files, "answers": answers})).await.unwrap();
    c.call("playbooks.install", json!({"files": files, "answers": answers, "fingerprint": p["fingerprint"]}))
        .await
        .unwrap()
}

#[tokio::test]
async fn a_broken_workflow_cannot_disappear_from_a_preview_or_installation() {
    let k = testkit::kernel(modules()).await;
    let c = testkit::owner(&k);
    let mut files = files();
    let path = "workflows/welcome.json";
    let mut workflow: Value = serde_json::from_str(&files[path]).unwrap();
    workflow["definition"]["nodes"][0].as_object_mut().unwrap().remove("title").unwrap();
    files.insert(path.into(), workflow.to_string());
    let answers: BTreeMap<String, Value> = serde_json::from_value(answers()).unwrap();
    let fingerprint = chausar_market::install::grants::fingerprint(&files, &answers);
    let mut input = json!({"files":files, "answers":answers});
    for op in ["playbooks.preview", "playbooks.install"] {
        if op == "playbooks.install" {
            input["fingerprint"] = json!(fingerprint);
        }
        let err = c.call(op, input.clone()).await.unwrap_err();
        assert_eq!(err.code, chausar_kernel::Code::InvalidInput, "{op}: {err:?}");
        assert!(err.message.contains(path), "{op}: {err:?}");
    }
    let installed = c.call("playbooks.installed", json!({})).await.unwrap();
    assert_eq!(installed["installations"], json!([]));
}

#[tokio::test]
async fn install_activate_pause_remove() {
    let k = testkit::kernel(modules()).await;
    let c = testkit::owner(&k);

    let p = c.call("playbooks.preview", json!({"files": files(), "answers": {}})).await.unwrap();
    let missing = c
        .call("playbooks.install", json!({"files": files(), "answers": {}, "fingerprint": p["fingerprint"]}))
        .await
        .unwrap_err();
    assert_eq!(missing.code, chausar_kernel::Code::Missing);

    let p = c.call("playbooks.preview", json!({"files": files(), "answers": answers()})).await.unwrap();
    assert!(p["questions"].as_array().unwrap().is_empty(), "{}", p["questions"]);
    assert!(p["plan"]["refusals"].as_array().unwrap().is_empty(), "{}", p["plan"]["refusals"]);
    assert_eq!(p["plan"]["grants"][0]["who"], "every agent");
    assert_eq!(p["plan"]["agents"][0]["autonomy"], "prepare");
    assert!(p["plan"]["routines"].to_string().contains("Weekly note"));

    let v = install(&c, &files(), &answers()).await;
    let id = v["installation"].as_str().unwrap().to_string();
    assert_eq!(v["state"], "installed", "{v:#}");
    assert_eq!(item(&v, "type:tb_client")["status"], "done");
    assert_eq!(item(&v, "permission:ask-invoices")["status"], "done");
    let pol = c.call("permissions.list", json!({})).await.unwrap().to_string();
    assert!(pol.contains("Ask before issuing any invoice"));

    // Guards hold on real records: an ended client cannot be started.
    let client = c
        .call(
            "objects.create",
            json!({"type": "tb_client", "fields": {"name": "Asha Stores", "plan": "monthly"}}),
        )
        .await
        .unwrap();
    let cid = client["id"].as_str().unwrap();
    c.call("playbooks.move", json!({"installation": id, "record": cid, "event": "start"})).await.unwrap();
    let no = c
        .call("playbooks.move", json!({"installation": id, "record": cid, "event": "start"}))
        .await
        .unwrap_err();
    assert!(no.message.contains("start"), "{}", no.message);
    let r = c
        .call("playbooks.render", json!({"installation": id, "message": "welcome", "record": cid}))
        .await
        .unwrap();
    assert!(r["body"].as_str().unwrap().contains("Tidy Books Test"), "{r:#}");

    let a = c.call("playbooks.activate", json!({"installation": id})).await.unwrap();
    assert_eq!(a["state"], "active");
    assert_eq!(item(&a, "permission:ask-invoices")["active"], true);
    // The daily clock and the monthly bill, installed paused, are switched on with the rest.
    assert_eq!(item(&a, "routine:playbook-clock")["active"], true, "{a:#}");
    assert_eq!(item(&a, "routine:playbook-billing")["active"], true, "{a:#}");
    let p = c.call("playbooks.pause", json!({"installation": id})).await.unwrap();
    assert_eq!(p["state"], "paused");

    let r = c.call("playbooks.remove", json!({"installation": id})).await.unwrap();
    assert_eq!(r["state"], "removed", "{r:#}");
    assert_eq!(item(&r, "type:tb_client")["status"], "kept");
    assert_eq!(item(&r, "permission:ask-invoices")["status"], "removed");
    let pol = c.call("permissions.list", json!({})).await.unwrap().to_string();
    assert!(!pol.contains("Ask before issuing any invoice"));
    k.shutdown().await;
}

/// The check fills in defaults, so a playbook that was green could stand still once installed: the
/// reference's reminders compare with `params.max_reminders`, which nobody had answered.
#[tokio::test]
async fn a_running_playbook_uses_its_defaults_where_the_owner_did_not_answer() {
    let k = testkit::kernel(modules()).await;
    let c = testkit::owner(&k);
    let mut f = files();
    let body = f.get_mut("messages/welcome.md").unwrap();
    body.push_str("\nInvoices are due in {{ params.terms_days }} days.\n");

    let text = async |answers: Value| {
        let v = install(&c, &f, &answers).await;
        let client = c
            .call(
                "objects.create",
                json!({"type": "tb_client", "fields": {"name": "Asha Stores", "plan": "monthly"}}),
            )
            .await
            .unwrap();
        let out = c
            .call(
                "playbooks.render",
                json!({"installation": v["installation"], "message": "welcome", "record": client["id"]}),
            )
            .await
            .unwrap()
            .to_string();
        c.call("playbooks.remove", json!({"installation": v["installation"]})).await.unwrap();
        out
    };
    assert!(text(answers()).await.contains("due in 7 days"));
    let mut own = answers();
    own["terms_days"] = json!(15);
    assert!(text(own).await.contains("due in 15 days"), "the owner's answer comes before the default");
}

#[tokio::test]
async fn a_failed_install_can_be_removed() {
    let k = testkit::kernel(modules()).await;
    let c = testkit::owner(&k);
    let mut f = files();
    let o = f.get_mut("objects.yaml").unwrap();
    *o = o.replacen("title_field: name", "title_field: no_such_field", 1);
    let v = install(&c, &f, &answers()).await;
    assert_eq!(v["state"], "failed", "{v:#}");
    let id = v["installation"].as_str().unwrap();
    let r = c.call("playbooks.remove", json!({"installation": id})).await.unwrap();
    assert_eq!(r["state"], "removed");
    k.shutdown().await;
}

#[tokio::test]
async fn update_to_a_new_version_and_roll_back() {
    let k = testkit::kernel(modules()).await;
    let c = testkit::owner(&k);
    let v = install(&c, &files(), &answers()).await;
    let id = v["installation"].as_str().unwrap().to_string();

    let mut next = files();
    let edit = |f: &mut BTreeMap<String, String>, file: &str, from: &str, to: &str| {
        let t = f.get_mut(file).unwrap();
        assert!(t.contains(from), "{file}: {from}");
        *t = t.replacen(from, to, 1);
    };
    edit(&mut next, "playbook.yaml", "version: 1.0.0", "version: 1.1.0");
    edit(&mut next, "messages/welcome.md", "Please reply with", "Please reply, when you can, with");
    // A new question without a default must be answered first.
    edit(
        &mut next,
        "playbook.yaml",
        "  - id: monthly_fee",
        "  - id: signature_title\n    question: What title goes under the signature?\n    kind: text\n    sample: Accounts\n  - id: monthly_fee",
    );

    let dry = c.call("playbooks.update", json!({"installation": id, "files": next, "dry_run": true})).await;
    assert_eq!(dry.unwrap_err().code, chausar_kernel::Code::Missing);
    let more = json!({"signature_title": "Accounts"});
    let dry = c
        .call(
            "playbooks.update",
            json!({"installation": id, "files": next, "answers": more, "dry_run": true}),
        )
        .await
        .unwrap();
    assert_eq!(dry["outcome"], "would_update", "{dry:#}");
    assert!(dry["updated"].as_array().unwrap().iter().any(|f| f == "messages/welcome.md"));

    let u = c
        .call(
            "playbooks.update",
            json!({"installation": id, "files": next, "answers": more, "fingerprint": dry["fingerprint"]}),
        )
        .await
        .unwrap();
    assert_eq!(u["outcome"], "updated", "{u:#}");
    assert_eq!(u["installation"]["version"], "1.1.0");
    // The policy that was made is saved over, not made again.
    let pol = c.call("permissions.list", json!({})).await.unwrap().to_string();
    assert_eq!(pol.matches("Ask before issuing any invoice").count(), 1, "{pol}");

    let r = c.call("playbooks.rollback", json!({"installation": id})).await.unwrap();
    assert_eq!(r["outcome"], "rolled_back", "{r:#}");
    assert_eq!(r["installation"]["version"], "1.0.0");
    k.shutdown().await;
}

/// The Connections page offers the record types installed playbooks send for from a client's
/// own mailbox, by title. A removed installation offers none.
#[tokio::test]
async fn client_types_come_from_installed_playbooks() {
    let k = testkit::kernel(modules()).await;
    let c = testkit::owner(&k);
    c.call("sandbox.connect", json!({"ids": ["con_desk"]})).await.ok();
    let none = c.call("playbooks.client_types", json!({})).await.unwrap();
    assert_eq!(none["types"], json!([]), "{none:#}");

    let mut f = files();
    f.insert(
        "workflows/note.json".into(),
        json!({"id": "note", "title": "A note", "summary": "A note from the client's own mailbox.", "definition": {
            "nodes": [
                {"id": "start", "kind": "trigger", "title": "Started", "config": {"on": "manual"}, "position": {"x": 0, "y": 0}},
                {"id": "send", "kind": "tool", "title": "Prepare", "config": {"tool": "outreach.start", "input": {
                    "recipient": {"address": "a@example.invalid", "channel": "email"},
                    "from": {"whose": {"type": "tb_client", "id": "{{ trigger.client_id }}"}},
                    "about": {"type": "tb_client", "id": "{{ trigger.client_id }}"}, "purpose": "service",
                    "steps": [{"text": "Hello."}], "approval": "each"}}, "position": {"x": 200, "y": 0}},
                {"id": "done", "kind": "end", "title": "Done", "config": {}, "position": {"x": 400, "y": 0}}],
            "edges": [{"from": "start", "to": "send"}, {"from": "send", "to": "done"}]}})
        .to_string(),
    );
    let v = install(&c, &f, &answers()).await;
    let id = v["installation"].as_str().unwrap().to_string();
    let some = c.call("playbooks.client_types", json!({})).await.unwrap();
    assert_eq!(some["types"], json!([{"type": "tb_client", "title": "Client"}]), "{some:#}");

    c.call("playbooks.remove", json!({"installation": id})).await.unwrap();
    let gone = c.call("playbooks.client_types", json!({})).await.unwrap();
    assert_eq!(gone["types"], json!([]), "{gone:#}");
    k.shutdown().await;
}
