//! Finding 66, for other engines of the owner's: the token of another engine opens all of it, and a
//! move sends a whole workspace, so neither goes over plain http beyond this computer.

use chausar_kernel::{Code, testkit};
use chausar_server::ServerModule;
use serde_json::json;

#[tokio::test]
async fn another_engine_is_never_reached_over_plain_http() {
    let k = testkit::kernel(vec![Box::new(ServerModule::default())]).await;
    let me = testkit::owner(&k);
    let refused = |e: chausar_kernel::Error| {
        assert_eq!(e.code, Code::Denied, "{e:?}");
        assert!(e.message.contains("plain http"), "{}", e.message);
    };
    // An address kept for documentation: nothing is ever there.
    let there = "http://192.0.2.10:4680";
    refused(
        me.call("servers.add", json!({"name": "Far", "url": there, "code": "ABCD-EFGH"})).await.unwrap_err(),
    );
    // One stored before the rule, or changed since.
    k.db()
        .write(|tx| {
            k.vault().put(tx, "server:srv_far:token", &chausar_kernel::Secret::new("t".to_string()))?;
            tx.execute(
                "INSERT INTO servers(id,name,url,version,added_at,last_ok_at) VALUES('srv_far','Far',?,NULL,0,0)",
                [there],
            )?;
            Ok(())
        })
        .unwrap();
    refused(me.call("servers.health", json!({"id": "srv_far"})).await.unwrap_err());
    refused(
        me.call("servers.call", json!({"id": "srv_far", "op": "system.health", "input": {}}))
            .await
            .unwrap_err(),
    );
    k.shutdown().await;
}
