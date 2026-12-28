mod common;

use chausar_kernel::{Code, rusqlite::params};
use serde_json::json;

#[tokio::test]
async fn a_price_sentence_must_match_the_structured_fee() {
    let w = common::world().await;
    let price = json!({"minor": 300050, "currency": "INR"});
    let save = |sentence: &str| json!({"term": "price", "value": price, "sentence": sentence});
    let approved = "सेवा का शुल्क ₹३,०००.५० है।";
    w.ok("careers.terms_set", save(approved)).await;

    for wording in [
        "The service costs ₹2,500.",
        "The service costs ₹3,000.",
        "The service costs $3,000.50.",
        "The service costs ₹3,000.50. Pay two thousand rupees.",
        "सेवा का शुल्क ₹२,५०० है।",
    ] {
        assert_eq!(w.no("careers.terms_set", save(wording)).await.code, Code::InvalidInput, "{wording}");
    }
    assert_eq!(w.one::<i64>("SELECT count(*) FROM careers_terms"), 1);
    assert_eq!(
        w.ok("careers.terms_say", json!({"term": "price"})).await,
        json!({"is_set": true, "text": approved})
    );
}

#[tokio::test]
async fn an_older_conflicting_candidate_price_is_held_for_review() {
    let w = common::world().await;
    let candidate = w
        .ok(
            "careers.candidate_create",
            json!({"name": "Leena Example", "phone": "+447700900093", "is_test": true}),
        )
        .await;
    let id = candidate["id"].as_str().unwrap();
    let price = json!({"minor": 300000, "currency": "INR"});
    let general = "Our help costs 3,000 rupees once.";
    let stale = "The service costs ₹2,500.";
    w.ok("careers.terms_set", json!({"term": "price", "value": price, "sentence": general})).await;
    let ws = w.c.workspace().unwrap();
    w.c.write(|tx| {
        tx.execute(
            "INSERT INTO careers_terms(workspace_id,candidate_id,term,value,sentence,set_by,at)
             VALUES(?1,?2,'price',?3,?4,'owner',?5)",
            params![ws, id, price.to_string(), stale, tx.now],
        )?;
        Ok(())
    })
    .unwrap();

    let say = json!({"term": "price", "candidate_id": id});
    assert_eq!(
        w.ok("careers.terms_say", say.clone()).await,
        json!({"is_set": false, "text": "A team member will explain this to you directly."})
    );
    let rows = w.ok("careers.terms", json!({})).await;
    let stored = rows.as_array().unwrap().iter().find(|r| r["candidate_id"] == id).unwrap();
    assert_eq!(stored["is_set"], false);
    assert_eq!(stored["value"], price);
    assert_eq!(stored["sentence"], stale);

    w.ok("careers.terms_set", say.clone()).await;
    assert_eq!(w.ok("careers.terms_say", say).await, json!({"is_set": true, "text": general}));
}
