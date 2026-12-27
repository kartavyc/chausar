use chausar_business::Business;
use chausar_kernel::testkit::{self, agent, first_workspace, owner};
use chausar_kernel::{Actor, Code, Ctx, Kernel};
use serde_json::{Value, json};

async fn engine() -> (Kernel, Ctx) {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let c = owner(&k);
    (k, c)
}
async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}
async fn fails(c: &Ctx, op: &str, input: Value) -> chausar_kernel::Error {
    c.call(op, input).await.expect_err(op)
}
fn events(k: &Kernel, id: &str) -> i64 {
    k.db()
        .read(|c| Ok(c.query_row("SELECT count(*) FROM events WHERE entity_id=?", [id], |r| r.get(0))?))
        .unwrap()
}

#[tokio::test]
async fn records_versions_links_history_and_search() {
    let (k, c) = engine().await;
    let acme = call(
        &c,
        "objects.create",
        json!({"type": "organisation", "fields": {"name": "Acme Traders", "city": "Pune"}}),
    )
    .await;
    let cust = call(&c, "objects.create", json!({"type": "customer", "fields": {"name": "Asha Rao", "email": " Asha@Example.COM ", "organisation": acme["id"]}, "source": "import:test"})).await;
    assert_eq!(cust["fields"]["email"], "asha@example.com");
    assert_eq!(cust["state"], "active");
    assert_eq!(cust["version"], 1);
    let id = cust["id"].as_str().unwrap();
    let e = fails(&c, "objects.create", json!({"type": "customer", "fields": {"email": "x@y.z"}})).await;
    assert_eq!(e.code, Code::InvalidInput, "name is required");
    let e =
        fails(&c, "objects.create", json!({"type": "customer", "fields": {"name": "X", "email": "nope"}}))
            .await;
    assert_eq!(e.data.unwrap()["field"], "email");

    let up = call(&c, "objects.update", json!({"id": id, "fields": {"city": "Mumbai"}, "version": 1})).await;
    assert_eq!(up["version"], 2);
    let e = fails(&c, "objects.update", json!({"id": id, "fields": {"city": "Delhi"}, "version": 1})).await;
    assert_eq!(e.code, Code::Conflict, "a stale version never overwrites");

    let got = call(&c, "objects.get", json!({"id": id, "links": true, "lineage": true})).await;
    assert_eq!(got["links"][0]["rel"], "organisation");
    assert_eq!(got["lineage"]["email"]["source"], "import:test");
    assert_eq!(got["lineage"]["city"]["actor"], "owner");
    let rel = call(&c, "objects.related", json!({"id": acme["id"]})).await;
    assert_eq!(rel[0]["direction"], "in");

    let moved = call(&c, "objects.move", json!({"id": id, "event": "pause"})).await;
    assert_eq!(moved["state"], "paused");
    assert_eq!(
        fails(&c, "objects.move", json!({"id": id, "event": "pause"})).await.code,
        Code::NotAllowedNow
    );
    let h = call(&c, "objects.history", json!({"id": id})).await;
    let kinds: Vec<&str> = h.as_array().unwrap().iter().map(|x| x["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, vec!["state", "updated", "created"]);
    assert_eq!(h[1]["changes"]["city"]["to"], "Mumbai");

    let found = call(&c, "objects.query", json!({"type": "customer", "search": "ash mumb"})).await;
    assert_eq!(found["total"], 1);
    let through = call(
        &c,
        "objects.query",
        json!({"type": "customer", "where": [{"field": "organisation.city", "op": "eq", "value": "Pune"}]}),
    )
    .await;
    assert_eq!(through["total"], 1);
    let none = call(
        &c,
        "objects.query",
        json!({"type": "customer", "where": [{"field": "organisation.city", "op": "eq", "value": "Goa"}]}),
    )
    .await;
    assert_eq!(none["total"], 0);

    let dup = call(
        &c,
        "objects.create",
        json!({"type": "customer", "fields": {"name": "Asha R", "phone": "+91 98765 43210"}}),
    )
    .await;
    let merged = call(&c, "objects.merge", json!({"into": id, "from": [dup["id"]]})).await;
    assert_eq!(merged["fields"]["phone"], "+919876543210", "gaps are filled from the duplicate");
    assert_eq!(merged["fields"]["name"], "Asha Rao", "the kept record wins");
    let all = call(&c, "objects.query", json!({"type": "customer"})).await;
    assert_eq!(all["total"], 1);
    let arch = call(&c, "objects.archive", json!({"id": id})).await;
    assert_eq!(arch["archived"], true);
    assert_eq!(call(&c, "objects.query", json!({"type": "customer"})).await["total"], 0);
    assert!(events(&k, id) >= 4);
}

#[tokio::test]
async fn types_change_without_corrupting_records() {
    let (_k, c) = engine().await;
    let t = call(&c, "objects.type_save", json!({
        "name": "vehicle", "title": "Vehicle", "plural": "Vehicles", "title_field": "plate",
        "fields": [
            {"key": "plate", "title": "Plate", "kind": "text", "required": true, "unique": true},
            {"key": "seats", "title": "Seats", "kind": "text"},
            {"key": "doubled", "title": "Twice the seats", "kind": "computed", "formula": {"mul": [{"field": "seats"}, {"value": 2}]}}
        ],
        "states": {"states": [{"name": "free", "title": "Free"}, {"name": "hired", "title": "Hired"}],
                   "transitions": [{"from": "free", "event": "hire", "to": "hired"}, {"from": "hired", "event": "return", "to": "free"}]}
    })).await;
    assert_eq!(t["version"], 1);
    call(&c, "objects.create", json!({"type": "vehicle", "fields": {"plate": "MH12", "seats": "four"}}))
        .await;
    let e = fails(&c, "objects.create", json!({"type": "vehicle", "fields": {"plate": "MH12"}})).await;
    assert_eq!(e.code, Code::Conflict, "unique plate");
    let base = |fields: Value, version: u32| {
        json!({"name": "vehicle", "title": "Vehicle", "plural": "Vehicles", "title_field": "plate", "fields": fields, "version": version,
        "states": {"states": [{"name": "free", "title": "Free"}, {"name": "hired", "title": "Hired"}], "transitions": [{"from": "free", "event": "hire", "to": "hired"}, {"from": "hired", "event": "return", "to": "free"}]}})
    };
    let e = fails(&c, "objects.type_save", base(json!([{"key": "plate", "title": "Plate", "kind": "text", "required": true}, {"key": "seats", "title": "Seats", "kind": "integer"}]), 1)).await;
    assert_eq!(e.code, Code::Conflict, "text 'four' cannot become an integer");
    let e =
        fails(&c, "objects.type_save", base(json!([{"key": "plate", "title": "Plate", "kind": "text"}]), 0))
            .await;
    assert_eq!(e.code, Code::Conflict, "stale type version");
    let e = fails(&c, "objects.type_save", base(json!([{"key": "plate", "title": "Plate", "kind": "text"}, {"key": "colour", "title": "Colour", "kind": "text", "required": true}]), 1)).await;
    assert_eq!(e.code, Code::InvalidInput, "a new required field needs a default");
    let t = call(&c, "objects.type_save", base(json!([{"key": "plate", "title": "Plate", "kind": "text"}, {"key": "colour", "title": "Colour", "kind": "text", "required": true, "default": "white"}]), 1)).await;
    assert_eq!(t["version"], 2);
    let rows = call(&c, "objects.query", json!({"type": "vehicle"})).await;
    let v = &rows["rows"][0];
    assert_eq!(v["fields"]["colour"], "white", "backfilled");
    assert!(v["fields"].get("seats").is_none(), "removed field hidden");
    let raw = call(&c, "objects.history", json!({"id": v["id"]})).await;
    assert_eq!(raw[0]["source"], "type_change:vehicle:v2");
    // Bring seats back: the saved value returns.
    let t = call(&c, "objects.type_save", base(json!([{"key": "plate", "title": "Plate", "kind": "text"}, {"key": "seats", "title": "Seats", "kind": "text"}, {"key": "colour", "title": "Colour", "kind": "text", "required": true, "default": "white"}]), 2)).await;
    assert_eq!(t["version"], 3);
    let rows = call(&c, "objects.query", json!({"type": "vehicle"})).await;
    assert_eq!(rows["rows"][0]["fields"]["seats"], "four");
    // Built-in types take extra fields but keep their own.
    let mut cust: Value = call(&c, "objects.type_get", json!({"name": "customer"})).await;
    cust["fields"].as_array_mut().unwrap().push(
        json!({"key": "loyalty", "title": "Loyalty tier", "kind": "select", "options": ["gold", "silver"]}),
    );
    cust["fields"].as_array_mut().unwrap().retain(|f| f["key"] != "email");
    // What objects.types adds (built in, managed) is not something a save takes (finding 52).
    for k in ["builtin", "managed"] {
        cust.as_object_mut().unwrap().remove(k);
    }
    let saved = call(&c, "objects.type_save", cust.clone()).await;
    let keys: Vec<&str> =
        saved["fields"].as_array().unwrap().iter().map(|f| f["key"].as_str().unwrap()).collect();
    assert!(keys.contains(&"loyalty") && keys.contains(&"email"));
    let created = call(
        &c,
        "objects.create",
        json!({"type": "customer", "fields": {"name": "Ravi", "loyalty": "gold"}}),
    )
    .await;
    assert_eq!(created["fields"]["loyalty"], "gold");
}

#[tokio::test]
async fn projections_are_read_only_and_idempotent() {
    let (k, c) = engine().await;
    let ws = first_workspace(&k);
    call(&c, "objects.type_save", json!({
        "name": "sequence", "title": "Sequence", "plural": "Sequences", "title_field": "name",
        "managed_by": "outreach", "change_with": "outreach.revise",
        "fields": [{"key": "name", "title": "Name", "kind": "text"}, {"key": "sent", "title": "Sent", "kind": "integer"}],
        "states": {"states": [{"name": "running", "title": "Running"}, {"name": "stopped", "title": "Stopped", "terminal": true}],
                   "transitions": [{"from": "running", "event": "stop", "to": "stopped"}]}
    })).await;
    let sys = k.ctx(Actor::system("outreach"), Some(&ws));
    let p = json!({"type": "sequence", "key": "seq_1", "title": "Follow up Asha", "fields": {"name": "Follow up Asha", "sent": 1}, "state": "running"});
    let first = call(&sys, "objects.project", p.clone()).await;
    assert_eq!(first["changed"], true);
    let id = first["id"].as_str().unwrap().to_string();
    let before = events(&k, &id);
    let again = call(&sys, "objects.project", p.clone()).await;
    assert_eq!(again, json!({"id": id, "changed": false}));
    assert_eq!(events(&k, &id), before, "an identical copy emits nothing");
    let o = call(&c, "objects.get", json!({"id": id})).await;
    assert_eq!(o["version"], 1);
    assert_eq!(call(&c, "objects.history", json!({"id": id})).await.as_array().unwrap().len(), 1);
    // A state is taken as given, but must be declared.
    let jump = call(&sys, "objects.project", json!({"type": "sequence", "key": "seq_1", "title": "Follow up Asha", "fields": {"name": "Follow up Asha", "sent": 3}, "state": "stopped"})).await;
    assert_eq!(jump["changed"], true);
    assert_eq!(call(&c, "objects.get", json!({"id": id})).await["version"], 2);
    let e = fails(
        &sys,
        "objects.project",
        json!({"type": "sequence", "key": "seq_2", "title": "x", "state": "flying"}),
    )
    .await;
    assert_eq!(e.code, Code::InvalidInput);
    call(&sys, "objects.project", json!({"type": "sequence", "key": "seq_2", "title": "Second", "fields": {"sent": 2}, "state": "running"})).await;

    for who in [c.clone(), agent(&k, "agt_1")] {
        let e = fails(&who, "objects.update", json!({"id": id, "fields": {"sent": 9}})).await;
        assert_eq!(e.code, Code::NotAllowedNow);
        assert!(e.recovery.unwrap().contains("outreach.revise"));
        assert_eq!(
            fails(&who, "objects.move", json!({"id": id, "event": "stop"})).await.code,
            Code::NotAllowedNow
        );
        assert_eq!(fails(&who, "objects.archive", json!({"id": id})).await.code, Code::NotAllowedNow);
        assert_eq!(
            fails(&who, "objects.create", json!({"type": "sequence", "fields": {"name": "x"}})).await.code,
            Code::NotAllowedNow
        );
        assert_eq!(fails(&who, "objects.project", p.clone()).await.code, Code::Denied);
    }
    let groups = call(&c, "objects.query", json!({"type": "sequence", "group_by": [{"field": "state"}], "measures": [{"fn": "count", "as": "n"}, {"fn": "sum", "field": "sent", "as": "sent"}]})).await;
    assert_eq!(groups["total"], 2);
    let g = groups["groups"].as_array().unwrap();
    assert_eq!(g.len(), 2);
    assert_eq!(g[0]["key"]["state"], "running");
    assert_eq!(g[0]["measures"]["sent"], 2);
    assert_eq!(g[1]["measures"]["sent"], 3);
    // Consent records belong to the outreach module.
    let e = fails(
        &c,
        "objects.create",
        json!({"type": "consent", "fields": {"subject": "a@b.c", "scope": "x", "decision": "granted"}}),
    )
    .await;
    assert!(e.recovery.unwrap().contains("consent.record"));
}
