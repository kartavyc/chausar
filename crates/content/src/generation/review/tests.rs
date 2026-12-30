//! Real operation and policy paths with no workers, sockets or provider requests.
use super::*;
use crate::ContentModule;
use chausar_kernel::testkit::{self, agent, owner};
use chausar_kernel::{Actor, Clock, Code, Home, Kernel, Role, Secret};

fn open(home: Home) -> Kernel {
    testkit::open(home, Clock::manual(testkit::START), vec![Box::new(ContentModule)])
}

async fn report(c: &Ctx) -> Value {
    c.call("content.spend", json!({})).await.unwrap()
}

fn update(view: &Value, ask: bool, units: u32) -> Value {
    json!({"units":units,"always_ask":ask,"revision":view["revision"]})
}

#[tokio::test]
async fn only_the_owner_can_change_the_reviewed_workspace_settings() {
    let home = testkit::temp_home();
    let ws;
    {
        let k = open(home.clone());
        ws = testkit::first_workspace(&k);
        let c = owner(&k);
        let first = report(&c).await;
        assert_eq!(first["always_ask"], false);
        assert_eq!(first["ask_kinds"], json!([]));
        let mut change = update(&first, true, 4);
        change["ask_kinds"] = json!(["3d", "voice"]);
        let member = c.clone().with_actor(Actor::Person { device_id: "dev".into(), role: Role::Member });
        for caller in [agent(&k, "agt_artist"), member] {
            assert_eq!(
                caller.call("content.paid_limit", change.clone()).await.unwrap_err().code,
                Code::Denied
            );
        }
        let other = c.call("workspaces.create", json!({"name":"Other","kind":"business"})).await.unwrap();
        let elsewhere = k.ctx(Actor::Owner, Some(other["id"].as_str().unwrap()));
        assert_eq!(
            elsewhere.call("content.paid_limit", change.clone()).await.unwrap_err().code,
            Code::Conflict
        );
        c.call("content.paid_limit", change).await.unwrap();
        assert_eq!(report(&elsewhere).await["always_ask"], false);
        assert_eq!(report(&elsewhere).await["ask_kinds"], json!([]));
        // A legacy client cannot accidentally turn off the stricter rule.
        c.call("content.paid_limit", json!({"units":2})).await.unwrap();
        assert_eq!(
            c.call("content.paid_limit", update(&first, false, 99)).await.unwrap_err().code,
            Code::Conflict
        );
    }
    let k = open(home);
    let c = k.ctx(Actor::Owner, Some(&ws));
    let saved = report(&c).await;
    assert_eq!(saved["always_ask"], true);
    assert_eq!(saved["limit"], 2);
    assert_eq!(saved["ask_kinds"], json!(["voice", "3d"]));
    assert_eq!(
        c.call("content.paid_limit", update(&saved, false, 101)).await.unwrap_err().code,
        Code::InvalidInput
    );
    assert_eq!(report(&c).await, saved);
}

