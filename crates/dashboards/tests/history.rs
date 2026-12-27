use chausar_business::Business;
use chausar_dashboards::Dashboards;
use chausar_kernel::{
    DAY,
    testkit::{self, owner},
};
use serde_json::{Value, json};

mod support;

#[tokio::test]
async fn saved_figures_use_the_original_source_and_leave_customer_rows_out() {
    let k = testkit::kernel(vec![Box::new(Business), Box::new(Dashboards), Box::new(support::Others)]).await;
    let c = owner(&k);
    c.call("objects.create", json!({"type":"customer","fields":{"name":"Private name"}})).await.unwrap();
    let mut d = c
        .call(
            "dashboards.save",
            json!({"title":"Activity","pages":[{"title":"Open","widgets":[
        {"title":"Customers","kind":"stat","query":{"type":"customer"}}]}]}),
        )
        .await
        .unwrap();
    let id = d["id"].clone();
    let first = c.call("dashboards.snapshot", json!({"id":id})).await.unwrap();
    assert!(first.to_string().contains("Private name"));
    let card = &mut d["pages"][0]["widgets"][0];
    card["title"] = json!("Leads");
    card["query"] = json!({"type":"lead"});
    c.call("dashboards.save", json!({"id":id,"version":1,"title":"Activity","pages":d["pages"]}))
        .await
        .unwrap();
    let second = c.call("dashboards.snapshot", json!({"id":id})).await.unwrap();
    let dates = c.call("dashboards.snapshots", json!({"id":id,"figures":[]})).await.unwrap();
    assert_eq!(dates[0]["id"], second["id"]);
    assert_eq!(dates[1]["id"], first["id"]);
    assert!(dates[0]["data"].is_null() && dates[1]["data"].is_null());
    let saved =
        c.call("dashboards.snapshots", json!({"id":id,"figures":[first["id"],second["id"]]})).await.unwrap();
    assert!(!saved.to_string().contains("Private name"));
    let (a, b) = (&saved[1]["data"][0], &saved[0]["data"][0]);
    assert_eq!(a["title"], "Customers");
    assert_eq!(a["values"]["total"], 1);
    assert_eq!(b["title"], "Leads");
    assert_eq!(b["values"]["total"], 0);
    assert_eq!(a["id"], b["id"]);
    assert_ne!(a["source"], b["source"]);
    assert!(c.call("dashboards.snapshots", json!({"id":id,"figures":["a","b","c"]})).await.is_err());
    let other = c.call("dashboards.snapshots", json!({"id":id,"figures":["different"]})).await.unwrap();
    assert!(other.as_array().unwrap().iter().all(|r| r["data"] == Value::Null));
    c.call("dashboards.archive", json!({"id":id})).await.unwrap();
    assert!(c.call("dashboards.snapshots", json!({"id":id,"figures":[first["id"]]})).await.is_err());
}

#[tokio::test]
async fn daily_replaces_weekly_and_stopping_retires_its_timer() {
    let k = testkit::kernel(vec![Box::new(Business), Box::new(Dashboards), Box::new(support::Others)]).await;
    let c = owner(&k);
    let d = c
        .call(
            "dashboards.save",
            json!({"title":"Numbers","pages":[{"title":"Activity","widgets":[
        {"title":"Customers","kind":"stat","query":{"type":"customer"}}]}]}),
        )
        .await
        .unwrap();
    let id = &d["id"];
    let active = || {
        k.db().read(|db|Ok(db.query_row("SELECT COUNT(*), MIN(run_at) FROM jobs WHERE kind='dashboards.snapshot' AND state IN ('queued','running','waiting')",[],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,Option<i64>>(1)?)))?)).unwrap()
    };
    for (freq, days) in [("daily", 1), ("weekly", 7), ("daily", 1)] {
        c.call("dashboards.schedule", json!({"id":id,"every":freq})).await.unwrap();
        assert_eq!(active(), (1, Some(k.now() + days * DAY)));
    }
    k.clock().advance(DAY);
    testkit::eventually("the first daily reading", || active() == (1, Some(k.now() + DAY))).await;
    let dates = c.call("dashboards.snapshots", json!({"id":id,"figures":[]})).await.unwrap();
    assert_eq!(dates.as_array().unwrap().len(), 1);
    c.call("dashboards.schedule", json!({"id":id,"every":null})).await.unwrap();
    assert_eq!(active(), (0, None));
}
