//! Synthetic provider on a random loopback port. Billing reads have no write
//! access. Only tests explicitly enabling managed offers can place a mock order.
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use chausar_billing::Billing;
use chausar_kernel::{
    Actor, Autonomy, Code, Ctx, Module, Reach, Role, Setup, new_id,
    testkit::{self, START},
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tokio::sync::Notify;

struct Provider {
    token: String,
    data: Mutex<Value>,
    order_token: String,
    orders: Mutex<Vec<(String, Value)>>,
    waiting: Notify,
    release: Notify,
}

async fn read(State(p): State<Arc<Provider>>, uri: Uri, headers: HeaderMap) -> Response {
    if headers["authorization"] != format!("Bearer {}", p.token) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let v = p.data.lock().unwrap().clone();
    if let Some(query) = uri.query() {
        assert_eq!(query, "after=1&wait=15");
        p.waiting.notify_one();
        p.release.notified().await;
    }
    match v.as_str() {
        Some("revoked") => (StatusCode::FORBIDDEN, p.token.clone()).into_response(),
        Some("redirect") => Redirect::temporary("/v1/billing/snapshot").into_response(),
        Some("large") => "x".repeat(300_000).into_response(),
        _ => Json(v).into_response(),
    }
}

fn sample() -> Value {
    json!({
        "account":"one","server":"device-1","revision":1,"live":true,"as_of":START,
        "subscription":"ending","current_plan":"test","period_end":START+50000,
        "plans":[{"id":"test","name":"Sample","price":{"currency":"INR","minor":242},
          "interval":"month","included_tax":{"currency":"INR","minor":12}}],
        "usage":[{"unit":"images","used":4,"limit":4,"resets_at":START+30000}],
        "personal_credits":9,"server_credits":3,"fallback":"available",
        "referrals":{"code":"sample","joined":1,"earned_credits":2},
        "transactions":[{"id":"line","at":START-1000,"balance":"personal","credits":2,"description":"Reward"}],
        "actions":[{"kind":"checkout","plan":"test","path":"/review/plan"},
                   {"kind":"manage","path":"/review/manage"},{"kind":"fallback","path":"/review/credits"}]
    })
}

async fn fixture() -> (Ctx, Arc<Provider>, Value) {
    let p = Arc::new(Provider {
        token: new_id("synthetic"),
        data: Mutex::new(sample()),
        order_token: new_id("order"),
        orders: Mutex::default(),
        waiting: Notify::new(),
        release: Notify::new(),
    });
    let app = Router::new()
        .route("/v1/billing/snapshot", get(read))
        .route("/v1/billing/server-orders", post(order))
        .with_state(p.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let c = testkit::owner(&testkit::kernel(vec![Box::new(Billing)]).await);
    let config = json!({"origin":origin,"account":"one","server":"device-1","token":p.token});
    (c, p, config)
}

async fn connect(c: &Ctx, setup: &Value) -> Value {
    c.call("billing.connect", setup.clone()).await.unwrap();
    let info = c.call("billing.connection", json!({})).await.unwrap();
    assert_eq!(info["account"], setup["account"]);
    assert!(!info.to_string().contains(setup["token"].as_str().unwrap()));
    info["id"].clone()
}

#[tokio::test]
async fn read_only_review_is_pinned_to_the_verified_terms() {
    let (c, p, setup) = fixture().await;
    assert!(c.call("billing.connection", json!({})).await.unwrap().is_null());
    let id = connect(&c, &setup).await;
    let query = json!({"connection":id});
    let v = c.call("billing.snapshot", query.clone()).await.unwrap();
    assert_eq!(v["server_credits"], 3);
    assert_eq!(v["remaining_ms"], 60000);
    assert_eq!(v["referrals"]["earned_credits"], 2);
    assert_eq!(v["plans"][0]["included_tax"]["minor"], 12);
    assert_eq!(v["usage"][0]["used"], 4);
    assert_eq!(v["transactions"][0]["credits"], 2);
    assert!(v["actions"][0].get("path").is_none());
    let review = json!({"connection":id,"revision":1,"kind":"checkout","plan":"test"});
    let url = c.call("billing.review", review.clone()).await.unwrap();
    assert_eq!(
        url,
        format!(
            "{}/review/plan?account=one&server=device-1&revision=1&plan=test",
            setup["origin"].as_str().unwrap()
        )
    );
    assert!(c.call("billing.review", json!({"connection":id,"revision":1,"kind":"grant"})).await.is_err());
    p.data.lock().unwrap()["plans"][0]["price"]["minor"] = 500.into();
    assert_eq!(c.call("billing.review", review.clone()).await.unwrap_err().code, Code::Conflict);
    p.data.lock().unwrap()["revision"] = 2.into();
    assert_eq!(c.call("billing.review", review).await.unwrap_err().code, Code::Conflict);
    assert_eq!(c.call("billing.snapshot", query.clone()).await.unwrap()["revision"], 2);
    *p.data.lock().unwrap() = sample();
    assert_eq!(c.call("billing.snapshot", query).await.unwrap_err().code, Code::Conflict);
    let events = c.k.db().events_after(0, 100).unwrap();
    let events = serde_json::to_string(&events).unwrap();
    assert!(!events.contains(&p.token) && !events.contains("device-1") && !events.contains("server_credits"));
    c.call("billing.disconnect", json!({"id":id})).await.unwrap();
    assert!(c.k.vault().get(&format!("billing:{}:token", id.as_str().unwrap())).unwrap().is_none());
    assert!(c.k.vault().get("billing:connection").unwrap().is_none());
}

#[tokio::test]
async fn live_read_cannot_cross_account_switch_or_overwrite_newer_data() {
    for switch in [false, true] {
        let (c, p, mut setup) = fixture().await;
        let id = connect(&c, &setup).await;
        let waiting = c.clone();
        let query = json!({"connection":id,"after":1});
        let pending = tokio::spawn(async move { waiting.call("billing.snapshot", query).await });
        tokio::time::timeout(std::time::Duration::from_secs(4), p.waiting.notified()).await.unwrap();
        if switch {
            c.call("billing.disconnect", json!({"id":id})).await.unwrap();
            setup["account"] = "two".into();
            p.data.lock().unwrap()["account"] = "two".into();
            let other = connect(&c, &setup).await;
            assert_ne!(other, id);
            for (op, input) in [
                ("billing.disconnect", json!({"id":id})),
                ("billing.review", json!({"connection":id,"kind":"manage","revision":1})),
                ("billing.snapshot", json!({"connection":id})),
            ] {
                assert_eq!(c.call(op, input).await.unwrap_err().code, Code::Conflict);
            }
        } else {
            p.data.lock().unwrap()["revision"] = 2.into();
            assert_eq!(c.call("billing.snapshot", json!({"connection":id})).await.unwrap()["revision"], 2);
        }
        p.release.notify_one();
        assert_eq!(pending.await.unwrap().unwrap_err().code, Code::Conflict);
    }
}

#[tokio::test]
async fn rejects_wrong_identity_stale_or_dangerous_data_and_never_echoes_credentials() {
    let (c, p, mut setup) = fixture().await;
    setup["account"] = "wrong".into();
    assert!(c.call("billing.connect", setup.clone()).await.is_err());
    assert!(c.call("billing.connection", json!({})).await.unwrap().is_null());
    setup["account"] = "one".into();
    let id = connect(&c, &setup).await;
    for (field, value) in [
        ("/account", json!("another")),
        ("/server", json!("another")),
        ("/as_of", json!(START - 60001)),
        ("/as_of", json!(START + 6000)),
        ("/referrals/code", json!(p.token)),
        ("/actions/0/path", json!("//outside.invalid/steal")),
        ("/actions/1/path", json!("/open?key=hidden")),
        ("/plans/0/included_tax/currency", json!("USD")),
        ("/plans/0/price/minor", json!(i64::MIN)),
        ("/server_credits", json!(i64::MAX)),
        ("/transactions/0/at", json!(START + 500)),
        ("", json!("redirect")),
        ("", json!("large")),
        ("", json!("revoked")),
    ] {
        let mut response = sample();
        *response.pointer_mut(field).unwrap() = value;
        *p.data.lock().unwrap() = response;
        let e = c.call("billing.snapshot", json!({"connection":id})).await.unwrap_err();
        assert!(!format!("{e:?}").contains(&p.token));
        assert_eq!(e.code == Code::Conflict, field == "/as_of", "unexpected revision mismatch for {field}");
    }
}

struct Level(Autonomy);
impl Module for Level {
    fn name(&self) -> &'static str {
        "level"
    }
    fn register(&self, s: &mut Setup) {
        let level = self.0;
        s.autonomy(move |_, _, _| Ok(level));
    }
}

#[tokio::test]
async fn owner_only_at_every_level_even_with_every_workspace() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let k = testkit::kernel(vec![Box::new(Billing), Box::new(Level(level))]).await;
        let ws = testkit::first_workspace(&k);
        let other = |role| Actor::Person { device_id: "paired".into(), role };
        for actor in [
            other(Role::Member),
            other(Role::Viewer),
            Actor::system("job"),
            Actor::Agent { agent_id: "agent".into(), run_id: "run".into() },
            Actor::Workflow {
                workflow_id: "workflow".into(),
                run_id: "run".into(),
                step: None,
                reach: Some(Reach { autonomy: level, agents: vec![], tools: None, author: None }),
            },
        ] {
            let c = k.ctx(actor, Some(&ws));
            for (op, input) in [
                ("billing.connection", json!({})),
                ("billing.server_review", pick(&json!("test"), 1)),
                ("billing.server_order", json!({"review":fake_review(),"token":new_id("order")})),
                (
                    "billing.connect",
                    json!({"origin":"invalid","account":"a","server":"s","token":new_id("test")}),
                ),
                ("billing.disconnect", json!({"id":"test"})),
                ("billing.snapshot", json!({"connection":"test"})),
                ("billing.review", json!({"connection":"test","revision":1,"kind":"manage"})),
            ] {
                assert_eq!(c.call(op, input).await.unwrap_err().code, Code::Denied, "{op}");
            }
        }
        k.shutdown().await;
    }
}

