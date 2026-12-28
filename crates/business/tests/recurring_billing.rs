use chausar_business::Business;
use chausar_kernel::approval::{self, Approval, ApprovalState};
use chausar_kernel::{
    Actor, Autonomy, Clock, Code, Ctx, DAY, Error, HOUR, Kernel, MINUTE, Module, Setup, testkit,
};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

const SAVE: &str = "money.recurring_save";
const RUN: &str = "money.recurring_run";

struct Access {
    level: Autonomy,
    cross_midnight: Option<(Clock, Arc<AtomicBool>)>,
}

#[async_trait::async_trait]
impl Module for Access {
    fn name(&self) -> &'static str {
        "recurring_billing_test"
    }

    fn register(&self, s: &mut Setup) {
        let level = self.level;
        s.autonomy(move |_, _, _| Ok(level));
        if let Some((clock, armed)) = self.cross_midnight.clone() {
            s.gate(move |_, actor| {
                // Dispatch rechecks this after validating the persisted approval and before writing.
                if matches!(actor, Actor::Agent { .. }) && armed.swap(false, Ordering::SeqCst) {
                    clock.advance(MINUTE);
                }
                Ok(None)
            });
        }
    }
}

fn open(clock: Clock, access: Access) -> Kernel {
    testkit::open(testkit::temp_home(), clock, vec![Box::new(Business), Box::new(access)])
}

fn frozen() -> Kernel {
    open(Clock::manual(testkit::START), Access { level: Autonomy::Autonomous, cross_midnight: None })
}

async fn start(k: &Kernel) {
    k.start().await.unwrap();
    testkit::eventually("the daily billing job to schedule its next run", || {
        k.db().read(|db| {
            Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM jobs WHERE kind='business.daily' AND state='queued' AND run_at>?)",
                [k.now()],
                |r| r.get(0),
            )?)
        }).unwrap()
    }).await;
}

async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

async fn fails(c: &Ctx, op: &str, input: Value, code: Code) -> Error {
    let error = c.call(op, input).await.expect_err(op);
    assert_eq!(error.code, code, "{op}: {error:?}");
    error
}

async fn customer(c: &Ctx, name: &str, email: &str) -> Value {
    call(c, "objects.create", json!({"type":"customer","fields":{"name":name,"email":email}})).await["id"]
        .clone()
}

fn plan(customer: &Value, name: &str, starts_on: &str, day: u32) -> Value {
    json!({
        "customer":customer, "title":name, "starts_on":starts_on, "day":day, "every":"month",
        "lines":[{"description":"Workshop care", "unit_minor":5000}]
    })
}

async fn get(c: &Ctx, id: &Value) -> Value {
    call(c, "objects.get", json!({"id":id})).await
}

fn approval(k: &Kernel, id: &str) -> Approval {
    k.db().read(|db| approval::get(db, id)).unwrap()
}

async fn ask(c: &Ctx, op: &str, input: Value) -> Approval {
    let e = fails(c, op, input, Code::ApprovalRequired).await;
    approval(&c.k, e.data.unwrap()["approval_id"].as_str().unwrap())
}

fn answer(a: &Approval) -> Value {
    json!({"id":a.id,"approve":true,"seen":a.facts.bound})
}

async fn settle(owner: &Ctx, a: &Approval) -> Approval {
    call(owner, "approvals.answer", answer(a)).await;
    testkit::eventually("the billing approval to finish", || {
        matches!(approval(&owner.k, &a.id).state, ApprovalState::Done | ApprovalState::Failed)
    })
    .await;
    approval(&owner.k, &a.id)
}

