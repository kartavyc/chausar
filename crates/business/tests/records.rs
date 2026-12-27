//! What the records screen relies on: kept views, a field added to a built-in kind, a kind added
//! from nothing, and the things a person cannot change by hand.
use chausar_business::Business;
use chausar_kernel::testkit::{self, owner};
use chausar_kernel::{Ctx, Kernel};
use serde_json::{Value, json};

async fn engine() -> (Kernel, Ctx) {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let c = owner(&k);
    (k, c)
}
async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

#[tokio::test]
async fn a_view_is_kept_found_by_its_kind_and_put_away() {
    let (_k, c) = engine().await;
    let filters = json!([{"field": "source", "op": "eq", "value": "referral"}]);
    let v = call(
        &c,
        "objects.create",
        json!({"type": "saved_view", "fields": {"name": "Referrals", "of": "lead", "filters": filters, "sort": [{"field": "name", "dir": "asc"}]}}),
    )
    .await;
    call(
        &c,
        "objects.create",
        json!({"type": "saved_view", "fields": {"name": "Other kind", "of": "customer"}}),
    )
    .await;
    let found = call(
        &c,
        "objects.query",
        json!({"type": "saved_view", "where": [{"field": "of", "op": "eq", "value": "lead"}]}),
    )
    .await;
    assert_eq!(found["total"], 1);
    assert_eq!(found["rows"][0]["title"], "Referrals");
    assert_eq!(found["rows"][0]["fields"]["filters"], filters, "the filters come back exactly as saved");
    // A view without a name or a kind is refused, so a broken one is never kept.
    assert!(c.call("objects.create", json!({"type": "saved_view", "fields": {"of": "lead"}})).await.is_err());
    call(&c, "objects.archive", json!({"id": v["id"]})).await;
    let after = call(
        &c,
        "objects.query",
        json!({"type": "saved_view", "where": [{"field": "of", "op": "eq", "value": "lead"}]}),
    )
    .await;
    assert_eq!(after["total"], 0);
}

#[tokio::test]
async fn a_field_is_added_to_a_built_in_kind_and_a_new_kind_is_made() {
    let (_k, c) = engine().await;
    let lead = call(&c, "objects.type_get", json!({"name": "lead"})).await;
    let mut fields = lead["fields"].as_array().unwrap().clone();
    fields.push(json!({"key": "budget", "title": "Budget", "kind": "money"}));
    let mut save = lead.clone();
    save["fields"] = json!(fields);
    // What objects.types adds (built in, managed) is not something a save takes (finding 52).
    for k in ["builtin", "managed"] {
        save.as_object_mut().unwrap().remove(k);
    }
    let saved = call(&c, "objects.type_save", save).await;
    assert!(saved["fields"].as_array().unwrap().iter().any(|f| f["key"] == "budget"));
    let made = call(
        &c,
        "objects.create",
        json!({"type": "lead", "fields": {"name": "Zoya Khan", "budget": {"minor": 500000, "currency": "INR"}}}),
    )
    .await;
    assert_eq!(made["fields"]["budget"]["minor"], 500_000);
    // The built-in steps are untouched by the extra field.
    assert_eq!(made["state"], "new");

    // A kind from nothing: a name field, a title, and a record of it.
    call(
        &c,
        "objects.type_save",
        json!({"name": "vehicle", "title": "Vehicle", "plural": "Vehicles", "title_field": "name",
               "fields": [{"key": "name", "title": "Name", "kind": "text", "required": true}]}),
    )
    .await;
    let v = call(&c, "objects.create", json!({"type": "vehicle", "fields": {"name": "Delivery van"}})).await;
    assert_eq!(v["title"], "Delivery van");
    let types = call(&c, "objects.types", json!({})).await;
    assert!(types.as_array().unwrap().iter().any(|t| t["name"] == "vehicle"));
}

#[tokio::test]
async fn evidence_attached_to_a_record_is_found_through_its_links() {
    let (_k, c) = engine().await;
    let lead = call(&c, "objects.create", json!({"type": "lead", "fields": {"name": "Imran Sheikh"}})).await;
    let proof = call(
        &c,
        "objects.create",
        json!({"type": "evidence", "fields": {"title": "Enquiry email", "kind": "message", "about": [lead["id"]]}}),
    )
    .await;
    let rel = call(&c, "objects.related", json!({"id": lead["id"]})).await;
    let hit = rel
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["id"] == proof["id"])
        .expect("the evidence shows from the record");
    assert_eq!(hit["type"], "evidence");
    // What a screen shows as where a value came from is the engine's own lineage.
    let o = call(&c, "objects.get", json!({"id": lead["id"], "lineage": true})).await;
    assert!(o["lineage"]["name"]["actor"].is_string(), "{o}");
}
