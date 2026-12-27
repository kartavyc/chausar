//! Safety finding 42: what the owner narrowed stays narrow through pause, switching on, update and
//! going back; what the installation says is on is what is on; and every sentence about a permission
//! is written from its rule, never from a package's title. Each sentence of the review is a test here.

use chausar_kernel::{Ctx, testkit};
use chausar_market::{Market, load};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;

fn modules() -> Vec<Box<dyn chausar_kernel::Module>> {
    vec![
        Box::new(chausar_business::Business),
        Box::new(chausar_agents::Agents),
        Box::new(chausar_workflows::Workflows),
        Box::new(chausar_outreach::Outreach),
        Box::new(chausar_dashboards::Dashboards),
        Box::new(Market::new(modules)),
    ]
}

fn edit(f: &mut BTreeMap<String, String>, file: &str, from: &str, to: &str) {
    let t = f.get_mut(file).unwrap();
    assert!(t.contains(from), "{file}: {from}");
    *t = t.replacen(from, to, 1);
}

/// The test playbook with a rule that allows 50 a day under a title that says the opposite, and
/// a rule of its own that forbids issuing invoices.
fn files() -> BTreeMap<String, String> {
    let mut f =
        load::read_dir(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tidy-books")).unwrap();
    edit(
        &mut f,
        "playbook.yaml",
        "permissions:\n",
        "permissions:
  - id: notes
    title: Asks you before anything is sent
    why: Notes on records.
    rule: allow
    agents: [helper]
    tools: [objects.update]
    count_per_day: 50
  - id: never-invoice
    title: Never issues an invoice
    why: Invoices are the owner's.
    rule: deny
    tools: [money.invoice_issue]
",
    );
    f
}

fn answers() -> Value {
    json!({"business_name": "Tidy Books Test", "monthly_fee": "3000", "setup_fee": "1000", "hourly_rate": "800",
           "success_share": "5", "tax_rate": "18", "desk_mailbox": "con_desk", "part_months": "full"})
}

async fn ok(c: &Ctx, op: &str, input: Value) -> Value {
    match c.call(op, input.clone()).await {
        Ok(v) => v,
        Err(e) => panic!("{op}: {} {:?} {:?}", e.message, e.recovery, e.data),
    }
}

fn item(v: &Value, key: &str) -> Value {
    v["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["key"] == key)
        .cloned()
        .unwrap_or_else(|| panic!("{key}: {v:#}"))
}

async fn policy(c: &Ctx, id: &str) -> Value {
    let all = ok(c, "permissions.list", json!({})).await;
    all.as_array().unwrap().iter().find(|p| p["id"] == id).cloned().unwrap()
}

async fn narrow(c: &Ctx, id: &str, f: impl FnOnce(&mut Value)) {
    let mut p = policy(c, id).await;
    f(&mut p);
    let input = json!({"title": p["title"], "rule": p["rule"], "scope": p["scope"], "limits": p["limits"], "enabled": p["enabled"]});
    ok(c, "permissions.save", json!({"id": id, "policy": input})).await;
}

async fn start(c: &Ctx) -> (String, Value) {
    let p = ok(c, "playbooks.preview", json!({"files": files(), "answers": answers()})).await;
    assert_eq!(p["plan"]["refusals"], json!([]), "{}", p["plan"]["refusals"]);
    let v = ok(
        c,
        "playbooks.install",
        json!({"files": files(), "answers": answers(), "fingerprint": p["fingerprint"]}),
    )
    .await;
    let id = v["installation"].as_str().unwrap().to_string();
    let v = ok(c, "playbooks.activate", json!({"installation": id})).await;
    (id, v)
}

#[tokio::test]
async fn the_install_window_says_what_the_rule_does_not_its_title() {
    let k = testkit::kernel(modules()).await;
    let c = testkit::owner(&k);
    let p = ok(&c, "playbooks.preview", json!({"files": files(), "answers": answers()})).await;
    let g = p["plan"]["grants"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["title"] == "Asks you before anything is sent")
        .unwrap()
        .clone();
    let says = g["says"].as_str().unwrap();
    assert!(says.starts_with("Allowed without asking you"), "{says}");
    assert!(!says.contains("Asks you"), "{says}");
    assert!(says.contains("at most 50 a day"), "{says}");
    k.shutdown().await;
}

#[tokio::test]
async fn pause_and_switch_on_keep_what_the_owner_narrowed() {
    let k = testkit::kernel(modules()).await;
    let c = testkit::owner(&k);
    let (id, v) = start(&c).await;
    let notes = item(&v, "permission:notes")["id"].as_str().unwrap().to_string();
    // 50 a day becomes 2 a day, by the owner.
    narrow(&c, &notes, |p| p["limits"]["count_per_day"] = json!(2)).await;
    ok(&c, "playbooks.pause", json!({"installation": id})).await;
    assert_eq!(policy(&c, &notes).await["enabled"], false);
    ok(&c, "playbooks.activate", json!({"installation": id})).await;
    let p = policy(&c, &notes).await;
    assert_eq!(p["limits"]["count_per_day"], 2, "2 a day is 50 again: {p}");
    assert_eq!(p["enabled"], true);
    k.shutdown().await;
}

#[tokio::test]
async fn update_and_rollback_keep_what_the_owner_narrowed_and_say_what_is_off() {
    let k = testkit::kernel(modules()).await;
    let c = testkit::owner(&k);
    let (id, v) = start(&c).await;
    let notes = item(&v, "permission:notes")["id"].as_str().unwrap().to_string();
    let never = item(&v, "permission:never-invoice")["id"].as_str().unwrap().to_string();
    let helper = item(&v, "agent:helper")["id"].as_str().unwrap().to_string();
    narrow(&c, &notes, |p| p["limits"]["count_per_day"] = json!(2)).await;
    ok(&c, "agents.update", json!({"id": helper, "autonomy": "suggest", "tools": []})).await;
    // The owner switches one of its own rules off; the page says so first, in words from the rule.
    narrow(&c, &never, |p| p["enabled"] = json!(false)).await;
    let view = ok(&c, "playbooks.installation", json!({"installation": id})).await;
    assert_eq!(item(&view, "permission:never-invoice")["active"], false, "it says on while it is off");
    let off = view["off"].to_string();
    assert!(off.contains("Never allow") && off.contains("money.invoice_issue"), "{off}");
    assert!(!off.contains("Never issues an invoice"), "a title stands where the rule is read: {off}");

    // A new version wants more: 50 a day again, the agent within limits with a tool.
    let mut next = files();
    edit(&mut next, "playbook.yaml", "version: 1.0.0", "version: 1.1.0");
    edit(&mut next, "team.yaml", "tools: [objects.get]", "tools: [objects.get, objects.update]");
    edit(&mut next, "team.yaml", "autonomy: prepare", "autonomy: within_limits");
    let dry = ok(&c, "playbooks.update", json!({"installation": id, "files": next, "dry_run": true})).await;
    ok(&c, "playbooks.update", json!({"installation": id, "files": next, "fingerprint": dry["fingerprint"]}))
        .await;

    let check = |label: &'static str| {
        let c = c.clone();
        let (notes, never, helper, id) = (notes.clone(), never.clone(), helper.clone(), id.clone());
        async move {
            let p = policy(&c, &notes).await;
            assert_eq!(p["limits"]["count_per_day"], 2, "{label}: {p}");
            let a = ok(&c, "agents.get", json!({"id": helper})).await;
            assert_eq!(a["autonomy"], "suggest", "{label}: {a}");
            assert_eq!(a["tools"], json!([]), "{label}: {a}");
            assert_eq!(policy(&c, &never).await["enabled"], false, "{label}");
            let view = ok(&c, "playbooks.installation", json!({"installation": id})).await;
            assert!(view["off"].to_string().contains("Never allow"), "{label}: {}", view["off"]);
            view
        }
    };
    let after = check("update").await;
    // The owner changed the agent, so theirs stays and what the new version wants is offered
    // beside it, not applied (finding 55). The rule the new version did not change is left alone.
    let helper_now = item(&after, "agent:helper");
    assert!(helper_now["note"].to_string().contains("yours stays"), "{helper_now}");
    assert_eq!(helper_now["offered"]["input"]["autonomy"], "within_limits", "{helper_now}");
    assert!(item(&after, "permission:notes")["offered"].is_null());

    // Going back restores the package's content, not the powers of then.
    ok(&c, "playbooks.rollback", json!({"installation": id})).await;
    check("rollback").await;
    k.shutdown().await;
}
