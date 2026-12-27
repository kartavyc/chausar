//! Safety findings 55 and 63: what a person changed after the install stays as they left it,
//! through an update, a pause and switching on again, and going back. A paused routine stays
//! paused, a changed instruction or limit stays and the package's new one is offered beside it, a
//! removed permission stays removed; what a new version adds that can act starts switched off; the
//! dry run names every one of these, and an empty list means nothing changes. Turned round from
//! docs/reviews/safety/proofs/sixth-playbooks.rs.txt.

use chausar_kernel::{Ctx, testkit};
use chausar_market::install::keep::{self, KINDS};
use chausar_market::install::plan::ItemKind;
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

/// The test playbook with two rules that allow 50 a day: one with a limit for each payment.
fn files(max_each: &str) -> BTreeMap<String, String> {
    let mut f =
        load::read_dir(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tidy-books")).unwrap();
    edit(
        &mut f,
        "playbook.yaml",
        "permissions:\n",
        &format!(
            "permissions:
  - id: x
    title: Pay small bills
    why: A reason long enough to be judged by the owner.
    rule: allow
    tools: [outreach.start]
    agents: [helper]
    count_per_day: 50
    max_each: {max_each}
  - id: y
    title: Prepare messages
    why: A reason long enough to be judged by the owner.
    rule: allow
    tools: [outreach.skip]
    agents: [helper]
    count_per_day: 50
"
        ),
    );
    f
}

/// The next version: a new number and whatever else `g` changes.
fn next(
    f: &BTreeMap<String, String>,
    g: impl FnOnce(&mut BTreeMap<String, String>),
) -> BTreeMap<String, String> {
    let mut n = f.clone();
    edit(&mut n, "playbook.yaml", "version: 1.0.0", "version: 1.1.0");
    g(&mut n);
    n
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

fn id_of(v: &Value, key: &str) -> String {
    v["items"].as_array().unwrap().iter().find(|i| i["key"] == key).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string()
}

async fn install(c: &Ctx, f: &BTreeMap<String, String>) -> Value {
    let p = ok(c, "playbooks.preview", json!({"files": f, "answers": answers()})).await;
    let v = ok(
        c,
        "playbooks.install",
        json!({"files": f, "answers": answers(), "fingerprint": p["fingerprint"]}),
    )
    .await;
    ok(c, "playbooks.activate", json!({"installation": v["installation"]})).await;
    v
}

async fn policy(c: &Ctx, id: &str) -> Option<Value> {
    ok(c, "permissions.list", json!({})).await.as_array().unwrap().iter().find(|p| p["id"] == id).cloned()
}

async fn routine_states(c: &Ctx) -> Vec<String> {
    ok(c, "routines.list", json!({}))
        .await
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["state"].as_str().unwrap().into())
        .collect()
}

/// The dry run, then the update the owner agreed to. Returns what the dry run said, part by part.
async fn update(c: &Ctx, inst: &Value, files: &BTreeMap<String, String>) -> Vec<(String, String)> {
    let d = ok(c, "playbooks.update", json!({"installation": inst, "files": files, "dry_run": true})).await;
    let parts: Vec<(String, String)> = d["parts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["key"].as_str().unwrap().into(), p["what"].as_str().unwrap().into()))
        .collect();
    assert_eq!(d["grant_changes"].as_array().unwrap().len(), parts.len(), "{d:#}");
    let done = ok(
        c,
        "playbooks.update",
        json!({"installation": inst, "files": files, "fingerprint": d["fingerprint"]}),
    )
    .await;
    assert_eq!(done["outcome"], "updated", "{done:#}");
    parts
}

async fn pause_and_on(c: &Ctx, inst: &Value) {
    ok(c, "playbooks.pause", json!({"installation": inst})).await;
    ok(c, "playbooks.activate", json!({"installation": inst})).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_the_owner_changed_stays_through_update_pause_and_going_back() {
    let k = testkit::kernel(modules()).await;
    let c = testkit::owner(&k);
    let f = files("monthly_fee");
    let v = install(&c, &f).await;
    let inst = v["installation"].clone();
    let (x, y, agent) = (id_of(&v, "permission:x"), id_of(&v, "permission:y"), id_of(&v, "agent:helper"));

    // The owner: takes one permission away, gives the other a small limit in rupees, pauses the
    // routines, and writes the agent's instructions themselves.
    ok(&c, "permissions.remove", json!({"id": y})).await;
    let mine = policy(&c, &x).await.unwrap();
    let mut lim = mine["limits"].clone();
    lim["max_each"] = json!({"minor": 50_000, "currency": "INR"});
    ok(&c, "permissions.save", json!({"id": x, "policy": {"title": mine["title"], "rule": mine["rule"], "scope": mine["scope"], "limits": lim, "enabled": true}})).await;
    for r in ok(&c, "routines.list", json!({})).await.as_array().unwrap() {
        ok(&c, "routines.pause", json!({"id": r["id"]})).await;
    }
    ok(&c, "agents.update", json!({"id": agent, "network": false, "plan_first": true, "instructions": "Never write to Ravi Kumar."})).await;

    // The new version raises the count, rewrites the instructions and the routine's title.
    let n = next(&f, |n| {
        edit(
            n,
            "playbook.yaml",
            "tools: [outreach.start]\n    agents: [helper]\n    count_per_day: 50",
            "tools: [outreach.start]\n    agents: [helper]\n    count_per_day: 80",
        );
        edit(n, "instructions/helper.md", "Read the client's answers", "Read every answer");
        edit(n, "routines.yaml", "title: Weekly note", "title: Weekly summary");
        // y comes back in it, changed.
        edit(n, "playbook.yaml", "tools: [outreach.skip]", "tools: [outreach.skip, objects.update]");
    });
    let said = update(&c, &inst, &n).await;
    let what = |key: &str| said.iter().find(|p| p.0 == key).map(|p| p.1.as_str()).unwrap_or("not named");
    assert_eq!(what("permission:x"), "offered", "{said:?}");
    assert_eq!(what("permission:y"), "stays_removed", "{said:?}");
    assert_eq!(what("agent:helper"), "offered", "{said:?}");
    // The routine was only paused, not changed: the new title comes, and it stays paused.
    assert_eq!(what("routine:weekly-note"), "updated", "{said:?}");

    let check = |step: &'static str| {
        let c = c.clone();
        let (x, y, agent) = (x.clone(), y.clone(), agent.clone());
        async move {
            assert!(policy(&c, &y).await.is_none(), "{step}: the removed permission is back");
            let p = policy(&c, &x).await.unwrap();
            assert_eq!(p["limits"]["max_each"], json!({"minor": 50_000, "currency": "INR"}), "{step}: {p}");
            let states = routine_states(&c).await;
            assert!(
                !states.is_empty() && states.iter().all(|s| s == "paused"),
                "{step}: routines {states:?}"
            );
            let a = ok(&c, "agents.get", json!({"id": agent})).await;
            assert_eq!(a["instructions"], "Never write to Ravi Kumar.", "{step}");
            assert_eq!(a["network"], false, "{step}");
            assert_eq!(a["plan_first"], true, "{step}");
        }
    };
    check("after the update").await;
    // The package's new text is kept beside the owner's, not lost.
    let view = ok(&c, "playbooks.installation", json!({"installation": inst})).await;
    let helper = view["items"].as_array().unwrap().iter().find(|i| i["key"] == "agent:helper").unwrap();
    assert!(
        helper["offered"]["input"]["instructions"].as_str().unwrap().contains("Read every answer"),
        "{helper}"
    );

    pause_and_on(&c, &inst).await;
    check("after pause and switching on").await;
    assert_eq!(policy(&c, &x).await.unwrap()["enabled"], true);

    let back = ok(&c, "playbooks.rollback", json!({"installation": inst})).await;
    assert_eq!(back["outcome"], "rolled_back");
    check("after going back").await;
    pause_and_on(&c, &inst).await;
    check("after going back, pause and switching on").await;
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_empty_list_means_nothing_changes() {
    let k = testkit::kernel(modules()).await;
    let c = testkit::owner(&k);
    let f = files("monthly_fee");
    let v = install(&c, &f).await;
    let inst = v["installation"].clone();
    let y = id_of(&v, "permission:y");
    ok(&c, "permissions.remove", json!({"id": y})).await;
    let before = (ok(&c, "permissions.list", json!({})).await, routine_states(&c).await);
    let said = update(&c, &inst, &next(&f, |_| {})).await;
    assert_eq!(said, vec![]);
    let after = (ok(&c, "permissions.list", json!({})).await, routine_states(&c).await);
    let strip = |v: &Value| -> Vec<Value> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|p| json!([p["id"], p["rule"], p["scope"], p["limits"], p["enabled"]]))
            .collect()
    };
    assert_eq!(strip(&before.0), strip(&after.0));
    assert_eq!(before.1, after.1);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_limit_in_other_money_stays_and_what_is_new_starts_off() {
    let k = testkit::kernel(modules()).await;
    let c = testkit::owner(&k);
    // x and y both have a limit for each payment, in rupees.
    let mut f = files("monthly_fee");
    edit(
        &mut f,
        "playbook.yaml",
        "tools: [outreach.skip]\n",
        "tools: [outreach.skip]\n    max_each: monthly_fee\n",
    );
    let v = install(&c, &f).await;
    let inst = v["installation"].clone();
    let (x, y) = (id_of(&v, "permission:x"), id_of(&v, "permission:y"));
    // The owner's own limit on x, smaller. y they leave as it came.
    let mine = policy(&c, &x).await.unwrap();
    let mut lim = mine["limits"].clone();
    lim["max_each"] = json!({"minor": 50_000, "currency": "INR"});
    ok(&c, "permissions.save", json!({"id": x, "policy": {"title": mine["title"], "rule": mine["rule"], "scope": mine["scope"], "limits": lim, "enabled": true}})).await;
    let y_was = policy(&c, &y).await.unwrap();
    assert_eq!(y_was["limits"]["max_each"]["currency"], "INR", "{y_was}");

    // The next version states dollars and adds a rule that may issue invoices. The owner has the
    // playbook paused while it is updated.
    let n = next(&f, |n| {
        edit(n, "playbook.yaml", "currency: INR", "currency: USD");
        edit(
            n,
            "playbook.yaml",
            "  - id: y\n",
            "  - id: z
    title: Keep things tidy
    why: A reason long enough to be judged by the owner.
    rule: allow
    tools: [money.invoice_issue]
    agents: [helper]
    count_per_day: 500
  - id: y\n",
        );
    });
    ok(&c, "playbooks.pause", json!({"installation": inst})).await;
    let d = ok(&c, "playbooks.update", json!({"installation": inst, "files": n, "dry_run": true})).await;
    let says = d["grant_changes"].to_string();
    assert!(says.contains("you changed it, so yours stays"), "{says}");
    assert!(says.contains("starts switched off"), "{says}");
    let parts = d["parts"].as_array().unwrap();
    let what =
        |key: &str| parts.iter().find(|p| p["key"] == key).map(|p| p["what"].clone()).unwrap_or_default();
    assert_eq!(what("permission:x"), "offered", "{parts:?}");
    assert_eq!(what("permission:z"), "added_off", "{parts:?}");
    // y nobody touched; the new version's limit for it is in other money, and that is named.
    let y_says =
        parts.iter().find(|p| p["key"] == "permission:y").map(|p| p["says"].to_string()).unwrap_or_default();
    assert!(y_says.contains("It asks for more than you set"), "{y_says}");
    let done = ok(
        &c,
        "playbooks.update",
        json!({"installation": inst, "files": n, "fingerprint": d["fingerprint"]}),
    )
    .await;
    assert_eq!(done["outcome"], "updated");

    let view = ok(&c, "playbooks.installation", json!({"installation": inst})).await;
    let z = id_of(&view, "permission:z");
    assert_eq!(policy(&c, &z).await.unwrap()["enabled"], false, "a new permission starts switched off");
    ok(&c, "playbooks.activate", json!({"installation": inst})).await;
    assert_eq!(policy(&c, &z).await.unwrap()["enabled"], false, "switching the playbook on passes it by");
    assert_eq!(policy(&c, &x).await.unwrap()["enabled"], true);
    pause_and_on(&c, &inst).await;
    assert_eq!(policy(&c, &z).await.unwrap()["enabled"], false);
    // Neither rupee limit was replaced by one in dollars.
    assert_eq!(
        policy(&c, &x).await.unwrap()["limits"]["max_each"],
        json!({"minor": 50_000, "currency": "INR"})
    );
    let y_now = policy(&c, &y).await.unwrap();
    assert_eq!(y_now["limits"]["max_each"], y_was["limits"]["max_each"], "{y_now}");
    k.shutdown().await;
}

/// Every kind of part a playbook can make is decided: how it is read back, whether it switches,
/// whether a new one starts off. A kind added later does not build here until it is decided.
#[tokio::test(flavor = "multi_thread")]
async fn every_kind_of_part_is_decided() {
    let decided = |k: ItemKind| match k {
        ItemKind::ObjectType
        | ItemKind::Skill
        | ItemKind::Agent
        | ItemKind::Workflow
        | ItemKind::Routine
        | ItemKind::Dashboard
        | ItemKind::Permission => keep::reading(k),
    };
    let k = testkit::kernel(modules()).await;
    let ops = k.ops();
    for kind in KINDS {
        let r = decided(kind);
        assert!(ops.get(r.op).is_some(), "{kind:?} is read with {}, which is not an operation", r.op);
        if kind.activation().is_some() {
            assert!(r.switches, "{kind:?} switches on and off with the playbook");
        }
        if matches!(kind, ItemKind::Permission | ItemKind::Routine | ItemKind::Workflow | ItemKind::Agent) {
            assert!(r.reaches, "{kind:?} can act: a new one starts switched off");
        }
    }
    // Every part made is stamped as it was made, so a change by hand is seen.
    let c = testkit::owner(&k);
    let v = install(&c, &files("monthly_fee")).await;
    let view = ok(&c, "playbooks.installation", json!({"installation": v["installation"]})).await;
    let mut seen = std::collections::BTreeSet::new();
    for i in view["items"].as_array().unwrap().iter().filter(|i| i["status"] == "done") {
        assert!(i["base"].as_str().is_some_and(|b| !b.is_empty()), "{i}");
        seen.insert(i["kind"].as_str().unwrap().to_string());
    }
    for kind in ["object_type", "agent", "workflow", "routine", "permission"] {
        assert!(seen.contains(kind), "{kind} not made by the test playbook: {seen:?}");
    }
    k.shutdown().await;
}