#[tokio::test]
async fn manual_runs_require_a_fixed_approval_at_every_autonomy_level() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let k = open(Clock::manual(testkit::START), Access { level, cross_midnight: None });
        start(&k).await;
        let owner = testkit::owner(&k);
        let bot = testkit::agent(&k, "agt_billing");
        let buyer = customer(&owner, "Cedar Workshop", "accounts@cedar.example").await;
        let mut input = plan(&buyer, "Monthly care", "2026-01-05", 5);
        let row = call(&owner, SAVE, input.clone()).await;
        let mut ended = plan(&buyer, "Expiring schedule", "2026-01-01", 5);
        ended["ends_on"] = json!("2026-01-04");
        let expiring = call(&owner, SAVE, ended).await;
        call(
            &owner,
            "permissions.save",
            json!({
                "policy":{"title":"Run recurring billing","rule":"allow","scope":{"tools":[RUN]}}
            }),
        )
        .await;

        let pending = ask(&bot, RUN, json!({})).await;
        assert_eq!(ask(&bot, RUN, json!({})).await.id, pending.id);
        let mut remember = answer(&pending);
        remember["remember"] = json!("tool");
        fails(&owner, "approvals.answer", remember, Code::InvalidInput).await;
        let mut edited = answer(&pending);
        edited["input"] = json!({});
        fails(&owner, "approvals.answer", edited, Code::InvalidInput).await;
        let shown = json!(pending.facts.shown).to_string();
        for expected in ["Monthly care", "Cedar Workshop", "Workshop care", "2026-01-05", "2026-02-05"] {
            assert!(shown.contains(expected), "{shown}");
        }
        assert!(shown.contains("Expiring schedule") && shown.contains("No more drafts"), "{shown}");
        assert_eq!(get(&owner, &row["id"]).await["version"], row["version"]);

        // Terms can change while the visible total and period stay the same.
        input["id"] = row["id"].clone();
        input["lines"][0]["description"] = json!("Updated workshop care");
        call(&owner, SAVE, input).await;
        fails(&owner, "approvals.answer", answer(&pending), Code::Conflict).await;

        let fresh = ask(&bot, RUN, json!({})).await;
        assert_ne!(fresh.id, pending.id);
        assert_eq!(approval(&k, &pending.id).state, ApprovalState::Withdrawn);
        let done = settle(&owner, &fresh).await;
        assert_eq!(done.state, ApprovalState::Done, "{done:?}");
        assert_eq!(get(&owner, &expiring["id"]).await["state"], "ended");
        let result = done.result.unwrap();
        let invoices = result["invoices"].as_array().unwrap();
        assert_eq!(invoices.len(), 1);
        assert_eq!(get(&owner, &invoices[0]).await["state"], "draft");
        let replay = bot.call_under(Some(&fresh.id), RUN, json!({})).await.unwrap_err();
        assert_eq!(replay.code, Code::ApprovalRequired);
        assert_eq!(call(&owner, RUN, json!({})).await["invoices"], json!([]));
        k.shutdown().await;
    }
}

#[tokio::test]
async fn the_write_rechecks_the_due_set_after_the_kernel_validates_the_approval() {
    let clock = Clock::manual(testkit::START + 14 * HOUR - MINUTE);
    let armed = Arc::new(AtomicBool::new(false));
    let k = open(
        clock.clone(),
        Access { level: Autonomy::Autonomous, cross_midnight: Some((clock, armed.clone())) },
    );
    start(&k).await;
    let owner = testkit::owner(&k);
    let bot = testkit::agent(&k, "agt_billing");
    let buyer = customer(&owner, "Beech Workshop", "accounts@beech.example").await;
    let first = call(&owner, SAVE, plan(&buyer, "First schedule", "2026-01-05", 5)).await;
    call(&owner, SAVE, plan(&buyer, "Second schedule", "2026-01-06", 6)).await;
    let pending = ask(&bot, RUN, json!({})).await;
    assert!(!json!(pending.facts.shown).to_string().contains("Second schedule"));

    armed.store(true, Ordering::SeqCst);
    let done = settle(&owner, &pending).await;
    assert_eq!(done.state, ApprovalState::Failed, "{done:?}");
    assert_eq!(
        done.result.unwrap()["message"],
        "The recurring billing terms changed. Ask for approval again."
    );
    assert_eq!(get(&owner, &first["id"]).await["version"], first["version"]);
    assert_eq!(call(&owner, "objects.query", json!({"type":"invoice"})).await["total"], 0);

    let fresh = ask(&bot, RUN, json!({})).await;
    assert!(json!(fresh.facts.shown).to_string().contains("Second schedule"));
    assert_eq!(settle(&owner, &fresh).await.result.unwrap()["invoices"].as_array().unwrap().len(), 2);
    k.shutdown().await;
}

