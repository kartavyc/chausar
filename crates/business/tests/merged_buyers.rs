use chausar_business::Business;
use chausar_kernel::{Code, Ctx, testkit};
use serde_json::{Value, json};

const OLD_NAME: &str = "Fern Calibration, Canal Road branch";
const NEW_NAME: &str = "Fern Calibration Services";

async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

async fn invoice(c: &Ctx, buyer: &Value, amount: i64) -> Value {
    let draft = call(c, "money.invoice_create", json!({
        "customer":buyer,"lines":[{"description":"Instrument calibration and bench test","unit_minor":amount}]
    })).await;
    call(c, "money.invoice_issue", json!({"id":draft["id"]})).await
}

#[tokio::test]
async fn ordinary_record_reads_hide_a_merged_buyer_and_owner_can_undo_the_merge() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let owner = testkit::owner(&k);
    let agent = testkit::agent(&k, "agt_receivables");
    let old = call(&owner, "objects.create", json!({"type":"customer","fields":{
        "name":OLD_NAME,"email":"canal@fern-calibration.example","notes":"Service intake moved to the main workshop"
    }})).await;
    let main = call(&owner, "objects.create", json!({"type":"customer","fields":{"name":NEW_NAME}})).await;
    let service = call(
        &owner,
        "objects.create",
        json!({"type":"project","fields":{
            "name":"Annual instrument calibration","customer":old["id"]
        }}),
    )
    .await;
    call(&owner, "objects.merge", json!({"into":main["id"],"from":[old["id"]]})).await;

    let id = &old["id"];
    for (op, input) in [
        ("objects.get", json!({"id":id,"links":true,"lineage":true})),
        ("objects.history", json!({"id":id})),
        ("objects.related", json!({"id":id})),
        ("objects.whose", json!({"id":id})),
        ("privacy.forget_preview", json!({"subject":id})),
        ("privacy.forget_preview", json!({"subject":"canal@fern-calibration.example"})),
    ] {
        let e = agent.call(op, input).await.unwrap_err();
        assert_eq!(e.code, Code::NotFound, "{op}: {e:?}");
        assert!(!format!("{e:?}").contains(OLD_NAME));
    }
    let (_, facts) = agent.facts("objects.get", &json!({"id":id})).await.unwrap();
    assert!(!facts.summary.unwrap().contains(OLD_NAME));
    let search = json!({"type":"customer","search":"Canal Road","include_archived":true});
    assert_eq!(call(&agent, "objects.query", search.clone()).await["total"], 0);
    assert_eq!(call(&agent, "objects.export", search).await["rows"], 0);
    let project = call(&agent, "objects.get", json!({"id":service["id"],"links":true})).await;
    assert_eq!(project["fields"]["customer"], main["id"]);
    assert_eq!(project["links"][0]["id"], main["id"]);
    assert_eq!(call(&owner, "objects.get", json!({"id":id})).await["merged_into"], main["id"]);
    let history = call(&owner, "objects.history", json!({"id":id})).await;
    assert!(history.as_array().unwrap().iter().any(|e| e["kind"] == "merged"));

    call(&owner, "objects.unmerge", json!({"id":id})).await;
    assert_eq!(call(&agent, "objects.get", json!({"id":id})).await["title"], OLD_NAME);
    assert_eq!(call(&agent, "objects.get", json!({"id":service["id"]})).await["fields"]["customer"], *id);
    k.shutdown().await;
}

