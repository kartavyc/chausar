//! Emptying a record's fields also empties what dashboards drew from them: the saved snapshots and
//! the pages shared with a link.
use chausar_business::Business;
use chausar_dashboards::Dashboards;
use chausar_kernel::testkit::{self, owner};
use chausar_kernel::{Ctx, Kernel};
use serde_json::{Value, json};

const EMAIL: &str = "zephyrine.q@erasedash.example";

async fn ok(c: &Ctx, op: &str, v: Value) -> Value {
    c.call(op, v).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}
fn count(k: &Kernel, sql: &str) -> i64 {
    k.db().read(|c| Ok(c.query_row(sql, [EMAIL], |r| r.get(0))?)).unwrap()
}

#[tokio::test]
async fn snapshots_and_shared_pages_lose_the_erased_values() {
    let k = testkit::kernel(vec![Box::new(Business), Box::new(Dashboards)]).await;
    let me = owner(&k);
    let c = ok(
        &me,
        "objects.create",
        json!({"type": "customer", "fields": {"name": "Zephyrine Q", "email": EMAIL}}),
    )
    .await;
    let d = ok(&me, "dashboards.from_template", json!({"template": "customers"})).await;
    ok(&me, "dashboards.snapshot", json!({"id": d["id"]})).await;
    let p = ok(&me, "dashboards.publish_preview", json!({"id": d["id"]})).await;
    ok(&me, "dashboards.publish", json!({"id": d["id"], "content": p["content"]})).await;
    let snap = "SELECT count(*) FROM dashboard_snapshots WHERE instr(data, ?1) > 0";
    let page = "SELECT count(*) FROM dashboard_shares WHERE instr(html, ?1) > 0";
    assert_eq!((count(&k, snap), count(&k, page)), (1, 1), "the dashboard shows the address before");

    ok(&me, "objects.erase_fields", json!({"ids": [c["id"]], "fields": ["email"]})).await;

    assert_eq!((count(&k, snap), count(&k, page)), (0, 0));
    // The pages are still there, only without the value.
    assert_eq!(count(&k, "SELECT count(*) FROM dashboard_shares WHERE ?1 IS NOT NULL"), 1);
}
