//! Every outside act first looks for a receipt with its key. That must not read all of them.

use chausar_kernel::testkit;

#[tokio::test]
async fn the_receipt_of_a_key_is_found_by_its_index() {
    let source = include_str!("../src/external.rs");
    let start = source.find("SELECT * FROM receipts WHERE coalesce").expect("the lookup in Ctx::external");
    let sql = &source[start..start + source[start..].find('"').unwrap()];
    let k = testkit::kernel(vec![]).await;
    let plan: String = k
        .db()
        .read(|c| {
            Ok(c.query_row(
                &format!("EXPLAIN QUERY PLAN {sql}"),
                rusqlite::params![None::<String>, "k"],
                |r| r.get("detail"),
            )?)
        })
        .unwrap();
    assert!(plan.contains("SEARCH receipts USING INDEX receipts_key"), "{plan}");
    k.shutdown().await;
}
