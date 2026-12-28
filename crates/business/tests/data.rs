use chausar_business::Business;
use chausar_kernel::testkit::{self, owner};
use chausar_kernel::{Actor, Code, Ctx};
use serde_json::{Value, json};

async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

#[tokio::test]
async fn csv_import_preview_then_import_then_export() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let c = owner(&k);
    let csv = "Name,Email,City,Shoe size\nAsha Rao,asha@example.test,Pune,6\nBad Row,not-an-email,Goa,7\n,missing@example.test,,\nRavi,=HYPERLINK(\"x\"),Delhi,9\n";
    let pv = call(&c, "objects.import", json!({"type": "customer", "csv": csv, "preview": true})).await;
    assert_eq!(pv["mapping"]["Email"], "email");
    assert_eq!(pv["unmapped"], json!(["Shoe size"]));
    assert_eq!(pv["created"], json!([]));
    assert_eq!(pv["problems"].as_array().unwrap().len(), 3);
    assert_eq!(
        call(&c, "objects.query", json!({"type": "customer"})).await["total"],
        0,
        "preview saves nothing"
    );
    let im = call(&c, "objects.import", json!({"type": "customer", "csv": csv})).await;
    assert_eq!(im["created"].as_array().unwrap().len(), 1);
    assert_eq!(im["problems"][0]["row"], 3);
    // A formula typed into a text field is exported harmless.
    call(&c, "objects.create", json!({"type": "customer", "fields": {"name": "=1+1", "city": "Pune"}})).await;
    let ex =
        call(&c, "objects.export", json!({"type": "customer", "sort": [{"field": "title", "dir": "asc"}]}))
            .await;
    let text = ex["csv"].as_str().unwrap();
    assert_eq!(ex["rows"], 2);
    assert!(text.contains("'=1+1"), "{text}");
    assert!(text.contains("asha@example.test"));
    assert_eq!(ex["filename"], "customers.csv");
}

/// Money that goes out stays money that goes out, and a cell that is not certainly an amount is a problem
/// with its row, never a number somebody has to find later.
#[tokio::test]
async fn amounts_in_a_file_keep_their_sign_or_are_refused() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let c = owner(&k);
    call(
        &c,
        "objects.type_save",
        json!({"name": "bank_row", "title": "Bank row", "plural": "Bank rows", "fields": [
            {"key": "what", "title": "What", "kind": "text"},
            {"key": "amount", "title": "Amount", "kind": "money"},
        ], "title_field": "what"}),
    )
    .await;
    let csv = "What,Amount\nfee,(500)\nrefund,\u{2212}500\nsale,\"1,00,000.50\"\npostage,Rs. 50\nbank,500 DR\nrange,12 to 15\nforeign,\"12,50\"\n";
    let r = call(&c, "objects.import", json!({"type": "bank_row", "csv": csv})).await;
    let rows = call(&c, "objects.query", json!({"type": "bank_row"})).await;
    let mut got: Vec<(String, i64)> = rows["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| {
            (o["fields"]["what"].as_str().unwrap().into(), o["fields"]["amount"]["minor"].as_i64().unwrap())
        })
        .collect();
    got.sort();
    let want = [("fee", -50_000), ("postage", 5_000), ("refund", -50_000), ("sale", 10_000_050)];
    assert_eq!(got, want.map(|(a, b)| (a.to_string(), b)));
    assert_eq!(r["problems"].as_array().unwrap().len(), 3, "{r}");
}

