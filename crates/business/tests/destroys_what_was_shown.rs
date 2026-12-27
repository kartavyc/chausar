//! Erasing fields and merging records list every record they touch, and a record that changed or
//! came in after the question makes it a different question: nothing is erased or merged on the
//! old yes (docs/design/what-a-yes-covers.md, rule 9). Offers and refunds show what they record.
use chausar_business::Business;
use chausar_kernel::approval;
use chausar_kernel::testkit::{self, agent, owner};
use chausar_kernel::{Code, Ctx, Kernel};
use serde_json::{Value, json};

async fn ok(c: &Ctx, op: &str, v: Value) -> Value {
    c.call(op, v).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}
async fn ask(k: &Kernel, bot: &Ctx, op: &str, v: Value) -> (String, String, String) {
    let e = bot.call(op, v).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "{op}: {e:?}");
    let id = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
    let words =
        serde_json::to_string(&k.db().read(|db| approval::get(db, &id)).unwrap().facts.shown).unwrap();
    let seen = testkit::seen(&id);
    (id, seen, words)
}
async fn yes(me: &Ctx, id: &str, seen: String) -> chausar_kernel::Result<()> {
    approval::answer(
        me,
        approval::Answer {
            id: id.into(),
            approve: true,
            note: None,
            remember: None,
            limits: None,
            input: None,
            seen: Some(seen),
        },
    )
    .await
    .map(|_| ())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_record_changed_after_the_question_is_not_erased_on_that_yes() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let (me, bot) = (owner(&k), agent(&k, "agt_erase"));
    let a = ok(
        &me,
        "objects.create",
        json!({"type": "customer", "fields": {"name": "Meera Iyer", "phone": "+91 90000 00001"}}),
    )
    .await;
    let (id, seen, words) =
        ask(&k, &bot, "objects.erase_fields", json!({"ids": [a["id"]], "fields": ["phone"]})).await;
    assert!(
        words.contains("Fields emptied for good on")
            && words.contains("Meera Iyer")
            && words.contains("phone"),
        "{words}"
    );
    ok(&me, "objects.update", json!({"id": a["id"], "fields": {"phone": "+91 90000 00002"}})).await;
    assert_eq!(yes(&me, &id, seen).await.unwrap_err().code, Code::Conflict);
    let now = ok(&me, "objects.get", json!({"id": a["id"]})).await;
    assert_eq!(now["fields"]["phone"], "+919000000002", "nothing was erased");
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_record_that_would_move_with_a_merge_after_the_question_stops_it() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let (me, bot) = (owner(&k), agent(&k, "agt_merge"));
    let keep = ok(&me, "objects.create", json!({"type": "customer", "fields": {"name": "Arjun Rao"}})).await;
    let dup = ok(&me, "objects.create", json!({"type": "customer", "fields": {"name": "A. Rao"}})).await;
    let (id, seen, words) =
        ask(&k, &bot, "objects.merge", json!({"into": keep["id"], "from": [dup["id"]]})).await;
    assert!(
        words.contains("Records in the merge") && words.contains("A. Rao") && words.contains("2 items"),
        "{words}"
    );
    // The duplicate is renamed after the question: the owner did not see this one.
    ok(&me, "objects.update", json!({"id": dup["id"], "fields": {"name": "Arjun Rao (Pune)"}})).await;
    assert_eq!(yes(&me, &id, seen).await.unwrap_err().code, Code::Conflict);
    let d = ok(&me, "objects.get", json!({"id": dup["id"]})).await;
    assert!(d["merged_into"].is_null(), "nothing was merged: {d}");
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_transaction_that_erases_holds_to_what_was_agreed() {
    // Past the answer and the run: the erase itself re-reads the records in its own transaction.
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let me = owner(&k);
    let a = ok(
        &me,
        "objects.create",
        json!({"type": "customer", "fields": {"name": "Kavya Nair", "phone": "+91 90000 00003"}}),
    )
    .await;
    let ws = me.workspace().unwrap().to_string();
    let was = k
        .db()
        .read(|db| chausar_business::yes::erased(db, &ws, &[a["id"].as_str().unwrap().to_string()]))
        .unwrap();
    let agreed = chausar_kernel::Facts {
        shown: chausar_kernel::shown::all_of("Fields emptied for good on", &was, None).unwrap(),
        ..Default::default()
    };
    ok(&me, "objects.update", json!({"id": a["id"], "fields": {"phone": "+91 90000 00004"}})).await;
    let now = k
        .db()
        .read(|db| chausar_business::yes::erased(db, &ws, &[a["id"].as_str().unwrap().to_string()]))
        .unwrap();
    let e =
        chausar_kernel::shown::hold_to_all(Some(&agreed), "Fields emptied for good on", &now).unwrap_err();
    assert_eq!(e.code, Code::Conflict);
    assert!(chausar_kernel::shown::hold_to_all(Some(&agreed), "Fields emptied for good on", &was).is_ok());
    k.shutdown().await;
}
