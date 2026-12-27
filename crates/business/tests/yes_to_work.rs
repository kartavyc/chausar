//! What a person reads before an offer is accepted, a payment changes, regular billing is set up, a
//! button is pressed, a merge is undone or the way records are kept changes: names and amounts
//! from the records, never only an id.
use chausar_business::Business;
use chausar_kernel::testkit::{self, agent, owner};
use chausar_kernel::{Ctx, Kernel};
use serde_json::{Value, json};

async fn ok(c: &Ctx, op: &str, v: Value) -> Value {
    c.call(op, v).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}
/// The lines of the question: "label: text", or "label: before -> after".
async fn asked(c: &Ctx, op: &str, v: Value) -> Vec<String> {
    let (_, f) = c.facts(op, &v).await.unwrap_or_else(|e| panic!("{op}: {e:?}"));
    assert!(f.unread.is_none(), "{op}: {:?}", f.unread);
    let line = |s: &chausar_kernel::shown::Shown| match &s.before {
        Some(was) => format!("{}: {was} -> {}", s.label, s.text),
        None => format!("{}: {}", s.label, s.text),
    };
    f.shown.iter().map(line).collect()
}
fn has(q: &[String], part: &str) {
    assert!(q.iter().any(|l| l.contains(part)), "\"{part}\" in {q:#?}");
}
async fn bench() -> (Kernel, Ctx, Ctx) {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let (me, bot) = (owner(&k), agent(&k, "agt_books"));
    (k, me, bot)
}
async fn customer(me: &Ctx, name: &str) -> Value {
    ok(me, "objects.create", json!({"type": "customer", "fields": {"name": name}})).await["id"].clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn money_steps_name_the_customer_and_the_amounts() {
    let (k, me, bot) = bench().await;
    let asha = customer(&me, "Asha Traders").await;
    let offer = ok(
        &me,
        "money.offer_save",
        json!({"customer": asha, "lines": [{"description": "Sign", "unit_minor": 450_000}]}),
    )
    .await;
    let q = asked(&bot, "money.offer_accept", json!({"id": offer["id"]})).await;
    for part in ["Customer: Asha Traders", "Sign: 1 ×", "4,500", "Total: ", "an order opens at these prices"]
    {
        has(&q, part);
    }

    let lines = json!([{"description": "Care", "unit_minor": 200_000}]);
    let plan = json!({"title": "Monthly care", "customer": asha, "lines": lines, "every": "month", "starts_on": "2026-01-05"});
    let q = asked(&bot, "money.recurring_save", plan.clone()).await;
    for part in [
        "Plan: Monthly care",
        "Customer: Asha Traders",
        "Care: 1 ×",
        "How often: Every month",
        "Starts on: 2026-01-05",
        "Ends on: It is ended by hand",
        "Days to pay: 7",
    ] {
        has(&q, part);
    }
    let saved = ok(&me, "money.recurring_save", plan.clone()).await;
    let mut dearer = plan;
    dearer["id"] = saved["id"].clone();
    dearer["every"] = json!("year");
    dearer["lines"][0]["unit_minor"] = json!(900_000);
    let q = asked(&bot, "money.recurring_save", dearer).await;
    has(&q, "How often: Every month -> Every year");
    assert!(
        q.iter().any(|l| l.starts_with("Total: ") && l.contains("2,000") && l.contains("9,000")),
        "{q:#?}"
    );
    let q = asked(&bot, "money.recurring_run", json!({})).await;
    has(&q, "Draft invoice: Monthly care, Asha Traders, ");
    let q = asked(&bot, "money.recurring_step", json!({"id": saved["id"], "event": "end"})).await;
    has(&q, "Plan: Monthly care");
    has(&q, "for good");
    // What is shown is what is then made.
    let made = ok(&me, "money.recurring_run", json!({})).await;
    assert_eq!(made["invoices"].as_array().unwrap().len(), 1, "{made}");

    let inv = ok(
        &me,
        "money.invoice_create",
        json!({"customer": asha, "lines": [{"description": "Work", "unit_minor": 100_000}]}),
    )
    .await;
    ok(&me, "money.invoice_issue", json!({"id": inv["id"]})).await;
    let paid = ok(
        &me,
        "money.payment_record",
        json!({"invoice": inv["id"], "amount_minor": 100_000, "currency": "INR", "method": "upi"}),
    )
    .await;
    let q = asked(
        &bot,
        "money.payment_step",
        json!({"id": paid["id"], "event": "reverse", "reason": "Wrong shop"}),
    )
    .await;
    for part in [
        "1,000",
        "from Asha Traders",
        "Invoice: ",
        "It is now: Received.",
        "open again",
        "Reason: Wrong shop",
    ] {
        has(&q, part);
    }
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_button_a_type_and_an_undone_merge_say_what_they_do() {
    let (k, me, bot) = bench().await;
    let visit = |fields: Value, actions: Value| {
        json!({"name": "visit", "title": "Visit", "plural": "Visits", "title_field": "name",
               "fields": fields, "actions": actions})
    };
    let name = json!({"key": "name", "title": "Name", "kind": "text", "required": true});
    let day = json!({"key": "day", "title": "Day", "kind": "date"});
    let button = json!([{"name": "bill", "title": "Bill it", "op": "objects.create",
                         "input": {"type": "task", "fields": {"title": "{{fields.name}}"}}}]);
    let q = asked(&bot, "objects.type_save", visit(json!([name, day]), button.clone())).await;
    for part in [
        "New record type: Visit, Visits (visit)",
        "Field: ",
        "Day (day)",
        "\"Bill it\" runs ",
        "(objects.create)",
    ] {
        has(&q, part);
    }
    let t = ok(&me, "objects.type_save", visit(json!([name, day]), button.clone())).await;
    let mut next = visit(json!([name]), json!([]));
    next["version"] = t["version"].clone();
    let q = asked(&bot, "objects.type_save", next).await;
    has(&q, "Field hidden, its values kept: Day (day)");
    has(&q, "Button: \"Bill it\"");

    let v = ok(&me, "objects.create", json!({"type": "visit", "fields": {"name": "Shop 4"}})).await;
    let q = asked(&bot, "objects.act", json!({"id": v["id"], "action": "bill"})).await;
    for part in ["Button: Bill it", "Record: Shop 4", "(objects.create)", "Shop 4"] {
        has(&q, part);
    }

    let (kept, twice) = (customer(&me, "Asha Traders").await, customer(&me, "Asha Trader").await);
    let deal = ok(
        &me,
        "objects.create",
        json!({"type": "project", "fields": {"name": "Shop front", "customer": twice}}),
    )
    .await;
    ok(&me, "objects.merge", json!({"into": kept, "from": [twice]})).await;
    let q = asked(&bot, "objects.unmerge", json!({"id": twice})).await;
    for part in [
        "Comes back as its own record: Asha Trader",
        "It was merged into: Asha Traders",
        "Moves back with it: Shop front",
    ] {
        has(&q, part);
    }
    ok(&me, "objects.update", json!({"id": deal["id"], "fields": {"customer": null}})).await;
    let q = asked(&bot, "objects.unmerge", json!({"id": twice})).await;
    has(&q, "Stays, changed since the merge: Shop front");
    k.shutdown().await;
}
