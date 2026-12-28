//! Only synthetic receipts. No accounts or network are involved.
use chausar_kernel::{
    Actor, Autonomy, Code, Ctx, DAY, Dispatch, Effect, Error, Facts, HOUR, Module, Money, Op, Receipt,
    Result, Role, Setup,
    external::ReceiptOptions,
    policy::spending::Payment,
    testkit::{self, owner},
};
use serde_json::{Value, json};

const GET: &str = "permissions.spending_limit";
const SET: &str = "permissions.set_spending_limit";
const PAY: &str = "test.purchase";

fn amount(minor: i64) -> Money {
    Money { minor, currency: "USD".into() }
}

fn limit(minor: i64, period: &str) -> Value {
    json!({"amount":amount(minor),"period":period,"timezone":"Asia/Kolkata"})
}

fn edit(view: &Value, limit: Value) -> Value {
    json!({"workspace_id":view["workspace_id"],"revision":view["revision"],"limit":limit})
}

async fn status(c: &Ctx) -> Value {
    c.call(GET, json!({})).await.unwrap()
}

async fn save(c: &Ctx, limit: Value) -> Value {
    c.call(SET, edit(&status(c).await, limit)).await.unwrap()
}

async fn another(c: &Ctx) -> Ctx {
    let w = c
        .call("workspaces.create", json!({"name":"Workshop","kind":"business","timezone":"UTC"}))
        .await
        .unwrap();
    c.k.ctx(Actor::Owner, w["id"].as_str())
}

fn options(amount: Option<Money>) -> ReceiptOptions {
    ReceiptOptions { payment: Some(Payment { amount, key: None }), project: None }
}

async fn attempt(c: &Ctx, key: &str, price: i64, outcome: Dispatch) -> Result<Receipt> {
    c.external_with_options(
        PAY,
        key,
        "Order",
        json!({"price":price}),
        options(Some(amount(price))),
        || async move { outcome },
    )
    .await
}

fn done() -> Dispatch {
    Dispatch::Confirmed(json!({"id":"accepted"}))
}

struct Fixture;
#[async_trait::async_trait]
impl Module for Fixture {
    fn name(&self) -> &'static str {
        "fixture"
    }

    fn register(&self, s: &mut Setup) {
        s.autonomy(|_, actor, _| {
            Ok(match actor.agent_id() {
                Some("suggest") => Autonomy::Suggest,
                Some("prepare") => Autonomy::Prepare,
                Some("limited") => Autonomy::WithinLimits,
                _ => Autonomy::Autonomous,
            })
        });
        s.ops.add(
            Op::new(Effect::Spend, PAY, "Purchase").facts(|v| {
                let amount: Option<Money> = serde_json::from_value(v["price"].clone()).ok();
                Facts {
                    payment: Some(Payment {
                        amount: amount.clone(),
                        key: v["key"].as_str().map(String::from),
                    }),
                    amount,
                    ..Default::default()
                }
            }),
            |c: Ctx, v: Value| async move {
                let amount = serde_json::from_value(v["price"].clone()).ok();
                c.external_with_options(
                    PAY,
                    v["key"].as_str().unwrap(),
                    "Order",
                    v.clone(),
                    options(amount),
                    || async { done() },
                )
                .await
            },
        );
    }
}

#[tokio::test]
async fn only_a_direct_host_owner_can_change_the_current_account_revision() {
    let k = testkit::kernel(vec![Box::new(Fixture)]).await;
    let a = owner(&k);
    let b = another(&a).await;
    let original = status(&a).await;
    assert!(original["limit"].is_null());
    let change = edit(&original, limit(100, "month"));
    let person = |role| a.clone().with_actor(Actor::Person { device_id: "paired".into(), role });
    for other in [
        person(Role::Viewer),
        person(Role::Member),
        person(Role::Owner),
        a.clone().with_paired(true),
        a.clone().with_remote_origin(true),
        a.clone().with_local_script(),
        a.clone().with_model_request("input".into()),
        a.clone().with_actor(Actor::system("fixture")),
        a.clone().with_actor(Actor::Workflow {
            workflow_id: "flow".into(),
            run_id: "run".into(),
            step: None,
            reach: None,
        }),
        testkit::agent(&k, "suggest"),
        testkit::agent(&k, "prepare"),
        testkit::agent(&k, "limited"),
        testkit::agent(&k, "auto"),
    ] {
        assert_eq!(other.call(GET, json!({})).await.unwrap_err().code, Code::Denied);
        assert_eq!(other.call(SET, change.clone()).await.unwrap_err().code, Code::Denied);
    }
    assert_eq!(b.call(SET, change.clone()).await.unwrap_err().code, Code::Conflict);
    let stale = edit(&status(&b).await, Value::Null);
    a.call(SET, change).await.unwrap();
    assert_eq!(b.call(SET, stale).await.unwrap_err().code, Code::Conflict);
    let saved = status(&b).await;
    let mut missing = edit(&saved, Value::Null);
    missing.as_object_mut().unwrap().remove("limit");
    assert!(b.call(SET, missing).await.is_err());
    for bad in [
        limit(0, "day"),
        limit(i64::MIN, "week"),
        limit(1, "year"),
        json!({"amount":{"minor":5,"currency":"XYZ"},"period":"day","timezone":"UTC"}),
        json!({"amount":amount(5),"period":"month","timezone":"No/SuchZone"}),
    ] {
        assert_eq!(b.call(SET, edit(&saved, bad)).await.unwrap_err().code, Code::InvalidInput);
    }
    for (name, input) in [
        ("settings.get", json!({"key":"account:spending_limit"})),
        ("settings.set", json!({"key":"account:spending_limit","value":null})),
    ] {
        assert_eq!(a.call(name, input).await.unwrap_err().code, Code::NotFound);
    }
    assert_eq!(status(&b).await, saved);
    assert!(save(&b, Value::Null).await["limit"].is_null());
    k.shutdown().await;
}