#[tokio::test]
async fn live_update_changes_the_report_without_scheduling_spending() {
    let (c, p, setup) = fixture().await;
    let id = connect(&c, &setup).await;
    {
        let mut v = p.data.lock().unwrap();
        v["revision"] = json!(2);
        v["remaining_ms"] = json!(86400000);
        c.k.clock().advance(15000);
        v["server_credits"] = json!(0);
        v["personal_credits"] = Value::Null;
        v["fallback"] = json!("exhausted");
        v["subscription"] = json!("cancelled");
        v["actions"] = json!([]);
    }
    p.release.notify_one();
    let v = c.call("billing.snapshot", json!({"connection":id,"after":1})).await.unwrap();
    assert_eq!(v["subscription"], "cancelled");
    assert_eq!(v["remaining_ms"], 45000);
    assert!(v["personal_credits"].is_null());
    assert_eq!(v["server_credits"], 0);
    assert_eq!(v["fallback"], "exhausted");
    assert_eq!(v["actions"], json!([]));
    assert!(c.call("billing.review", json!({"connection":id,"revision":2,"kind":"fallback"})).await.is_err());
    let receipts: i64 =
        c.read(|db| Ok(db.query_row("SELECT count(*) FROM receipts", [], |row| row.get(0))?)).unwrap();
    assert_eq!(receipts, 0);
}

