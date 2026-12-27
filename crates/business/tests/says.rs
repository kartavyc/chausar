//! Every operation says what a call is about in plain words, from its actual input.
use chausar_business::Business;
use chausar_kernel::testkit::{self, owner};
use serde_json::{Value, json};

#[tokio::test]
async fn steps_read_like_the_owner_would_say_them() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let c = owner(&k);
    let say = |op: &'static str, v: Value| {
        let c = c.clone();
        async move { c.facts(op, &v).await.unwrap().1.summary.unwrap() }
    };
    let asha = c
        .call("objects.create", json!({"type": "customer", "fields": {"name": "Asha Traders"}}))
        .await
        .unwrap();
    let id = asha["id"].as_str().unwrap();
    let inv = c
        .call(
            "money.invoice_create",
            json!({"customer": id, "lines": [{"description": "Work", "unit_minor": 100_000}]}),
        )
        .await
        .unwrap();
    let inv = inv["id"].as_str().unwrap();

    assert_eq!(say("objects.get", json!({"id": id})).await, "Open Asha Traders");
    assert_eq!(
        say("objects.create", json!({"type": "customer", "fields": {"name": "Neel Studio"}})).await,
        "Add customer Neel Studio"
    );
    assert_eq!(
        say("objects.query", json!({"type": "invoice", "where": [{"field": "state", "op": "in", "value": ["issued", "part_paid"]}, {"field": "due_date", "op": "lt", "value": "2026-01-05"}]})).await,
        "Look through overdue invoices"
    );
    assert_eq!(
        say("objects.query", json!({"type": "payment", "where": [{"field": "received_on", "op": "gte", "value": "2026-01-01"}], "measures": [{"fn": "sum", "field": "amount", "as": "in"}]})).await,
        "Add up payments this month"
    );
    assert_eq!(
        say("objects.query", json!({"type": "expense", "group_by": [{"field": "spent_on", "bucket": "month"}], "measures": [{"fn": "sum", "field": "amount", "as": "x"}]})).await,
        "Add up expenses by month"
    );
    assert_eq!(
        say("objects.query", json!({"type": "customer", "search": "pune"})).await,
        "Search customers for “pune”"
    );
    assert_eq!(
        say("money.invoice_issue", json!({"id": inv})).await,
        "Issue the draft invoice for Asha Traders"
    );
    assert_eq!(
        say("money.payment_record", json!({"invoice": inv, "amount_minor": 50_000})).await,
        "Record ₹500 from Asha Traders"
    );
    assert_eq!(say("money.summary", json!({"from": "2026-01-01"})).await, "Add up money this month");

    // Briefings and private selections must not reveal the record or handle in chat steps.
    assert_eq!(say("briefings.customer", json!({"id": id})).await, "Review one customer before a call");
    assert_eq!(say("briefings.follow_ups", json!({})).await, "Review customers who need attention");
    assert_eq!(say("briefings.private_follow_ups", json!({})).await, "List private follow-ups");
    assert_eq!(
        say("briefings.change_follow_up", json!({"id":"private-handle", "action":"dismiss"})).await,
        "Change a private follow-up"
    );

    // Every operation has its own words, short, with no field names.
    for op in k.ops().iter() {
        let name = op.spec.name.clone();
        if !(name.starts_with("objects.")
            || name.starts_with("money.")
            || name.starts_with("insights.")
            || name.starts_with("briefings.")
            || name.starts_with("privacy."))
        {
            continue;
        }
        let s = chausar_business::says::facts(&c, &name, &json!({}))
            .summary
            .unwrap_or_else(|| panic!("{name} has no words of its own"));
        assert!(s.chars().count() <= 60, "{name}: {s}");
        assert!(!s.contains('_'), "{name}: {s}");
    }
}
