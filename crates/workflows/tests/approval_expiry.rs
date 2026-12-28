mod common;

use chausar_kernel::{MINUTE, SECOND};
use common::{Bench, lines, start, tool};
use serde_json::json;

#[tokio::test(flavor = "multi_thread")]
async fn a_short_step_timeout_survives_owner_presence_and_ends_the_wait_without_a_send() {
    let b = Bench::new().await;
    let mut send = tool("send", "shop.send", json!({"to":"sample","text":"hello"}));
    send["timeout_secs"] = json!(90);
    let id = b.live(json!({"nodes":[start(),send],"edges":lines("start>send")})).await;
    let run = b.run(&id, json!({})).await;
    let waiting = b.until(&run, &["waiting"]).await;
    assert_eq!(waiting["waits"][0]["kind"], "approval");
    let a = &b.op("approvals.list", json!({})).await[0];
    assert_eq!(a["expires_at"], b.k.now() + 90 * SECOND);
    b.k.clock().advance(MINUTE);
    let review = json!({"id":a["id"],"seen":a["facts"]["bound"],"expires_at":a["expires_at"]});
    assert_eq!(b.op("approvals.watch", review).await, false);
    b.k.clock().advance(30 * SECOND);
    let failed = b.until(&run, &["failed"]).await;
    assert_eq!(failed["error"]["code"], "denied");
    assert_eq!(b.sql("SELECT state FROM approvals"), ["expired"]);
    assert!(b.w.done().is_empty());
    b.k.shutdown().await;
}