#[tokio::test]
async fn monthly_starts_and_edits_follow_the_calendar_and_keep_discarded_periods_closed() {
    let k = frozen();
    let owner = testkit::owner(&k);
    let bot = testkit::agent(&k, "agt_billing");
    let buyer = customer(&owner, "Juniper Workshop", "accounts@juniper.example").await;
    let start = plan(&buyer, "Late January start", "2026-01-31", 1);
    let future = call(&owner, SAVE, start.clone()).await;
    assert_eq!(future["fields"]["next_on"], "2026-02-01");
    let legacy = call(&owner, SAVE, plan(&buyer, "Legacy cursor", "2026-01-31", 1)).await;
    k.db()
        .write(|tx| {
            tx.execute(
                "UPDATE objects SET fields=json_set(fields,'$.next_on','2026-01-01') WHERE id=?",
                [legacy["id"].as_str().unwrap()],
            )?;
            Ok(())
        })
        .unwrap();
    assert_eq!(call(&owner, RUN, json!({})).await["invoices"], json!([]));
    let forecast = call(&owner, "money.forecast", json!({"months":2})).await;
    assert_eq!(forecast["months"][0]["recurring"], json!({}));
    assert_eq!(forecast["months"][1]["recurring"]["INR"]["minor"], 10_000);

    let mut consumed = plan(&buyer, "Change the day", "2026-01-01", 1);
    let saved = call(&owner, SAVE, consumed.clone()).await;
    let invoice = call(&owner, RUN, json!({})).await["invoices"][0].clone();
    call(&owner, "money.invoice_void", json!({"id":invoice,"reason":"Draft cancelled"})).await;
    consumed["id"] = saved["id"].clone();
    consumed["version"] = get(&owner, &saved["id"]).await["version"].clone();
    consumed["day"] = json!(31);
    let pending = ask(&bot, SAVE, consumed.clone()).await;
    let next = pending.facts.shown.iter().find(|line| line.label == "Next draft").unwrap();
    assert_eq!(next.before.as_deref(), Some("2026-02-01"));
    assert_eq!(next.text, "2026-02-28");
    let changed = call(&owner, SAVE, consumed.clone()).await;
    assert_eq!(changed["fields"]["next_on"], next.text);
    consumed["version"] = changed["version"].clone();
    consumed["every"] = json!("quarter");
    let quarterly = call(&owner, SAVE, consumed.clone()).await;
    assert_eq!(quarterly["fields"]["next_on"], "2026-04-30");
    consumed["version"] = quarterly["version"].clone();
    consumed["starts_on"] = json!("2026-03-12");
    assert_eq!(call(&owner, SAVE, consumed).await["fields"]["next_on"], "2026-03-31");

    k.clock().advance(26 * DAY);
    assert_eq!(call(&owner, RUN, json!({})).await["invoices"], json!([]));
    k.clock().advance(DAY);
    let made = call(&owner, RUN, json!({})).await;
    let ids = made["invoices"].as_array().unwrap();
    assert_eq!(ids.len(), 2);
    for id in ids {
        assert_eq!(get(&owner, id).await["fields"]["period"], "2026-02-01");
    }
    assert_eq!(get(&owner, &invoice).await["state"], "discarded");
    k.shutdown().await;
}

#[tokio::test]
async fn the_daily_job_still_drafts_due_invoices_without_a_manual_approval() {
    let k = frozen();
    let owner = testkit::owner(&k);
    let buyer = customer(&owner, "Birch Workshop", "accounts@birch.example").await;
    let saved = call(&owner, SAVE, plan(&buyer, "Daily billing fixture", "2026-01-05", 5)).await;
    start(&k).await;
    let invoices = call(&owner, "objects.query", json!({"type":"invoice"})).await;
    assert_eq!(invoices["total"], 1);
    assert_eq!(invoices["rows"][0]["state"], "draft");
    assert_eq!(invoices["rows"][0]["fields"]["plan"], saved["id"]);
    assert_eq!(get(&owner, &saved["id"]).await["fields"]["next_on"], "2026-02-05");
    k.shutdown().await;
}

