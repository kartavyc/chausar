//! A total a module keeps is written by that module alone, and evidence can be left out only by the
//! owner. Neither can be undone by changing the type without the owner.
use chausar_business::Business;
use chausar_kernel::testkit::{self, agent, owner};
use chausar_kernel::{Actor, Code, Ctx};
use serde_json::{Value, json};

async fn ok(c: &Ctx, op: &str, v: Value) -> Value {
    c.call(op, v).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}
async fn code(c: &Ctx, op: &str, v: Value) -> Code {
    c.call(op, v).await.expect_err(op).code
}
fn kind(written_by: Option<&str>, version: Option<u64>) -> Value {
    json!({"name": "receipt", "title": "Receipt", "plural": "Receipts", "title_field": "name", "version": version,
    "fields": [
        {"key": "name", "title": "Name", "kind": "text"},
        {"key": "paid", "title": "Paid so far", "kind": "integer", "written_by": written_by},
        {"key": "reference", "title": "Bank reference", "kind": "text", "required_unless_owner": true}
    ]})
}

#[tokio::test]
async fn totals_and_evidence_are_written_by_the_right_hands() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let (me, bot) = (owner(&k), agent(&k, "agt_x"));
    let market = k.ctx(Actor::system("market"), Some(&testkit::first_workspace(&k)));
    let t = ok(&me, "objects.type_save", kind(Some("system:market"), None)).await;

    // Evidence: agents must give it, the owner may record on their own word.
    assert_eq!(
        code(&bot, "objects.create", json!({"type": "receipt", "fields": {"name": "A"}})).await,
        Code::InvalidInput
    );
    assert_eq!(
        code(&bot, "objects.create", json!({"type": "receipt", "fields": {"name": "A", "reference": " "}}))
            .await,
        Code::InvalidInput
    );
    let r = ok(
        &bot,
        "objects.create",
        json!({"type": "receipt", "fields": {"name": "A", "reference": "UTR123"}}),
    )
    .await;
    ok(&me, "objects.create", json!({"type": "receipt", "fields": {"name": "B"}})).await;
    assert_eq!(
        code(&bot, "objects.update", json!({"id": r["id"], "fields": {"reference": ""}})).await,
        Code::InvalidInput
    );
    ok(&bot, "objects.update", json!({"id": r["id"], "fields": {"name": "A2"}})).await;

    // The total: nobody but the module, the owner included.
    for c in [&bot, &me] {
        assert_eq!(
            code(c, "objects.update", json!({"id": r["id"], "fields": {"paid": 9_999_999}})).await,
            Code::Denied
        );
        assert_eq!(
            code(
                c,
                "objects.create",
                json!({"type": "receipt", "fields": {"name": "C", "reference": "x", "paid": 1}})
            )
            .await,
            Code::Denied
        );
    }
    ok(&market, "objects.update", json!({"id": r["id"], "fields": {"paid": 500}})).await;

    // Importing is writing too, and nothing of a refused import is kept.
    let before = ok(&me, "objects.query", json!({"type": "receipt"})).await["total"].clone();
    let e = code(
        &bot,
        "objects.import",
        json!({"type": "receipt", "csv": "Name,Bank reference,Paid so far\nD,UTR9,5\n"}),
    )
    .await;
    assert_eq!(e, Code::Denied);
    let e = code(&bot, "objects.import", json!({"type": "receipt", "csv": "Name\nE\n"})).await;
    assert_eq!(e, Code::InvalidInput);
    assert_eq!(ok(&me, "objects.query", json!({"type": "receipt"})).await["total"], before);

    // Taking the guard off is the owner's decision.
    let e = bot.call("objects.type_save", kind(None, t["version"].as_u64())).await.expect_err("unguard");
    assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");
}

#[tokio::test]
async fn hiding_protected_fields_and_defaulting_managed_totals_both_require_review() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let (me, bot) = (owner(&k), agent(&k, "agt_x"));
    let saved = ok(&me, "objects.type_save", kind(Some("system:market"), None)).await;
    let proposal = || kind(Some("system:market"), saved["version"].as_u64());
    let mut omitted = proposal();
    omitted["fields"].as_array_mut().unwrap().pop();
    let mut hidden = proposal();
    hidden["fields"][2]["removed"] = json!(true);
    let mut defaulted = proposal();
    defaulted["fields"][1]["default"] = json!(500);
    for change in [omitted.clone(), hidden, defaulted] {
        assert_eq!(code(&bot, "objects.type_save", change).await, Code::ApprovalRequired);
    }
    let without_bank = json!({"type":"receipt","fields":{"name":"A"}});
    assert_eq!(code(&bot, "objects.create", without_bank.clone()).await, Code::InvalidInput);
    ok(&me, "objects.type_save", omitted).await;
    ok(&bot, "objects.create", without_bank).await;
}

#[tokio::test]
async fn clearing_a_managed_total_is_still_a_write() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let (me, bot) = (owner(&k), agent(&k, "agt_x"));
    let market = k.ctx(Actor::system("market"), Some(&testkit::first_workspace(&k)));
    ok(&me, "objects.type_save", kind(Some("system:market"), None)).await;
    let row = ok(
        &market,
        "objects.create",
        json!({"type":"receipt","fields":{"name":"A","reference":"R","paid":500}}),
    )
    .await;
    let clear = json!({"id":row["id"],"fields":{"paid":null}});
    for c in [&bot, &me] {
        assert_eq!(code(c, "objects.update", clear.clone()).await, Code::Denied);
    }
    let saved = ok(&me, "objects.get", json!({"id":row["id"]})).await;
    assert_eq!(saved["fields"]["paid"], 500);
    ok(&market, "objects.update", clear).await;
}

#[tokio::test]
async fn changing_which_module_controls_a_custom_type_requires_review() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let (me, bot) = (owner(&k), agent(&k, "agt_x"));
    let mut owned = kind(None, None);
    owned["managed_by"] = json!("market");
    let saved = ok(&me, "objects.type_save", owned).await;
    let free = kind(None, saved["version"].as_u64());
    assert_eq!(code(&bot, "objects.type_save", free).await, Code::ApprovalRequired);
    let create = json!({"type":"receipt","fields":{"name":"A","reference":"R"}});
    assert_eq!(code(&bot, "objects.create", create).await, Code::NotAllowedNow);
}
