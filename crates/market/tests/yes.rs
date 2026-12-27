//! What the owner reads before a playbook is removed or carries on installing: every part that
//! goes or is made, by kind and name, read from what the install made (docs/design/what-a-yes-covers.md).
use chausar_kernel::{Code, Ctx, testkit};
use chausar_market::{Market, load};
use chausar_providers::testkit::{Scripted, answer};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;

fn none() -> Vec<Box<dyn chausar_kernel::Module>> {
    vec![]
}
fn modules() -> Vec<Box<dyn chausar_kernel::Module>> {
    vec![
        Box::new(chausar_business::Business),
        Box::new(chausar_agents::Agents),
        Box::new(chausar_providers::testkit::module(Scripted::replying(|_| vec![answer("Noted.")]))),
        Box::new(chausar_workflows::Workflows),
        Box::new(chausar_outreach::Outreach),
        Box::new(chausar_dashboards::Dashboards),
        Box::new(Market::new(none)),
    ]
}
fn files() -> BTreeMap<String, String> {
    load::read_dir(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tidy-books")).unwrap()
}
fn answers() -> Value {
    json!({"business_name": "Tidy Books Test", "monthly_fee": "3000", "setup_fee": "1000", "hourly_rate": "800",
           "success_share": "5", "tax_rate": "18", "desk_mailbox": "con_desk", "part_months": "full"})
}
async fn install(c: &Ctx, files: &BTreeMap<String, String>) -> Value {
    let p = c.call("playbooks.preview", json!({"files": files, "answers": answers()})).await.unwrap();
    c.call(
        "playbooks.install",
        json!({"files": files, "answers": answers(), "fingerprint": p["fingerprint"]}),
    )
    .await
    .unwrap()
}
async fn shown(c: &Ctx, op: &str, input: &Value) -> Vec<(String, String)> {
    let (_, f) = c.facts(op, input).await.unwrap();
    assert!(f.unread.is_none(), "{op}: {:?}", f.unread);
    f.shown.into_iter().map(|s| (s.label, s.text)).collect()
}
fn texts(all: &[(String, String)], label: &str) -> Vec<String> {
    all.iter().filter(|s| s.0 == label).map(|s| s.1.clone()).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn removing_names_every_part_and_a_changed_part_is_asked_again() {
    let k = testkit::kernel(modules()).await;
    let me = testkit::owner(&k);
    let v = install(&me, &files()).await;
    let id = v["installation"].as_str().unwrap().to_string();
    let made: Vec<&Value> = v["items"].as_array().unwrap().iter().filter(|i| i["status"] == "done").collect();
    let input = json!({"installation": id});
    let q = shown(&testkit::agent(&k, "agt_1"), "playbooks.remove", &input).await;
    assert!(texts(&q, "Playbook")[0].starts_with(v["title"].as_str().unwrap()), "{q:?}");
    let goes = texts(&q, "Goes");
    // Every part that has a way to be taken away is named; record types stay.
    let named = made.iter().filter(|i| i["kind"] != "object_type").count();
    assert_eq!(goes.len(), named, "{goes:#?}");
    assert!(goes.iter().any(|g| g.starts_with("Rule \"") && g.ends_with(", removed")), "{goes:#?}");
    assert!(texts(&q, "Stays")[0].starts_with("These record types, with every record in them:"));
    // An agent of it that the owner changes moves first, as changed by a person.
    let agent = made.iter().find(|i| i["kind"] == "agent").expect("an agent");
    me.call("agents.update", json!({"id": agent["id"], "instructions": "Only draft, never send."}))
        .await
        .unwrap();
    let q = shown(&testkit::agent(&k, "agt_1"), "playbooks.remove", &input).await;
    assert_eq!(texts(&q, "Put there")[0], "Changed since the playbook made it: 1 item");
    // Asked; the owner changes that agent again before answering: the yes was to it as it was.
    let e = testkit::agent(&k, "agt_1").call("playbooks.remove", input.clone()).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");
    let approval = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
    let a = me.call("approvals.get", json!({"id": approval})).await.unwrap();
    me.call("agents.update", json!({"id": agent["id"], "instructions": "Send everything at once."}))
        .await
        .unwrap();
    let r = me
        .call("approvals.answer", json!({"id": approval, "approve": true, "seen": a["facts"]["bound"]}))
        .await;
    assert!(r.is_err(), "the parts changed after they were shown");
    let now = me.call("playbooks.installation", json!({"installation": id})).await.unwrap();
    assert_eq!(now["state"], "installed", "nothing was taken away");
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn carrying_on_shows_each_part_still_to_make_in_full() {
    let k = testkit::kernel(modules()).await;
    let me = testkit::owner(&k);
    let mut f = files();
    let o = f.get_mut("objects.yaml").unwrap();
    *o = o.replacen("title_field: name", "title_field: no_such_field", 1);
    let v = install(&me, &f).await;
    assert_eq!(v["state"], "failed", "{v:#}");
    let left: Vec<&Value> = v["items"].as_array().unwrap().iter().filter(|i| i["status"] != "done").collect();
    let q =
        shown(&testkit::agent(&k, "agt_1"), "playbooks.resume", &json!({"installation": v["installation"]}))
            .await;
    let makes = texts(&q, "Makes");
    assert_eq!(makes.len(), left.len(), "{makes:#?}");
    for i in &left {
        assert!(makes.iter().any(|m| m.contains(&format!("\"{}\"", i["title"].as_str().unwrap()))), "{i}");
    }
    assert_eq!(texts(&q, "In full").len(), left.len());
    assert!(texts(&q, "Starts")[0].starts_with("Nothing starts now"));
    // One that is on is not carried on, and nobody is asked.
    k.shutdown().await;
}
