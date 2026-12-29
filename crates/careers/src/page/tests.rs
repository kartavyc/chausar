use super::*;
use chausar_kernel::testkit;
use serde_json::Value;

async fn claim(c: &Ctx, candidate: &Value, words: &str) {
    let statement = c
        .call(
            "careers.statement_add",
            json!({
                "candidate_id": candidate, "text": words, "kind": "chat"
            }),
        )
        .await
        .unwrap();
    c.call(
        "careers.evidence_add",
        json!({
            "candidate_id": candidate, "kind": "achievement", "text": words,
            "quote": words, "statement_id": statement["id"]
        }),
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn only_the_current_candidate_page_card_can_commit_its_approval() {
    let k = testkit::kernel(vec![Box::new(crate::Careers { timers: false, ..Default::default() })]).await;
    let c = testkit::owner(&k);
    let candidate = c
        .call(
            "careers.candidate_create",
            json!({
                "name": "Noor Test", "email": "noor@example.invalid", "is_test": true
            }),
        )
        .await
        .unwrap()["id"]
        .clone();
    let who = candidate.as_str().unwrap();
    let ws = c.workspace().unwrap();
    c.write(|tx| {
        tx.execute("UPDATE careers_candidates SET operator='desk' WHERE id=?", [who])?;
        stages::opted_in(tx, ws, who, tx.now)
    })
    .unwrap();
    let link = c.call("careers.page_link", json!({"candidate_id": candidate})).await.unwrap();
    let token = link["url"].as_str().unwrap().rsplit('/').next().unwrap();
    let read = || {
        c.read(|db| {
            Ok(items(db, who, k.now())?.into_iter().find(|item| item.title == "Is this right?").unwrap())
        })
        .unwrap()
    };
    let confirm = |item: PageItem| {
        tap(
            State(k.clone()),
            Path(token.into()),
            HeaderMap::new(),
            Form(Tap { item: item.id, version: item.version, action: "option_0".into(), words: None }),
        )
    };

    claim(&c, &candidate, "I ran the stockroom.").await;
    c.call("careers.profile_card", json!({"id": candidate})).await.unwrap();
    let stale = read();
    k.clock().advance(1);
    claim(&c, &candidate, "I also trained the stockroom team.").await;
    let current = c.call("careers.profile_card", json!({"id": candidate})).await.unwrap();
    let before = k.db().last_seq().unwrap();
    assert_eq!(confirm(stale).await.status(), StatusCode::CONFLICT);
    assert_eq!(confirm(read()).await.status(), StatusCode::SEE_OTHER);

    let approved: Vec<_> = k
        .db()
        .events_after(before, 100)
        .unwrap()
        .into_iter()
        .filter(|e| e.topic == "careers_reviews")
        .collect();
    assert_eq!(approved.len(), 1);
    assert_eq!(approved[0].kind, "profile");
    assert_eq!(approved[0].entity_id, who);
    assert_eq!(approved[0].data, json!({"id": current["id"], "version": current["id"]}));
    k.shutdown().await;
}