async fn permission(c: &Ctx, rule: &str) -> Value {
    c.call(
        "permissions.save",
        json!({"policy":{
            "title":"Fixture rule","rule":rule,"scope":{"tools":[TOOL],"effects":["spend"]},
            "limits":{"max_each":{"minor":100,"currency":"USD"}}
        }}),
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn review_overrides_an_allowance_even_for_a_queued_order_and_preserves_the_cap() {
    let k = open(testkit::temp_home());
    let c = owner(&k);
    let ws = c.workspace().unwrap();
    let artist = agent(&k, "agt_artist");
    k.db()
        .write(|tx| {
            tx.execute_batch(
                "CREATE TABLE connections(id TEXT PRIMARY KEY,workspace_id TEXT,connector TEXT,
                                    state TEXT,last_ok_at INTEGER)",
            )?;
            tx.execute("INSERT INTO connections VALUES('fixture',?,'gemini','ready',0)", [ws])?;
            k.vault().put(tx, "connection:fixture:token", &Secret::new("synthetic"))?;
            Ok(())
        })
        .unwrap();
    let permit = permission(&c, "allow").await;
    let mut order =
        json!({"provider":"gemini_images","kind":"image","prompt":"Pine forest","confirm_cost":true});
    let queued = artist.call(TOOL, order.clone()).await.unwrap();
    let id = queued["generation"]["id"].as_str().unwrap();
    k.db().write(|tx| before_dispatch(tx, ws, id)).unwrap();
    let strict = update(&report(&c).await, true, 1);
    c.call("content.paid_limit", strict).await.unwrap();
    assert_eq!(k.db().write(|tx| before_dispatch(tx, ws, id)).unwrap_err().code, Code::Conflict);
    order["prompt"] = json!("Mountains");
    let workflow = k.ctx(
        Actor::Workflow { workflow_id: "wf_art".into(), run_id: "run_art".into(), step: None, reach: None },
        Some(ws),
    );
    for caller in [&artist, &workflow] {
        assert_eq!(caller.call(TOOL, order.clone()).await.unwrap_err().code, Code::ApprovalRequired);
    }
    let mut quote = order.clone();
    quote["confirm_cost"] = json!(false);
    assert_eq!(artist.call(TOOL, quote).await.unwrap()["needs_confirmation"], true);
    let manual = c.call(TOOL, order.clone()).await.unwrap();
    k.db().write(|tx| before_dispatch(tx, ws, manual["generation"]["id"].as_str().unwrap())).unwrap();
    c.call("content.paid_limit", update(&report(&c).await, false, 1)).await.unwrap();
    assert_eq!(artist.call(TOOL, order.clone()).await.unwrap_err().code, Code::BudgetExceeded);
    c.call("permissions.remove", json!({"id":permit["id"]})).await.unwrap();
    assert_eq!(k.db().write(|tx| before_dispatch(tx, ws, id)).unwrap_err().code, Code::Conflict);
    order["prompt"] = json!("River");
    assert_eq!(artist.call(TOOL, order.clone()).await.unwrap_err().code, Code::ApprovalRequired);
    permission(&c, "deny").await;
    c.call("content.paid_limit", update(&report(&c).await, true, 8)).await.unwrap();
    assert_eq!(artist.call(TOOL, order.clone()).await.unwrap_err().code, Code::Denied);
    c.call("content.paid_limit", update(&report(&c).await, false, 8)).await.unwrap();
    assert_eq!(artist.call(TOOL, order).await.unwrap_err().code, Code::Denied);
}

#[tokio::test]
async fn category_edits_alone_invalidate_stale_settings_and_do_not_relax_the_global_rule() {
    let k = open(testkit::temp_home());
    let c = owner(&k);
    let old = report(&c).await;
    let change = |kinds: Value| json!({"units":8,"ask_kinds":kinds,"revision":old["revision"]});
    assert_eq!(
        c.call("content.paid_limit", change(json!(["unknown"]))).await.unwrap_err().code,
        Code::InvalidInput
    );
    assert_eq!(
        c.call("content.paid_limit", json!({"units":8,"ask_kinds":["video"]})).await.unwrap_err().code,
        Code::Conflict
    );
    let saved = c.call("content.paid_limit", change(json!(["video"]))).await.unwrap();
    assert_eq!(saved["ask_kinds"], json!(["video"]));
    assert_eq!(c.call("content.paid_limit", change(json!([]))).await.unwrap_err().code, Code::Conflict);
    let all = c.call("content.paid_limit", update(&saved, true, 8)).await.unwrap();
    assert_eq!(all["ask_kinds"], json!(["video"]));
    let clear = json!({"units":8,"ask_kinds":[],"revision":all["revision"]});
    let cleared = c.call("content.paid_limit", clear).await.unwrap();
    assert_eq!(cleared["ask_kinds"], json!([]));
    assert_eq!(cleared["always_ask"], true);
}