#[tokio::test]
async fn privacy_export_and_forget_keep_only_what_the_law_needs() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let c = owner(&k);
    let a = call(&c, "objects.create", json!({"type": "customer", "fields": {"name": "Asha Rao", "email": "asha@example.test", "city": "Pune", "tax_id": "29ZZZZZ9999Z1Z4"}})).await;
    let b = call(
        &c,
        "objects.create",
        json!({"type": "customer", "fields": {"name": "Bina", "phone": "+91 99999 11111"}}),
    )
    .await;
    let aid = a["id"].as_str().unwrap();
    call(&c, "objects.update", json!({"id": aid, "fields": {"city": "Mumbai"}})).await;
    let note = call(
        &c,
        "objects.create",
        json!({"type": "note", "fields": {"title": "Asha likes calls", "about": [aid]}}),
    )
    .await;
    let inv = call(
        &c,
        "money.invoice_create",
        json!({"customer": aid, "lines": [{"description": "Work", "unit_minor": 1000}]}),
    )
    .await;
    let ex = call(&c, "privacy.export", json!({"subject": "ASHA@example.test"})).await;
    assert_eq!(ex["records"][0]["record"]["id"], aid);
    assert_eq!(ex["records"][0]["history"].as_array().unwrap().len(), 2);
    let rel: Vec<&str> =
        ex["related"].as_array().unwrap().iter().map(|r| r["record"]["id"].as_str().unwrap()).collect();
    assert!(rel.contains(&note["id"].as_str().unwrap()) && rel.contains(&inv["id"].as_str().unwrap()));

    let contact = call(
        &c,
        "objects.create",
        json!({"type": "person", "fields": {"name": "Asha Rao", "email": "asha@example.test"}}),
    )
    .await;
    let workspace = call(&c, "workspaces.create", json!({"name": "Second shop", "kind": "business"})).await;
    let other = k.ctx(Actor::Owner, workspace["id"].as_str());
    let other_contact = call(
        &other,
        "objects.create",
        json!({"type": "person", "fields": {"name": "Asha Rao", "email": "asha@example.test"}}),
    )
    .await;

    // Only an issued invoice needs the buyer kept; a draft would simply go.
    let issued = call(&c, "money.invoice_issue", json!({"id": inv["id"]})).await;
    let f = call(&c, "privacy.forget", json!({"subject": "asha@example.test"})).await;
    assert!(f["kept"][0]["what"].as_str().unwrap().contains("issued"), "{f}");
    assert_eq!(c.call("objects.get", json!({"id": aid})).await.unwrap_err().code, Code::NotFound);
    let (stored, history): (String, String) = c
        .read(|db| {
            Ok(db.query_row(
                "SELECT o.fields, (SELECT json_group_array(kind) FROM object_changes h
                                   WHERE h.workspace_id=o.workspace_id AND h.object_id=o.id)
                 FROM objects o WHERE o.workspace_id=? AND o.id=?",
                [c.workspace()?, aid],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?)
        })
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&stored).unwrap(),
        json!({"name": "Asha Rao", "tax_id": "29ZZZZZ9999Z1Z4"})
    );
    assert_eq!(serde_json::from_str::<Value>(&history).unwrap(), json!(["forgotten"]));
    let retained = call(&c, "objects.get", json!({"id": inv["id"]})).await;
    assert_eq!(retained["fields"]["customer"], aid);
    assert_eq!(retained["fields"]["number"], issued["fields"]["number"]);
    assert_eq!(c.call("objects.get", json!({"id": contact["id"]})).await.unwrap_err().code, Code::NotFound);
    let unaffected = call(&other, "objects.get", json!({"id": other_contact["id"]})).await;
    assert_eq!(unaffected["fields"], other_contact["fields"]);
    assert_eq!(c.call("objects.history", json!({"id": aid})).await.unwrap_err().code, Code::NotFound);
    assert_eq!(
        call(&c, "objects.query", json!({"type": "customer", "search": "pune", "include_archived": true}))
            .await["total"],
        0
    );
    assert_eq!(c.call("objects.get", json!({"id": note["id"]})).await.unwrap_err().code, Code::NotFound);
    // With no money records, the person is deleted outright.
    let f = call(&c, "privacy.forget", json!({"subject": "+919999911111"})).await;
    assert!(
        f["kept"].as_array().unwrap().iter().all(|k| !k["what"].as_str().unwrap().contains("issued")),
        "{f}"
    );
    assert_eq!(c.call("objects.get", json!({"id": b["id"]})).await.unwrap_err().code, Code::NotFound);
}

#[tokio::test]
async fn money_goal() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let c = owner(&k);
    let cust = call(&c, "objects.create", json!({"type": "customer", "fields": {"name": "Asha"}})).await;
    let opp = call(
        &c,
        "objects.create",
        json!({"type": "opportunity", "fields": {"title": "Website", "customer": cust["id"]}}),
    )
    .await;
    call(&c, "objects.create", json!({"type": "commitment", "fields": {"title": "Send mockups", "due_on": "2026-01-09", "about": opp["id"]}})).await;
    let d = call(
        &c,
        "money.invoice_create",
        json!({"customer": cust["id"], "lines": [{"description": "Work", "unit_minor": 600_000}]}),
    )
    .await;
    call(&c, "money.invoice_issue", json!({"id": d["id"]})).await;
    call(&c, "money.payment_record", json!({"invoice": d["id"], "amount_minor": 250_000})).await;
    let g = call(&c, "money.goal", json!({})).await;
    assert!(g["goal_minor"].is_null());
    let g = call(&c, "money.goal_save", json!({"monthly_minor": 1_000_000})).await;
    assert_eq!(
        (g["paid"]["minor"].as_i64(), g["owed"]["minor"].as_i64(), g["to_go_minor"].as_i64()),
        (Some(250_000), Some(350_000), Some(400_000))
    );
    assert_eq!(g["currency"], "INR");
}
