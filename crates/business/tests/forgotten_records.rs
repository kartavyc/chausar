use chausar_business::Business;
use chausar_kernel::{Code, Ctx, Error, testkit};
use serde_json::{Value, json};

async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

async fn refused(c: &Ctx, op: &str, input: Value, code: Code) -> Error {
    let e = c.call(op, input).await.expect_err(op);
    assert_eq!(e.code, code, "{op}: {e:?}");
    e
}

async fn customer(c: &Ctx, name: &str) -> Value {
    call(c, "objects.create", json!({"type":"customer","fields":{"name":name}})).await
}

async fn issue(c: &Ctx, customer: &Value) -> Value {
    let draft = call(
        c,
        "money.invoice_create",
        json!({"customer":customer,"lines":[{"description":"Workshop hire","unit_minor":2500}]}),
    )
    .await;
    call(c, "money.invoice_issue", json!({"id":draft["id"]})).await
}

#[tokio::test]
async fn forgotten_buyer_cannot_be_merged_or_used_to_revive_regular_billing() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let owner = testkit::owner(&k);
    let buyer = customer(&owner, "Lark Toolworks").await;
    let active = customer(&owner, "Pine Joinery").await;
    let duplicate = customer(&owner, "Pine Joinery Annex").await;
    let buyer_id = &buyer["id"];
    let active_id = &active["id"];
    let invoice = issue(&owner, buyer_id).await;
    let invoice_id = &invoice["id"];
    let plan = call(
        &owner,
        "money.recurring_save",
        json!({
            "customer":buyer_id, "title":"Monthly workshop hire", "starts_on":"2026-01-10",
            "every":"month", "lines":[{"description":"Workshop hire","unit_minor":2500}]
        }),
    )
    .await;
    call(&owner, "privacy.forget", json!({"subject":buyer_id})).await;

    let issued = call(&owner, "objects.get", json!({"id":invoice_id})).await;
    assert_eq!(issued["fields"]["customer"], *buyer_id);
    assert_eq!(issued["fields"]["number"], invoice["fields"]["number"]);
    let printed = call(&owner, "money.render", json!({"id":invoice_id})).await;
    assert!(printed["html"].as_str().unwrap().contains("Lark Toolworks"));

    for input in [
        json!({"into":active_id,"from":[duplicate["id"],buyer_id]}),
        json!({"into":buyer_id,"from":[active_id]}),
    ] {
        let e = refused(&owner, "objects.merge", input, Code::NotFound).await;
        assert!(!format!("{e:?}").contains("Lark Toolworks"), "{e:?}");
    }
    assert_eq!(call(&owner, "objects.get", json!({"id":duplicate["id"]})).await, duplicate);
    assert_eq!(call(&owner, "objects.get", json!({"id":active_id})).await, active);
    assert_eq!(call(&owner, "objects.get", json!({"id":invoice_id})).await, issued);
    assert_eq!(call(&owner, "money.render", json!({"id":invoice_id})).await, printed);

    k.clock().advance(31 * chausar_kernel::DAY);
    assert_eq!(call(&owner, "money.recurring_run", json!({})).await["invoices"], json!([]));
    let drafts = json!({"type":"invoice","where":[{"field":"plan","op":"eq","value":plan["id"]}]});
    assert_eq!(call(&owner, "objects.query", drafts).await["total"], 0);
    k.shutdown().await;
}