#[tokio::test]
async fn credentials_are_only_sent_to_an_explicit_safe_origin() {
    let (c, _, setup) = fixture().await;
    let paired = c.clone().with_paired(true);
    assert_eq!(paired.call("billing.connect", setup.clone()).await.unwrap_err().code, Code::Denied);
    for origin in [
        "http://provider.invalid",
        "https://name@provider.invalid",
        "https://provider.invalid/path",
        "https://provider.invalid?token=x",
        "file:///private",
    ] {
        let mut other = setup.clone();
        other["origin"] = origin.into();
        assert!(c.call("billing.connect", other).await.is_err());
    }
    let id = connect(&c, &setup).await;
    assert_eq!(
        paired
            .call("billing.review", json!({"connection":id,"revision":1,"kind":"manage"}))
            .await
            .unwrap_err()
            .code,
        Code::Denied
    );
}

fn target() -> Value {
    json!({"plan":"fixture","location":"test-west","vcpus":2,"memory_mib":4096,
        "storage_gib":80,"idle_minutes":15,"wake_on_use":true})
}

fn offer() -> Value {
    json!({"id":"choice","kind":"provision","target":target(),
        "due_now":{"minor":123,"currency":"INR"},"monthly":{"minor":987,"currency":"INR"}})
}

fn fake_review() -> Value {
    json!({"ticket":"made-up","connection":"test","remaining_ms":60000,
        "request":{"account":"one","server":"device-1","revision":1,
        "generation":"slot","offer":offer(),"expires_at":START+60000}})
}

