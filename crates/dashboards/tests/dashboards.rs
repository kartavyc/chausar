use chausar_business::Business;
use chausar_dashboards::Dashboards;
use chausar_kernel::testkit::{self, agent, owner};
use chausar_kernel::{Code, Ctx};
use chausar_server::Routes;
use serde_json::{Value, json};

mod support;

async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

#[tokio::test]
async fn templates_checks_versions_takeover_alerts_and_publication() {
    let k = testkit::kernel(vec![Box::new(Business), Box::new(Dashboards), Box::new(support::Others)]).await;
    let c = owner(&k);
    let cust =
        call(&c, "objects.create", json!({"type": "customer", "fields": {"name": "Asha", "city": "Pune"}}))
            .await;
    let inv = call(
        &c,
        "money.invoice_create",
        json!({"customer": cust["id"], "lines": [{"description": "Work", "unit_minor": 500_000}]}),
    )
    .await;
    call(&c, "money.invoice_issue", json!({"id": inv["id"]})).await;

    for t in call(&c, "dashboards.templates", json!({})).await.as_array().unwrap() {
        let d = call(&c, "dashboards.from_template", json!({"template": t["id"]})).await;
        let w = &d["pages"][0]["widgets"];
        let beside = w.as_array().unwrap().iter().skip(1).any(|x| x["layout"]["y"] == w[0]["layout"]["y"]);
        assert!(beside, "{}: the widgets use the width, not one under the other", t["id"]);
        let data = call(&c, "dashboards.data", json!({"id": d["id"]})).await;
        for (w, v) in data.as_object().unwrap() {
            assert!(v.get("error").is_none(), "{} {w}: {v}", t["id"]);
        }
    }
    // A widget that does not run is never saved; the problem is named.
    let e = c.call("dashboards.save", json!({"title": "Bad", "pages": [{"title": "P", "widgets": [
        {"kind": "stat", "title": "Nope", "query": {"type": "customer", "where": [{"field": "shoe_size", "op": "eq", "value": 1}]}},
        {"kind": "stat", "title": "Writes", "query": {"op": "money.invoice_issue", "input": {}}}]}]})).await.unwrap_err();
    assert_eq!(e.code, Code::InvalidInput);
    assert_eq!(e.data.unwrap()["problems"].as_array().unwrap().len(), 2);

    let d = call(&c, "dashboards.save", json!({"title": "Owed", "pages": [{"title": "P", "widgets": [
        {"kind": "stat", "title": "Owed", "query": {"type": "invoice", "measures": [{"fn": "sum", "field": "balance", "as": "owed"}]}}]}]})).await;
    let id = d["id"].as_str().unwrap().to_string();
    assert_eq!(d["pages"][0]["widgets"][0]["layout"], json!({"x": 0, "y": 0, "w": 3, "h": 2}));
    let bot = agent(&k, "agt_1");
    let mut changed = d.clone();
    changed["title"] = json!("Owed by customers");
    let saved = call(
        &bot,
        "dashboards.save",
        json!({"id": id, "title": "Owed by customers", "pages": d["pages"], "version": 1}),
    )
    .await;
    assert_eq!(saved["version"], 2);
    let e = c
        .call("dashboards.save", json!({"id": id, "title": "x", "pages": d["pages"], "version": 1}))
        .await
        .unwrap_err();
    assert_eq!(e.code, Code::Conflict);
    call(&c, "dashboards.hold", json!({"id": id, "take": true})).await;
    let e = bot
        .call("dashboards.save", json!({"id": id, "title": "Agent again", "pages": d["pages"]}))
        .await
        .unwrap_err();
    assert_eq!(e.code, Code::NotAllowedNow);
    assert_eq!(
        bot.call("dashboards.hold", json!({"id": id, "take": false})).await.unwrap_err().code,
        Code::Denied
    );
    call(
        &bot,
        "dashboards.comment",
        json!({"id": id, "widget": "owed_1", "text": "Split this by customer?"}),
    )
    .await;
    let said = c.facts("dashboards.get", &json!({"id": id})).await.unwrap().1.summary.unwrap();
    assert_eq!(said, "Open “Owed by customers”");
    let back = call(&c, "dashboards.restore", json!({"id": id, "version": 1})).await;
    assert_eq!(back["title"], "Owed");
    assert_eq!(call(&c, "dashboards.versions", json!({"id": id})).await.as_array().unwrap().len(), 3);

    // Alert over 4,000.00 raises one insight; a second snapshot does not repeat it.
    call(&c, "dashboards.alert_save", json!({"id": id, "alert": {"widget_id": "owed_1", "title": "Too much owed", "measure": "owed", "op": "gt", "value": 400_000}})).await;
    call(&c, "dashboards.snapshot", json!({"id": id})).await;
    call(&c, "dashboards.snapshot", json!({"id": id})).await;
    let ins = call(&c, "insights.list", json!({})).await;
    assert_eq!(ins.as_array().unwrap().iter().filter(|i| i["kind"] == "dashboard_alert").count(), 1);
    assert_eq!(call(&c, "dashboards.snapshots", json!({"id": id})).await.as_array().unwrap().len(), 2);

    let ex = call(&c, "dashboards.export", json!({"id": id})).await;
    assert!(ex["html"].as_str().unwrap().contains("₹5,000"), "{}", ex["html"]);
    assert!(!ex["html"].as_str().unwrap().contains("<script"));

    // Nothing is published by default; a link works until unpublished.
    let d = call(&c, "dashboards.get", json!({"id": id})).await;
    assert_eq!(d["published"], false);
    let content = call(&c, "dashboards.publish_preview", json!({"id": id})).await["content"].clone();
    let p = call(&c, "dashboards.publish", json!({"id": id, "content": content})).await;
    let path = p["path"].as_str().unwrap().to_string();
    assert_eq!(path.len(), 3 + 64);
    let app = Dashboards.routes(&k);
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    let srv = tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    let get = |p: String| async move { reqwest::get(format!("http://{addr}{p}")).await.unwrap() };
    let r = get(path.clone()).await;
    assert_eq!(r.status(), 200);
    assert!(r.headers()["content-security-policy"].to_str().unwrap().contains("default-src 'none'"));
    assert!(r.text().await.unwrap().contains("Owed"));
    assert_eq!(get(format!("/p/{}", "0".repeat(64))).await.status(), 404);
    assert_eq!(call(&c, "dashboards.get", json!({"id": id})).await["published"], true);
    let stored: i64 = k
        .db()
        .read(|db| {
            Ok(db.query_row(
                "SELECT count(*) FROM dashboard_shares WHERE token_hash=?",
                [&path[3..]],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(stored, 0, "the token itself is never stored");
    call(&c, "dashboards.unpublish", json!({"id": id})).await;
    assert_eq!(get(path).await.status(), 404);
    srv.abort();
}

/// A stand-in for the agents module: first answer has one broken widget, the repair fixes nothing.
struct FakeAgent;
#[async_trait::async_trait]
impl chausar_kernel::Module for FakeAgent {
    fn name(&self) -> &'static str {
        "fake_agent"
    }
    fn migrations(&self) -> Vec<chausar_kernel::Migration> {
        vec![]
    }
    fn register(&self, s: &mut chausar_kernel::Setup) {
        s.ops.add(chausar_kernel::Op::read("agents.ask", "Ask"), |_: Ctx, _: Value| async move {
            Ok(json!({"run_id": "run_1", "text": "", "data": {"title": "Customers by city", "pages": [{"title": "Main", "widgets": [
                {"kind": "bar", "title": "By city", "query": {"type": "customer", "group_by": [{"field": "city"}], "measures": [{"fn": "count", "as": "n"}]}},
                {"kind": "stat", "title": "Imaginary", "query": {"type": "unicorn"}}]}]}}))
        });
    }
}

#[tokio::test]
async fn drafting_keeps_only_widgets_that_run() {
    let k = testkit::kernel(vec![Box::new(Business), Box::new(Dashboards), Box::new(FakeAgent)]).await;
    let c = owner(&k);
    let r = call(&c, "dashboards.draft", json!({"prompt": "customers by city"})).await;
    assert_eq!(r["left_out"], json!(["Imaginary"]));
    assert_eq!(r["dashboard"]["pages"][0]["widgets"].as_array().unwrap().len(), 1);
    let k2 = testkit::kernel(vec![Box::new(Business), Box::new(Dashboards)]).await;
    assert_eq!(
        owner(&k2).call("dashboards.draft", json!({"prompt": "x"})).await.unwrap_err().code,
        Code::Missing
    );
}
