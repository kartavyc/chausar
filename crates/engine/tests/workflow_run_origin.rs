//! Real workspace transfer between two independent local Chausar homes.
use chausar_kernel::{Actor, Code, Ctx, testkit};
use chausar_server::transfer;
use serde_json::{Value, json};

async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

async fn check(c: &Ctx, id: &Value, routine: &Value, host: &str) {
    let view = call(c, "workflows.run_get", json!({"id":id})).await;
    let page = call(c, "workflows.runs", json!({"routine_id":routine})).await;
    let history = call(c, "routines.history", json!({"id":routine})).await;
    for row in [&view, &page["runs"][0]] {
        assert_eq!(row["id"], *id);
        assert_eq!(row["started_on"], host);
        assert_eq!(row["via"], "script_request");
        assert_eq!(row["cause"]["by"], "owner");
        assert!(row["cause"]["start_mark"].is_null());
    }
    assert_eq!(history[0]["started_on"], host);
    assert_eq!(history[0]["provenance"]["script"], "request");
    assert_eq!(history[0]["id"], view["routine_log"]["id"]);
}

#[tokio::test]
async fn a_script_start_stays_with_the_original_server_when_its_workspace_moves() {
    let source = testkit::kernel(chausar_engine::modules()).await;
    let owner = testkit::owner(&source);
    let ws = owner.workspace().unwrap();
    let routine = call(
        &owner,
        "routines.save",
        json!({
            "title":"Count stock reports", "schedule":{"every":"1h"}, "paused":true,
            "do":{"op":"workflows.list"}
        }),
    )
    .await;
    let input = json!({"id":routine["id"],"key":"stock-report"});
    let run = call(&owner.clone().with_local_script(), "routines.run_now", input).await;
    testkit::eventually("stock report finished", || {
        owner
            .read(|db| {
                Ok(db
                    .prepare("SELECT 1 FROM routine_log WHERE run_id=? AND outcome='done'")?
                    .exists([run["id"].as_str().unwrap()])?)
            })
            .unwrap()
    })
    .await;
    check(&owner, &run["id"], &routine["id"], "this_server").await;
    let export = call(&owner, "transfer.export", json!({"workspace_id":ws})).await;
    let file = source
        .home()
        .root()
        .join("transfers")
        .join(format!("{}.chausar", export["file_id"].as_str().unwrap()));
    let other = testkit::kernel(chausar_engine::modules()).await;
    let reader = testkit::owner(&other);
    let file_id = transfer::receive_file(&other, &file).unwrap();
    call(&reader, "transfer.import", json!({"file_id":file_id})).await;
    assert_eq!(
        reader.call("workflows.run_get", json!({"id":run["id"]})).await.unwrap_err().code,
        Code::NotFound
    );
    check(&other.ctx(Actor::Owner, Some(ws)), &run["id"], &routine["id"], "another_server").await;
    check(&owner.clone().with_remote_origin(true), &run["id"], &routine["id"], "this_server").await;
    source.shutdown().await;
    other.shutdown().await;
}
