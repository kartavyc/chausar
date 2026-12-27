//! Safety finding 74: an update that fails half way puts back all of it, which part belongs to the
//! playbook included, so pausing or removing the playbook still reaches every rule it made.
//! Turned round from docs/reviews/safety/proofs/seventh-half.rs.txt, `r7_an_update_that_fails_half_way`.

use chausar_kernel::{Ctx, testkit};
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
fn edit(f: &mut BTreeMap<String, String>, file: &str, g: impl FnOnce(&mut Value)) {
    let mut v: Value = serde_norway::from_str(&f[file]).unwrap();
    g(&mut v);
    let t = if file.ends_with(".json") { v.to_string() } else { serde_norway::to_string(&v).unwrap() };
    f.insert(file.into(), t);
}

/// Everything the playbook made, as it stands: what it is told, may do, and whether it is on.
async fn dump(c: &Ctx) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for (op, keys) in [
        ("agents.list", ["name", "instructions", "tools", "autonomy", "state", "skills"]),
        ("permissions.list", ["title", "rule", "scope", "limits", "enabled", "origin"]),
        ("routines.list", ["title", "state", "schedule", "do", "when", "quiet"]),
        ("workflows.list", ["title", "state", "version", "live_version", "live", "published"]),
        ("skills.list", ["name", "state", "description", "on", "a", "b"]),
        ("dashboards.list", ["title", "state", "name", "pages", "a", "b"]),
    ] {
        let v = c.call(op, json!({})).await.unwrap_or_default();
        let l = v.as_array().cloned().unwrap_or_else(|| {
            v.as_object()
                .into_iter()
                .flat_map(|o| o.values())
                .filter_map(|x| x.as_array())
                .flatten()
                .cloned()
                .collect()
        });
        for x in l {
            let full = if op == "agents.list" {
                c.call("agents.get", json!({"id": x["id"]})).await.unwrap_or(x.clone())
            } else {
                x.clone()
            };
            let s: Vec<String> =
                keys.iter().filter(|k| !full[**k].is_null()).map(|k| format!("{k}={}", full[*k])).collect();
            out.insert(format!("{op} {}", x["id"].as_str().unwrap_or("?")), s.join(" "));
        }
    }
    out
}

/// The rules of the test playbook, as `permissions.list` has them: title, limits and whether on.
async fn rules(c: &Ctx) -> Vec<(String, Value, bool)> {
    let v = c.call("permissions.list", json!({})).await.unwrap();
    let l = v.as_array().cloned().unwrap_or_else(|| {
        v.as_object()
            .into_iter()
            .flat_map(|o| o.values())
            .filter_map(|x| x.as_array())
            .flatten()
            .cloned()
            .collect()
    });
    l.iter()
        .filter(|p| p["title"].as_str().is_some_and(|t| t.starts_with("Rule ")))
        .map(|p| {
            (
                p["title"].as_str().unwrap().to_string(),
                p["limits"]["count_per_day"].clone(),
                p["enabled"] == true,
            )
        })
        .collect()
}