fn pick(id: &Value, revision: i64) -> Value {
    json!({"connection":id,"revision":revision,"offer":"choice"})
}

fn vacant() -> Value {
    json!({"state":"vacant","generation":"slot","offers":[offer()]})
}

async fn order(
    State(p): State<Arc<Provider>>,
    headers: HeaderMap,
    Json(mut request): Json<Value>,
) -> Response {
    if headers["authorization"] != format!("Bearer {}", p.order_token) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let key = headers["idempotency-key"].to_str().unwrap().to_owned();
    p.orders.lock().unwrap().push((key, request.clone()));
    let data = p.data.lock().unwrap();
    let managed = &data["managed"];
    assert_eq!(request["account"], data["account"]);
    assert_eq!(request["server"], data["server"]);
    assert_eq!(request["revision"], data["revision"]);
    assert_eq!(request["generation"], managed["generation"]);
    assert_eq!(request["offer"], managed["offers"][0]);
    if managed["generation"] == "mismatch" {
        request["offer"]["monthly"]["minor"] = json!(999);
    }
    (StatusCode::ACCEPTED, Json(json!({"request":request,"reference":"mock-order"}))).into_response()
}

#[tokio::test]
async fn reviewed_provision_storage_and_power_commands_bind_full_terms_and_live_state() {
    let (c, p, setup) = fixture().await;
    p.data.lock().unwrap()["managed"] = vacant();
    let id = connect(&c, &setup).await;
    let mut current = target();
    for (n, (kind, state)) in [
        ("provision", "vacant"),
        ("storage", "running"),
        ("policy", "running"),
        ("sleep", "running"),
        ("wake", "sleeping"),
    ]
    .into_iter()
    .enumerate()
    {
        let revision = n as i64 + 1;
        if n > 0 {
            let mut data = p.data.lock().unwrap();
            data["revision"] = json!(revision);
            let m = &mut data["managed"];
            m["generation"] = json!(kind);
            m["state"] = json!(state);
            m["used_bytes"] = json!(2300);
            m["current"] = current.clone();
            if kind == "storage" {
                current["storage_gib"] = json!(160);
            }
            if kind == "policy" {
                current["idle_minutes"] = json!(30);
            }
            m["offers"][0]["target"] = current.clone();
            m["offers"][0]["kind"] = json!(kind);
        }
        let view = c.call("billing.snapshot", json!({"connection":id})).await.unwrap();
        assert_eq!(view["managed"]["state"], state);
        let review = c.call("billing.server_review", pick(&id, revision)).await.unwrap();
        assert_eq!(review["request"]["offer"]["target"], current);
        assert_eq!(review["request"]["expires_at"], START + 60000);
        assert_eq!(p.orders.lock().unwrap().len(), n);
        let input = json!({"review":review,"token":p.order_token});
        let spec = c.k.ops().get("billing.server_order").unwrap();
        assert_eq!(spec.spec.effect, chausar_kernel::Effect::Spend);
        assert_eq!(spec.facts(&input).amount.unwrap().minor, 123);
        let result = c.call("billing.server_order", input.clone()).await.unwrap();
        assert_eq!(result["reference"], "mock-order");
        let receipt = c.call("receipts.get", json!({"id":result["id"]})).await.unwrap();
        assert!(receipt["workspace_id"].is_null());
        assert_eq!(receipt["state"], "confirmed");
        assert_eq!(receipt["request"], review["request"]);
        assert_eq!(receipt["request"]["offer"]["monthly"]["minor"], 987);
        assert!(!receipt.to_string().contains(&p.order_token));
        assert!(!receipt.to_string().contains(&p.token));
        assert!(c.call("billing.server_order", input).await.is_err());
        assert!(c.call("billing.server_review", pick(&id, revision)).await.is_err());
        let view = c.call("billing.snapshot", json!({"connection":id})).await.unwrap();
        assert_eq!(view["managed"]["local"]["receipt"], result);
        // Acceptance is not a claim that provisioning, resizing or waking has finished.
        assert_eq!(view["managed"]["state"], state);
        let orders = p.orders.lock().unwrap();
        assert_eq!(orders.len(), n + 1);
        assert!(orders[n].0.ends_with(review["request"]["generation"].as_str().unwrap()));
        assert_eq!(orders[n].1, receipt["request"]);
    }
}