#[tokio::test]
async fn reassigning_a_plan_does_not_reopen_periods_when_old_drafts_are_erased() {
    let k = frozen();
    let owner = testkit::owner(&k);
    let old_buyer = customer(&owner, "Hazel Workshop", "accounts@hazel.example").await;
    let new_buyer = customer(&owner, "Willow Workshop", "accounts@willow.example").await;
    let mut input = plan(&old_buyer, "Workshop maintenance", "2026-01-01", 1);
    let row = call(&owner, SAVE, input.clone()).await;
    let draft = call(&owner, RUN, json!({})).await["invoices"][0].clone();
    input["id"] = row["id"].clone();
    input["customer"] = new_buyer;
    call(&owner, SAVE, input.clone()).await;
    call(&owner, "privacy.forget", json!({"subject":old_buyer})).await;
    fails(&owner, "objects.get", json!({"id":draft}), Code::NotFound).await;

    input["day"] = json!(31);
    let edited = call(&owner, SAVE, input).await;
    assert_eq!(edited["fields"]["next_on"], "2026-02-28");
    k.clock().advance(26 * DAY);
    assert_eq!(call(&owner, RUN, json!({})).await["invoices"], json!([]));
    k.shutdown().await;
}

#[tokio::test]
async fn erased_customers_stay_out_of_new_billing_and_forecast_but_issued_invoices_can_settle() {
    let k = frozen();
    let owner = testkit::owner(&k);
    let retained = customer(&owner, "Elm Workshop", "accounts@elm.example").await;
    let removed = customer(&owner, "Ash Workshop", "accounts@ash.example").await;
    let live = customer(&owner, "Fir Workshop", "accounts@fir.example").await;
    let invoice_input =
        json!({"customer": retained, "lines":[{"description":"Archived job", "unit_minor":5000}]});
    let draft = call(&owner, "money.invoice_create", invoice_input.clone()).await;
    let issued = call(&owner, "money.invoice_issue", json!({"id":draft["id"]})).await;
    let order = call(&owner, "money.order_create", invoice_input.clone()).await;
    let mut retained_plan = plan(&retained, "Elm plan", "2026-01-05", 5);
    let retained_row = call(&owner, SAVE, retained_plan.clone()).await;
    call(&owner, SAVE, plan(&removed, "Ash plan", "2026-01-05", 5)).await;
    let live_row = call(&owner, SAVE, plan(&live, "Fir plan", "2026-01-05", 5)).await;
    for id in [&retained, &removed] {
        call(&owner, "privacy.forget", json!({"subject":id})).await;
        fails(&owner, SAVE, plan(id, "New plan", "2026-01-05", 5), Code::NotFound).await;
    }

    retained_plan["id"] = retained_row["id"].clone();
    retained_plan["customer"] = live.clone();
    fails(&owner, SAVE, retained_plan, Code::NotFound).await;
    fails(&owner, "money.invoice_create", invoice_input, Code::NotFound).await;
    fails(&owner, "money.invoice_create", json!({"customer":live,"order":order["id"]}), Code::NotFound).await;
    let rr = call(&owner, "money.recurring_revenue", json!({})).await;
    assert_eq!(rr["plans"], 1);
    assert_eq!(rr["monthly"]["INR"]["ids"], json!([live_row["id"]]));
    assert_eq!(rr["yearly"]["INR"]["minor"], 60_000);
    let forecast = call(&owner, "money.forecast", json!({"months":2})).await;
    for month in forecast["months"].as_array().unwrap() {
        assert_eq!(month["recurring"]["INR"]["ids"], json!([live_row["id"]]));
        assert_eq!(month["recurring"]["INR"]["minor"], 5000);
    }
    assert_eq!(forecast["months"][0]["receivables"]["INR"]["minor"], 5000);

    let made = call(&owner, RUN, json!({})).await;
    assert_eq!(made["invoices"].as_array().unwrap().len(), 1);
    let credit = call(
        &owner,
        "money.credit_note_issue",
        json!({
            "invoice":issued["id"],"reason":"Final adjustment","taxable_minor":1000
        }),
    )
    .await;
    assert_eq!(credit["fields"]["total"]["minor"], 1000);
    call(
        &owner,
        "money.payment_record",
        json!({
            "invoice":issued["id"],"amount_minor":4000,"method":"cash"
        }),
    )
    .await;
    assert_eq!(get(&owner, &issued["id"]).await["state"], "paid");
    k.shutdown().await;
}