/// `PUT_BACK_FAILS` is one switch for the whole process, so these two never run side by side.
static ALONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[tokio::test(flavor = "multi_thread")]
async fn an_update_that_fails_half_way_puts_all_of_it_back() {
    let _alone = ALONE.lock().await;
    let k = testkit::kernel(modules()).await;
    let c = testkit::owner(&k);
    let rule = |id: &str, n: u32| json!({"id": id, "title": format!("Rule {id}"), "why": "A reason long enough to be judged by the owner.", "rule": "allow", "tools": ["outreach.start"], "agents": ["helper"], "count_per_day": n});
    let mut f = files();
    edit(&mut f, "playbook.yaml", |y| y["permissions"] = json!([rule("x", 50), rule("y", 50)]));
    let p = c.call("playbooks.preview", json!({"files": f, "answers": answers()})).await.unwrap();
    let v = c
        .call("playbooks.install", json!({"files": f, "answers": answers(), "fingerprint": p["fingerprint"]}))
        .await
        .unwrap();
    let id = v["installation"].clone();
    let item = |key: &str| {
        v["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["key"] == key)
            .map(|i| i["id"].clone())
            .unwrap_or_default()
    };
    c.call("playbooks.activate", json!({"installation": id})).await.unwrap();
    c.call("permissions.remove", json!({"id": item("permission:y")})).await.unwrap();
    let before = dump(&c).await;

    // The next version widens the rules, adds one, and brings a dashboard that cannot be made.
    let mut n = f.clone();
    edit(&mut n, "playbook.yaml", |y| {
        y["version"] = json!("1.1.0");
        y["permissions"] = json!([rule("x", 500), rule("y", 500), rule("z", 500)]);
    });
    edit(
        &mut n,
        "measure.yaml",
        |y| y["dashboards"] = json!([{"id": "bad", "title": "Bad", "pages": [{"id": "p", "title": "P", "widgets": [{"id": "w", "kind": "nothing_like_it", "title": "W", "layout": {"x": 0, "y": 0, "w": 4, "h": 2}, "query": {"op": "no.such_operation", "input": {}}}]}]}]),
    );
    let d =
        c.call("playbooks.update", json!({"installation": id, "files": n, "dry_run": true})).await.unwrap();
    let u = c
        .call("playbooks.update", json!({"installation": id, "files": n, "fingerprint": d["fingerprint"]}))
        .await
        .unwrap();
    assert_eq!(u["outcome"], "failed", "{u:#}");

    // All of it as it was: one Rule x, on, 50 a day, still the playbook's; nothing beside it.
    assert_eq!(dump(&c).await, before);
    assert_eq!(rules(&c).await, vec![("Rule x".to_string(), json!(50), true)]);
    // Still the playbook's: pausing it switches the rule off, removing it takes it away.
    c.call("playbooks.pause", json!({"installation": id})).await.unwrap();
    assert_eq!(rules(&c).await, vec![("Rule x".to_string(), json!(50), false)]);
    c.call("playbooks.remove", json!({"installation": id})).await.unwrap();
    assert_eq!(rules(&c).await, vec![]);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn when_putting_back_fails_too_only_rules_that_allow_fall_to_off() {
    let _alone = ALONE.lock().await;
    let k = testkit::kernel(modules()).await;
    let c = testkit::owner(&k);
    let rule = |id: &str, kind: &str| {
        let mut r = json!({"id": id, "title": format!("Rule {id}"), "why": "A reason long enough to be judged by the owner.", "rule": kind, "tools": ["outreach.start"], "agents": ["helper"]});
        if kind == "allow" {
            r["count_per_day"] = json!(50);
        }
        r
    };
    let mut f = files();
    edit(&mut f, "playbook.yaml", |y| {
        y["permissions"] = json!([rule("x", "allow"), rule("a", "ask"), rule("d", "deny")])
    });
    let p = c.call("playbooks.preview", json!({"files": f, "answers": answers()})).await.unwrap();
    let v = c
        .call("playbooks.install", json!({"files": f, "answers": answers(), "fingerprint": p["fingerprint"]}))
        .await
        .unwrap();
    let id = v["installation"].clone();
    c.call("playbooks.activate", json!({"installation": id})).await.unwrap();
    let mut n = f.clone();
    edit(&mut n, "playbook.yaml", |y| y["version"] = json!("1.1.0"));
    edit(
        &mut n,
        "measure.yaml",
        |y| y["dashboards"] = json!([{"id": "bad", "title": "Bad", "pages": [{"id": "p", "title": "P", "widgets": [{"id": "w", "kind": "nothing_like_it", "title": "W", "layout": {"x": 0, "y": 0, "w": 4, "h": 2}, "query": {"op": "no.such_operation", "input": {}}}]}]}]),
    );
    let d =
        c.call("playbooks.update", json!({"installation": id, "files": n, "dry_run": true})).await.unwrap();
    chausar_market::install::update::PUT_BACK_FAILS.store(true, std::sync::atomic::Ordering::SeqCst);
    let u = c
        .call("playbooks.update", json!({"installation": id, "files": n, "fingerprint": d["fingerprint"]}))
        .await;
    chausar_market::install::update::PUT_BACK_FAILS.store(false, std::sync::atomic::Ordering::SeqCst);
    let u = u.unwrap();
    let note = u["error"].as_str().unwrap();
    assert!(note.contains("allowed without asking are off until you switch them on: Rule x."), "{note}");
    assert!(note.contains("ask first or never allow stay on: Rule a, Rule d."), "{note}");
    let mut now = rules(&c).await;
    now.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        now,
        vec![
            ("Rule a".into(), Value::Null, true),
            ("Rule d".into(), Value::Null, true),
            ("Rule x".into(), json!(50), false)
        ]
    );
    k.shutdown().await;
}