#[tokio::test]
async fn ambiguous_acknowledgement_blocks_even_after_a_restart_reconnect_and_new_generation() {
    let (c, p, setup) = fixture().await;
    let mut managed = vacant();
    managed["generation"] = json!("mismatch");
    p.data.lock().unwrap()["managed"] = managed;
    let id = connect(&c, &setup).await;
    let review = c.call("billing.server_review", pick(&id, 1)).await.unwrap();
    let input = json!({"review":review,"token":p.order_token});
    assert_eq!(c.call("billing.server_order", input).await.unwrap_err().code, Code::Uncertain);
    let home = testkit::power_cut(&c.k).home(&c.k).await;
    let k = testkit::open(home, chausar_kernel::Clock::manual(START), vec![Box::new(Billing)]);
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    let view = c.call("billing.snapshot", json!({"connection":id})).await.unwrap();
    assert_eq!(view["managed"]["local"]["receipt"]["state"], "uncertain");
    c.call("billing.disconnect", json!({"id":id})).await.unwrap();
    p.data.lock().unwrap()["managed"] = vacant();
    let id = connect(&c, &setup).await;
    let engine = k.ctx(Actor::Owner, None);
    assert_eq!(engine.call("billing.server_review", pick(&id, 1)).await.unwrap_err().code, Code::Uncertain);
    assert_eq!(p.orders.lock().unwrap().len(), 1);
    k.shutdown().await;
}