#[tokio::test]
async fn no_allowance_or_approval_bypasses_the_shared_balance() {
    let k = testkit::kernel(vec![Box::new(Fixture)]).await;
    let a = owner(&k);
    let b = another(&a).await;
    let bot = testkit::agent(&k, "prepare");
    let other = b.clone().with_actor(testkit::agent(&k, "auto").actor);
    let buy = |key: &str, n| json!({"key":key,"price":amount(n)});
    save(&a, limit(10, "month")).await;
    let request = bot.call(PAY, buy("first", 5)).await.unwrap_err();
    assert_eq!(request.code, Code::ApprovalRequired);
    let id = request.data.unwrap()["approval_id"].clone();
    assert_eq!(status(&b).await["reserved"]["minor"], 0);
    let rule =
        json!({"title":"Allowed","scope":{"tools":[PAY]},"rule":"allow","limits":{"max_each":amount(50)}});
    b.call("permissions.save", json!({"policy":rule})).await.unwrap();
    let receipt = other.call(PAY, buy("second", 10)).await.unwrap();
    assert_eq!(other.call(PAY, buy("second", 10)).await.unwrap(), receipt);
    assert_eq!(other.call(PAY, buy("second", 9)).await.unwrap_err().code, Code::Conflict);
    assert_eq!(other.call(PAY, buy("third", 1)).await.unwrap_err().code, Code::BudgetExceeded);
    assert_eq!(
        a.call("approvals.answer", json!({"id":id,"approve":true,"seen":testkit::seen(&id)}))
            .await
            .unwrap_err()
            .code,
        Code::BudgetExceeded
    );
    a.call("approvals.answer", json!({"id":id,"approve":false})).await.unwrap();
    let view = status(&a).await;
    assert_eq!(view["spent"], json!(amount(10)));
    assert_eq!(view["remaining"]["minor"], 0);
    assert_eq!(save(&b, limit(12, "month")).await["remaining"]["minor"], 2);
    k.shutdown().await;
}

