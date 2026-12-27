//! The figures the ready-made dashboards for agents, AI, margins, conversion and workflows rest on:
//! worked out in code, the same as the records say.
use chausar_business::Business;
use chausar_dashboards::Dashboards;
use chausar_kernel::testkit::{self, owner};
use chausar_kernel::{Ctx, Kernel};
use serde_json::{Value, json};

mod support;

async fn engine() -> (Kernel, Ctx) {
    let k = testkit::kernel(vec![Box::new(Business), Box::new(Dashboards), Box::new(support::Others)]).await;
    let c = owner(&k);
    (k, c)
}
async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

#[tokio::test]
async fn conversion_counts_what_the_leads_say_and_nothing_else() {
    let (_k, c) = engine().await;
    // Nothing yet: no rate is made up.
    let none = call(&c, "dashboards.conversion", json!({"show": "rate"})).await;
    assert_eq!(none["groups"].as_array().unwrap().len(), 0);
    let mut ids = vec![];
    for n in ["A", "B", "C", "D"] {
        ids.push(
            call(&c, "objects.create", json!({"type": "lead", "fields": {"name": n}})).await["id"].clone(),
        );
    }
    for (i, events) in
        [vec!["contact", "qualify", "convert"], vec!["contact", "qualify"], vec!["contact", "lose"], vec![]]
            .into_iter()
            .enumerate()
    {
        for e in events {
            call(&c, "objects.move", json!({"id": ids[i], "event": e})).await;
        }
    }
    let steps = call(&c, "dashboards.conversion", json!({"show": "steps"})).await;
    let n: Vec<i64> =
        steps["groups"].as_array().unwrap().iter().map(|g| g["count"].as_i64().unwrap()).collect();
    // All four; being worked or won = contacted, qualified or converted (2, the lost one is not
    // counted); qualified or converted (2); converted (1).
    assert_eq!(n, vec![4, 2, 2, 1]);
    let rate = call(&c, "dashboards.conversion", json!({"show": "rate"})).await;
    assert_eq!(rate["groups"][0]["measures"]["percent"], 25);
}

#[tokio::test]
async fn margins_are_the_money_modules_own_figures() {
    let (_k, c) = engine().await;
    let cust =
        call(&c, "objects.create", json!({"type": "customer", "fields": {"name": "Asha Traders"}})).await;
    let inv = call(
        &c,
        "money.invoice_create",
        json!({"customer": cust["id"], "lines": [{"description": "Work", "unit_minor": 500_000}]}),
    )
    .await;
    call(&c, "money.invoice_issue", json!({"id": inv["id"]})).await;
    let truth = call(&c, "money.profit_by_customer", json!({})).await;
    let m = call(&c, "dashboards.margins", json!({})).await;
    let g = &m["groups"][0];
    assert_eq!(g["key"]["customer"], "Asha Traders");
    assert_eq!(g["measures"]["earned"]["minor"], truth[0]["earned"]["minor"]);
    assert_eq!(g["measures"]["profit"]["minor"], truth[0]["profit"]);
}

#[tokio::test]
async fn agent_work_ai_usage_and_workflow_health_are_counted_from_what_ran() {
    let (_k, c) = engine().await;
    // Three runs in the window (the fourth is 40 days old): two done, one failed.
    let r = call(&c, "dashboards.agent_work", json!({"by": "state", "days": 30})).await;
    assert_eq!(r["total"], 3);
    let by = |v: &Value, key: &str, name: &str| {
        v["groups"]
            .as_array()
            .unwrap()
            .iter()
            .find(|g| g["key"][key] == name)
            .cloned()
            .unwrap_or_else(|| panic!("{name} in {v}"))
    };
    assert_eq!(by(&r, "state", "Done")["count"], 2);
    assert_eq!(by(&r, "state", "Failed")["measures"]["stuck"], 1);
    let wide = call(&c, "dashboards.agent_work", json!({"by": "agent", "days": 90})).await;
    assert_eq!(wide["total"], 4);
    assert_eq!(by(&wide, "agent", "ag_b")["count"], 2);
    // Tokens add up in and out; the cost is kept only where a cost is known, in US cents.
    let u = call(&c, "dashboards.ai_usage", json!({"by": "model"})).await;
    assert_eq!(u["groups"][0]["measures"]["tokens"], 1200);
    assert_eq!(u["groups"][0]["measures"]["cost"], json!({"minor": 2, "currency": "USD"}));
    assert!(u["groups"][1]["measures"].get("cost").is_none(), "no cost is made up: {u}");
    let w = call(&c, "dashboards.workflow_health", json!({"by": "workflow"})).await;
    assert_eq!(by(&w, "workflow", "Chase invoices")["measures"]["failed"], 1);
    assert_eq!(w["total"], 3);
    let ids: Vec<String> = call(&c, "dashboards.templates", json!({}))
        .await
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap().to_string())
        .collect();
    for want in ["agents", "ai_usage", "margins", "conversion", "workflows"] {
        assert!(ids.iter().any(|i| i == want), "{want} in {ids:?}");
    }
}
