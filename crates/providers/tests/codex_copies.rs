use chausar_kernel::{
    Code,
    testkit::{agent, kernel, owner},
};
use chausar_providers::manage::Providers;
use serde_json::json;

#[tokio::test]
async fn program_management_is_reserved_for_the_local_host_not_a_paired_owner_or_agent() {
    let k = kernel(vec![Box::new(Providers::only(vec![]))]).await;
    for c in [owner(&k).with_remote_origin(true), owner(&k).with_paired(true), agent(&k, "helper")] {
        for (op, input) in [
            ("providers.codex_status", json!({})),
            ("providers.codex_program", json!({"action":"check"})),
            ("providers.codex_program", json!({"action":"check","hourly":true})),
            ("providers.codex_program", json!({"action":"check","hourly":false})),
            (
                "providers.codex_program",
                json!({"action":"automatic_downloads","enabled":true,"preference":"seen","revision":"old"}),
            ),
            (
                "providers.codex_program",
                json!({"action":"automatic_downloads","enabled":false,"preference":"seen","revision":"old"}),
            ),
            ("providers.codex_program", json!({"action":"use_system","revision":"old"})),
        ] {
            assert_eq!(c.call(op, input).await.unwrap_err().code, Code::Denied);
        }
    }
    let malformed = owner(&k)
        .call("providers.codex_program", json!({"action":"check","url":"https://example.test/"}))
        .await;
    assert_eq!(malformed.unwrap_err().code, Code::InvalidInput);
    k.shutdown().await;
}