#[tokio::test]
async fn an_unreadable_or_mismatched_amount_never_reaches_approval_with_a_limit() {
    let k = testkit::kernel(vec![Box::new(Fixture)]).await;
    let c = owner(&k);
    let unknown = json!({"key":"one"});
    assert_eq!(
        testkit::agent(&k, "auto").call(PAY, unknown.clone()).await.unwrap_err().code,
        Code::ApprovalRequired
    );
    save(&c, limit(100, "day")).await;
    for agent in ["suggest", "prepare", "limited", "auto"] {
        let bot = testkit::agent(&k, agent);
        for input in [
            unknown.clone(),
            json!({"key":"two","price":amount(-1)}),
            json!({"key":"three","price":{"minor":1,"currency":"CAD"}}),
            json!({"key":"four","price":amount(101)}),
        ] {
            assert_eq!(bot.call(PAY, input).await.unwrap_err().code, Code::BudgetExceeded);
        }
    }
    assert_eq!(c.call(PAY, unknown).await.unwrap_err().code, Code::BudgetExceeded);
    assert_eq!(status(&c).await["remaining"]["minor"], 100);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_concurrent_payment_cannot_use_money_held_by_a_lost_reply() {
    let k = testkit::kernel(vec![]).await;
    let a = owner(&k);
    let b = another(&a).await;
    save(&a, limit(10, "day")).await;
    let (started, waiting) = tokio::sync::oneshot::channel();
    let child = a.clone();
    let task = tokio::spawn(async move {
        child
            .external_with_options(PAY, "lost", "Order", json!({}), options(Some(amount(8))), || async move {
                started.send(()).unwrap();
                std::future::pending().await
            })
            .await
    });
    waiting.await.unwrap();
    assert_eq!(status(&b).await["reserved"]["minor"], 8);
    assert_eq!(attempt(&b, "other", 3, done()).await.unwrap_err().code, Code::BudgetExceeded);
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    let lost = attempt(&a, "lost", 8, done()).await.unwrap_err();
    assert_eq!(lost.code, Code::Uncertain);
    let id = lost.data.unwrap()["receipt_id"].clone();
    assert_eq!(status(&b).await["remaining"]["minor"], 2);
    a.call("receipts.settle", json!({"id":id,"attempt":1,"happened":false})).await.unwrap();
    assert_eq!(status(&b).await["remaining"]["minor"], 10);
    assert_eq!(
        attempt(&a, "lost", 7, Dispatch::Unknown("no reply".into())).await.unwrap_err().code,
        Code::Uncertain
    );
    assert_eq!(status(&b).await["reserved"]["minor"], 7);
    assert!(a.call("receipts.settle", json!({"id":id,"attempt":1,"happened":false})).await.is_err());
    a.call("receipts.settle", json!({"id":id,"attempt":2,"happened":true})).await.unwrap();
    assert_eq!(status(&b).await["spent"]["minor"], 7);
    assert!(attempt(&b, "other", 3, Dispatch::Rejected(Error::conflict("changed"))).await.is_err());
    assert_eq!(status(&a).await["remaining"]["minor"], 3);
    attempt(&b, "other", 3, done()).await.unwrap();
    assert_eq!(status(&a).await["remaining"]["minor"], 0);
    k.shutdown().await;
}

#[tokio::test]
async fn calendar_boundaries_use_the_saved_zone_and_never_reset_uses_a_sequence() {
    let k = testkit::kernel(vec![]).await;
    let c = owner(&k);
    // Monday, January 5 at 10 AM in Kolkata. Known amounts before opting
    // in are included in calendar totals. A non-resetting limit starts now.
    attempt(&c, "initial", 5, done()).await.unwrap();
    assert_eq!(save(&c, limit(10, "day")).await["spent"]["minor"], 5);
    k.clock().advance(14 * HOUR - 1);
    assert_eq!(status(&c).await["remaining"]["minor"], 5);
    k.clock().advance(1);
    assert_eq!(status(&c).await["remaining"]["minor"], 10);
    assert_eq!(save(&c, limit(10, "week")).await["spent"]["minor"], 5);
    k.clock().advance(6 * DAY - 1);
    assert_eq!(status(&c).await["spent"]["minor"], 5);
    k.clock().advance(1);
    assert_eq!(status(&c).await["spent"]["minor"], 0);
    assert_eq!(save(&c, limit(10, "month")).await["spent"]["minor"], 5);
    k.clock().advance(20 * DAY - 1);
    assert_eq!(status(&c).await["spent"]["minor"], 5);
    k.clock().advance(1);
    assert_eq!(status(&c).await["spent"]["minor"], 0);
    attempt(&c, "before", 4, done()).await.unwrap();
    assert_eq!(save(&c, limit(10, "none")).await["spent"]["minor"], 0);
    attempt(&c, "after", 3, done()).await.unwrap();
    k.clock().advance(370 * DAY);
    assert_eq!(save(&c, limit(12, "none")).await["remaining"]["minor"], 9);
    k.shutdown().await;
}

#[tokio::test]
async fn restoring_an_older_database_keeps_the_later_limit_and_payment_attempts() {
    let home = testkit::temp_home();
    let clock = chausar_kernel::Clock::manual(testkit::START);
    let k = testkit::open(home.clone(), clock.clone(), vec![]);
    let c = owner(&k);
    let copy = home.root().join("before.sqlite");
    k.db().backup_to(&copy).unwrap();
    save(&c, limit(10, "none")).await;
    attempt(&c, "first", 3, done()).await.unwrap();
    assert_eq!(
        attempt(&c, "second", 4, Dispatch::Unknown("lost".into())).await.unwrap_err().code,
        Code::Uncertain
    );
    let previous = status(&c).await;
    k.shutdown().await;
    assert!(k.db().close(std::time::Duration::from_secs(60)));
    let path = k.db().path().to_owned();
    drop(c);
    drop(k);
    for suffix in ["sqlite-wal", "sqlite-shm"] {
        let _ = std::fs::remove_file(path.with_extension(suffix));
    }
    std::fs::copy(copy, path).unwrap();
    let k = testkit::open(home, clock, vec![]);
    assert_eq!(status(&owner(&k)).await, previous);
    assert_eq!(previous["remaining"]["minor"], 3);
    k.shutdown().await;
}

#[tokio::test]
async fn a_short_day_ends_at_midnight_not_after_twenty_four_hours() {
    // New York advances from UTC-5 to UTC-4 on March 8, 2026.
    let midnight = chrono::DateTime::parse_from_rfc3339("2026-03-08T00:00:00-05:00").unwrap();
    let k = testkit::open(
        testkit::temp_home(),
        chausar_kernel::Clock::manual(midnight.timestamp_millis()),
        vec![],
    );
    let c = owner(&k);
    let mut daily = limit(1, "day");
    daily["timezone"] = json!("america/new_york");
    save(&c, daily).await;
    assert_eq!(status(&c).await["limit"]["timezone"], "America/New_York");
    attempt(&c, "spring", 1, done()).await.unwrap();
    k.clock().advance(23 * HOUR - 1);
    assert_eq!(status(&c).await["remaining"]["minor"], 0);
    k.clock().advance(1);
    assert_eq!(status(&c).await["remaining"]["minor"], 1);
    k.shutdown().await;
}