#[tokio::test]
async fn forgotten_records_are_hidden_from_generic_reads_and_cannot_be_referenced() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let owner = testkit::owner(&k);
    let buyer = customer(&owner, "Ash Studios").await;
    let id = &buyer["id"];
    let invoice = issue(&owner, id).await;
    call(&owner, "privacy.forget", json!({"subject":id})).await;

    for (op, input) in [
        ("objects.get", json!({"id":id,"links":true,"lineage":true})),
        ("objects.related", json!({"id":id})),
        ("objects.history", json!({"id":id})),
        ("objects.whose", json!({"id":id})),
        ("objects.archive", json!({"id":id})),
        ("objects.restore", json!({"id":id})),
        ("objects.move", json!({"id":id,"event":"pause"})),
        ("objects.update", json!({"id":id,"fields":{"name":"Restored"}})),
        ("objects.customer_edit", json!({"id":id,"version":buyer["version"],"fields":{"name":"Restored"}})),
        ("objects.act", json!({"id":id,"action":"restore"})),
        ("objects.erase_fields", json!({"ids":[id],"fields":["region"]})),
        ("objects.unmerge", json!({"id":id})),
        ("watches.save", json!({"kind":"record","subject":"Check this buyer","target":id})),
    ] {
        let e = refused(&owner, op, input, Code::NotFound).await;
        assert!(!format!("{e:?}").contains("Ash Studios"), "{op}: {e:?}");
    }
    let q = json!({"type":"customer","include_archived":true});
    assert_eq!(call(&owner, "objects.query", q.clone()).await["total"], 0);
    assert_eq!(call(&owner, "objects.export", q).await["rows"], 0);
    let joined = json!({
        "type":"invoice","where":[{"field":"customer.title","op":"eq","value":"Ash Studios"}]
    });
    assert_eq!(call(&owner, "objects.query", joined).await["total"], 0);
    let related = call(&owner, "objects.related", json!({"id":invoice["id"]})).await;
    assert!(related.as_array().unwrap().iter().all(|link| link["id"] != *id), "{related}");

    let opportunity =
        call(&owner, "objects.create", json!({"type":"opportunity","fields":{"title":"A lead"}})).await;
    let opportunity_id = &opportunity["id"];
    for (op, input) in [
        ("objects.update", json!({"id":opportunity_id,"fields":{"customer":id}})),
        ("objects.create", json!({"type":"opportunity","fields":{"title":"Another lead","customer":id}})),
    ] {
        refused(&owner, op, input, Code::InvalidInput).await;
    }
    for op in ["objects.link", "objects.unlink"] {
        for (from, to) in [(id, opportunity_id), (opportunity_id, id)] {
            refused(&owner, op, json!({"from":from,"rel":"notes_for","to":to}), Code::NotFound).await;
        }
    }
    refused(
        &owner,
        "objects.create",
        json!({"type":"opportunity","fields":{"title":"Another lead"},"links":[{"rel":"notes_for","to":id}]}),
        Code::NotFound,
    )
    .await;
    assert_eq!(call(&owner, "objects.get", json!({"id":opportunity_id})).await, opportunity);
    assert_eq!(call(&owner, "objects.query", json!({"type":"opportunity"})).await["total"], 1);
    k.shutdown().await;
}

#[tokio::test]
async fn an_old_merge_cannot_be_undone_after_the_kept_buyer_is_forgotten() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let owner = testkit::owner(&k);
    let buyer = customer(&owner, "Birch Foundry").await;
    let duplicate = customer(&owner, "QF Works").await;
    let buyer_id = &buyer["id"];
    let duplicate_id = &duplicate["id"];
    let invoice = issue(&owner, duplicate_id).await;
    call(&owner, "objects.merge", json!({"into":buyer_id,"from":[duplicate_id]})).await;
    call(&owner, "privacy.forget", json!({"subject":buyer_id})).await;
    let before = call(&owner, "objects.get", json!({"id":duplicate_id})).await;
    assert_eq!(before["merged_into"], *buyer_id);
    let e = refused(&owner, "objects.unmerge", json!({"id":duplicate_id}), Code::NotFound).await;
    assert!(!format!("{e:?}").contains("Birch Foundry"), "{e:?}");
    assert_eq!(call(&owner, "objects.get", json!({"id":duplicate_id})).await, before);
    let issued = call(&owner, "objects.get", json!({"id":invoice["id"]})).await;
    assert_eq!(issued["fields"]["customer"], *buyer_id);
    k.shutdown().await;
}