#[tokio::test]
async fn remote_stale_forged_unavailable_and_expired_choices_never_dispatch() {
    let (c, p, setup) = fixture().await;
    let id = connect(&c, &setup).await;
    assert!(c.call("billing.server_review", pick(&id, 1)).await.is_err());
    for (path, value) in [
        ("/offers/0/target/storage_gib", json!(0)),
        ("/offers/0/due_now/minor", json!(-1)),
        ("/offers/0/monthly/currency", json!("USD")),
        ("/offers/0/kind", json!("wake")),
        ("/offers/0/target/location", json!(p.token)),
        ("/offers/0/target/plan", json!("invalid/id")),
        ("/state", json!("running")),
    ] {
        let mut m = vacant();
        *m.pointer_mut(path).unwrap() = value;
        let mut data = sample();
        data["managed"] = m;
        data["revision"] = json!(2);
        *p.data.lock().unwrap() = data;
        assert!(c.call("billing.snapshot", json!({"connection":id})).await.is_err());
    }
    p.data.lock().unwrap()["managed"] = vacant();
    let get = || c.call("billing.server_review", pick(&id, 2));
    let review = get().await.unwrap();
    let input = json!({"review":review,"token":p.order_token});
    for remote in [c.clone().with_paired(true), c.clone().with_remote_origin(true)] {
        assert_eq!(remote.call("billing.server_review", pick(&id, 2)).await.unwrap_err().code, Code::Denied);
        assert_eq!(remote.call("billing.server_order", input.clone()).await.unwrap_err().code, Code::Denied);
    }
    let mut tampered = input.clone();
    tampered["review"]["request"]["offer"]["due_now"]["minor"] = json!(0);
    assert!(c.call("billing.server_order", tampered).await.is_err());
    p.data.lock().unwrap()["managed"]["offers"][0]["monthly"]["minor"] = json!(999);
    assert!(c.call("billing.server_order", input).await.is_err());
    p.data.lock().unwrap()["managed"] = vacant();
    let review = get().await.unwrap();
    assert!(c.call("billing.server_order", json!({"review":review,"token":p.token})).await.is_err());
    let review = get().await.unwrap();
    c.k.clock().advance(60000);
    p.data.lock().unwrap()["as_of"] = json!(START + 60000);
    assert!(c.call("billing.server_order", json!({"review":review,"token":p.order_token})).await.is_err());
    assert!(p.orders.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_storage_offer_cannot_shrink_the_disk_or_move_the_server() {
    let (c, p, setup) = fixture().await;
    for (size, location) in [(40, "test-west"), (160, "test-east")] {
        let mut m = vacant();
        m["current"] = target();
        m["state"] = json!("running");
        m["offers"][0]["kind"] = json!("storage");
        m["offers"][0]["target"]["storage_gib"] = json!(size);
        m["offers"][0]["target"]["location"] = json!(location);
        p.data.lock().unwrap()["managed"] = m;
        assert!(c.call("billing.connect", setup.clone()).await.is_err());
    }
    assert!(p.orders.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_commercial_service_needs_verified_terms_and_a_review_route() {
    let (c, p, setup) = fixture().await;
    {
        let mut v = p.data.lock().unwrap();
        v["subscription"] = json!("none");
        v["current_plan"] = Value::Null;
        v["period_end"] = Value::Null;
        v["plans"][0]["commercial_service"] = json!(true);
    }
    let id = connect(&c, &setup).await;
    let available = async || {
        c.call("billing.connection", json!({})).await.unwrap()["commercial_plans"].as_bool().unwrap()
    };
    assert!(available().await);
    let query = json!({"connection":id});
    p.data.lock().unwrap()["plans"][0]["commercial_service"] = json!(false);
    assert!(c.call("billing.snapshot", query.clone()).await.is_err());
    assert!(available().await);
    for (n, (flag, checkout, subscribed, expected)) in [
        (false, true, false, false),
        (true, false, false, false),
        (true, true, false, true),
        (true, true, true, false),
    ]
    .into_iter()
    .enumerate()
    {
        {
            let mut v = p.data.lock().unwrap();
            v["revision"] = json!(n + 2);
            v["plans"][0]["commercial_service"] = json!(flag);
            v["actions"] = if checkout { sample()["actions"].clone() } else { json!([]) };
            if subscribed {
                v["subscription"] = json!("active");
                v["current_plan"] = json!("test");
            }
        }
        c.call("billing.snapshot", query.clone()).await.unwrap();
        assert_eq!(available().await, expected);
    }
}
