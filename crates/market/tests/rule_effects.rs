//! Safety finding 68, the playbook's half: a rule may name a kind of action next to its tools, to say
//! that a call of them may also send. Then it is held to what a tool that always sends is held to,
//! and the question says so in words; without one, it says that sending still asks.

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
fn answers() -> Value {
    json!({"business_name": "Tidy Books Test", "monthly_fee": "3000", "setup_fee": "1000", "hourly_rate": "800",
           "success_share": "5", "tax_rate": "18", "desk_mailbox": "con_desk", "part_months": "full"})
}
/// The test playbook with one more rule, written as given.
fn with(rule: &str) -> BTreeMap<String, String> {
    let mut f =
        load::read_dir(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tidy-books")).unwrap();
    let t = f.get_mut("playbook.yaml").unwrap();
    assert!(t.contains("permissions:\n"));
    *t = t.replacen("permissions:\n", &format!("permissions:\n{rule}"), 1);
    f
}
async fn preview(c: &Ctx, rule: &str) -> (Vec<String>, String) {
    let p = c.call("playbooks.preview", json!({"files": with(rule), "answers": answers()})).await.unwrap();
    let refusals =
        p["plan"]["refusals"].as_array().unwrap().iter().map(|r| r.as_str().unwrap().to_string()).collect();
    let says = p["plan"]["grants"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["title"] == "Hours")
        .map(|g| g["says"].as_str().unwrap().to_string());
    (refusals, says.unwrap_or_default())
}

const RULE: &str = "  - id: x
    title: Hours
    why: The helper checks opening hours.
    rule: allow
    tools: [workflows.http]
    agents: [helper]
";

#[tokio::test(flavor = "multi_thread")]
async fn a_rule_that_may_also_send_says_so_and_is_held_like_one_that_sends() {
    let k = testkit::kernel(modules()).await;
    let c = testkit::owner(&k);

    // Without a kind: allowed as it is, and the question says sending still asks.
    let (refusals, says) = preview(&c, RULE).await;
    assert!(!refusals.iter().any(|r| r.contains("Hours")), "{refusals:#?}");
    assert!(says.contains("such as send something out, still asks you"), "{says}");

    // Naming send: refused without a daily count, as a tool that always sends would be.
    let (refusals, _) = preview(&c, &format!("{RULE}    effects: [send]\n")).await;
    assert!(
        refusals.iter().any(|r| r.contains("\"Hours\" reaches outside Chausar with no daily count")),
        "{refusals:#?}"
    );

    // With one: allowed, and said in words.
    let (refusals, says) = preview(&c, &format!("{RULE}    effects: [send]\n    count_per_day: 20\n")).await;
    assert!(!refusals.iter().any(|r| r.contains("Hours")), "{refusals:#?}");
    assert!(
        says.contains("also when a call of these sends to people or other services")
            && says.contains("at most 20 a day"),
        "{says}"
    );

    // Spending named: a money limit from a question is needed.
    let (refusals, _) = preview(&c, &format!("{RULE}    effects: [spend]\n    count_per_day: 20\n")).await;
    assert!(refusals.iter().any(|r| r.contains("\"Hours\" spends money with no limit")), "{refusals:#?}");

    // Deleting is never a playbook's to allow; nor are kinds without tools.
    let (refusals, _) = preview(&c, &format!("{RULE}    effects: [delete]\n    count_per_day: 20\n")).await;
    assert!(
        refusals.iter().any(|r| r.contains("\"Hours\" would allow what deletes things for good")),
        "{refusals:#?}"
    );
    let bare = RULE.replace(
        "    tools: [workflows.http]\n",
        "    tools: []\n    effects: [send]\n    count_per_day: 20\n",
    );
    let (refusals, _) = preview(&c, &bare).await;
    assert!(
        refusals.iter().any(|r| r.contains("\"Hours\" allows without naming its tools")),
        "{refusals:#?}"
    );
    k.shutdown().await;
}
