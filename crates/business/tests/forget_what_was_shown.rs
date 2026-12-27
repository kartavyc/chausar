//! Fifth safety review, finding 39 for forgetting a person: the question lists every record and
//! address that goes, and a record recognised as them after the question makes it a different
//! question. Nothing is forgotten on the old yes.
use chausar_business::Business;
use chausar_kernel::approval;
use chausar_kernel::testkit::{self, agent, owner};
use chausar_kernel::{Code, Ctx};
use serde_json::{Value, json};

async fn ok(c: &Ctx, op: &str, v: Value) -> Value {
    c.call(op, v).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_person_found_in_more_records_after_the_question_is_not_forgotten_on_that_yes() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let (me, bot) = (owner(&k), agent(&k, "agt_privacy"));
    let c = ok(
        &me,
        "objects.create",
        json!({"type": "customer", "fields": {"name": "Ishaan Verma", "email": "ishaan@forget.example"}}),
    )
    .await;
    let e = bot.call("privacy.forget", json!({"subject": "ishaan@forget.example"})).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");
    let ask = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
    let words =
        serde_json::to_string(&k.db().read(|db| approval::get(db, &ask)).unwrap().facts.shown).unwrap();
    assert!(
        words.contains("Forgotten for good") && words.contains("Ishaan Verma") && words.contains("Stays"),
        "{words}"
    );
    let screen = testkit::seen(&ask);

    // After the question, a second record about them.
    ok(&me, "objects.create", json!({"type": "customer", "fields": {"name": "I. Verma (old shop)", "email": "ishaan@forget.example"}})).await;
    let e = approval::answer(
        &me,
        approval::Answer {
            id: ask.clone(),
            approve: true,
            note: None,
            remember: None,
            limits: None,
            input: None,
            seen: Some(screen),
        },
    )
    .await
    .unwrap_err();
    assert_eq!(e.code, Code::Conflict, "{e:?}");
    assert!(me.call("objects.get", json!({"id": c["id"]})).await.is_ok(), "nothing was forgotten");
    let now = serde_json::to_string(&k.db().read(|db| approval::get(db, &ask)).unwrap().facts.shown).unwrap();
    assert!(now.contains("old shop"), "{now}");
    k.shutdown().await;
}