#[tokio::test]
async fn legacy_invoice_references_keep_accounting_but_do_not_name_a_merged_buyer() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let owner = testkit::owner(&k);
    let agent = testkit::agent(&k, "agt_receivables");
    let old = call(
        &owner,
        "objects.create",
        json!({"type":"customer","fields":{
            "name":OLD_NAME,"address":"18 Sample Canal Road","city":"Pune"
        }}),
    )
    .await;
    let main = call(&owner, "objects.create", json!({"type":"customer","fields":{"name":NEW_NAME}})).await;
    let historical = invoice(&owner, &old["id"], 25000).await;
    let current = invoice(&owner, &main["id"], 10000).await;
    let expense = call(
        &owner,
        "money.expense_record",
        json!({
            "about":old["id"],"description":"Calibration jig hire","amount_minor":5600
        }),
    )
    .await;
    let period = json!({"from":"2026-01-01","to":"2026-01-31"});
    let before = call(&owner, "money.summary", period.clone()).await;
    call(&owner, "objects.merge", json!({"into":main["id"],"from":[old["id"]]})).await;

    // Simulate older documents left pointing at the inactive ID, including a retained link row.
    // The merge and the invoice's stored buyer at issue are both real.
    owner
        .write(|tx| {
            let old = old["id"].as_str().unwrap();
            for (record, field) in [(&historical, "customer"), (&expense, "about")] {
                tx.execute(
                    "UPDATE objects SET fields=json_set(fields, ?1, ?2) WHERE id=?3",
                    chausar_kernel::rusqlite::params![
                        format!("$.{field}"),
                        old,
                        record["id"].as_str().unwrap()
                    ],
                )?;
            }
            tx.execute(
                "UPDATE object_links SET to_id=?1 WHERE from_id=?2 AND rel='customer'",
                chausar_kernel::rusqlite::params![old, historical["id"].as_str().unwrap()],
            )?;
            Ok(())
        })
        .unwrap();
    let joined = call(
        &agent,
        "objects.query",
        json!({
            "type":"invoice","where":[{"field":"customer.title","op":"eq","value":OLD_NAME}]
        }),
    )
    .await;
    assert_eq!(joined["total"], 0);
    let links = call(&agent, "objects.related", json!({"id":historical["id"]})).await;
    assert!(links.as_array().unwrap().iter().all(|l| l["id"] != old["id"]));

    for who in [&owner, &agent] {
        let report = call(who, "money.receivables", json!({"as_of":"2026-02-01"})).await;
        assert_eq!(report["total"]["INR"]["minor"], 35000);
        let rows = report["invoices"].as_array().unwrap();
        let replaced = rows.iter().find(|r| r["invoice"] == historical["id"]).unwrap();
        assert!(replaced["customer"].is_null());
        assert_eq!(replaced["minor"], 25000);
        let active = rows.iter().find(|r| r["invoice"] == current["id"]).unwrap();
        assert_eq!(active["customer"], main["id"]);
        let profit = call(who, "money.profit_by_customer", period.clone()).await;
        let serialized = profit.to_string();
        assert!(!serialized.contains(OLD_NAME) && !serialized.contains(old["id"].as_str().unwrap()));
        let rows = profit.as_array().unwrap();
        let replaced = rows.iter().find(|r| r["id"] == "").unwrap();
        assert_eq!(replaced["earned"]["ids"], json!([historical["id"]]));
        assert_eq!(replaced["earned"]["minor"], 25000);
        assert_eq!(replaced["costs"]["ids"], json!([expense["id"]]));
        assert_eq!(replaced["costs"]["minor"], 5600);
        assert_eq!(replaced["profit"], 19400);
        assert!(rows.iter().any(|r| r["id"] == main["id"] && r["title"] == NEW_NAME));
        assert_eq!(call(who, "money.summary", period.clone()).await, before);
        let economics = call(who, "money.customer_economics", period.clone()).await;
        assert_eq!(economics["won"], json!({"n":2,"ids":[main["id"]]}));
    }
    let doc = call(&owner, "money.render", json!({"id":historical["id"]})).await;
    assert!(doc["html"].as_str().unwrap().contains(OLD_NAME));
    let history = call(&owner, "objects.history", json!({"id":historical["id"]})).await;
    assert!(history.as_array().unwrap().iter().any(|e| e["kind"] == "created"));
    k.shutdown().await;
}
