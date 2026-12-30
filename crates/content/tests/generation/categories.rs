use super::*;

async fn select(c: &Ctx, kinds: &[&str]) {
    let report = spend(c).await;
    call(
        c,
        "content.paid_limit",
        json!({
            "units":report["limit"],"revision":report["revision"],"ask_kinds":kinds,
        }),
    )
    .await;
}

#[tokio::test]
async fn media_review_follows_the_paid_request_even_with_an_allowance_and_ignores_untrusted_hints() {
    let k = open(testkit::temp_home());
    let c = owner(&k);
    let f = serve().await;
    for (connector, provider) in [
        ("gemini", "gemini_images"),
        ("elevenlabs", "elevenlabs"),
        ("fal", "fal"),
        ("replicate", "replicate"),
    ] {
        connect(&k, connector, &f.base(), provider);
    }
    allow_media(&c).await;
    let a = agent(&k, "artist");
    let w = catalog_workflow(&c);
    let image = order("gemini_images", 1);
    let mut forged = image.clone();
    forged["_review"] = json!({"reviewed":true});
    forged["media_review"] = json!({"kind":"voice"});
    let speech = json!({"kind":"voice","provider":"elevenlabs","voice":"fixture","prompt":"Hello","confirm_cost":true});
    select(&c, &["image", "video"]).await;
    let pic = import(&c, "garden.jpg", &photo(90, 80, 1), json!({})).await["asset"]["id"].clone();
    let video = json!({"kind":"video","provider":"fal","prompt":"Wind","refs":[pic],"confirm_cost":true});
    for caller in [&a, &w] {
        assert_eq!(
            caller.call("content.generate", forged.clone()).await.unwrap_err().code,
            Code::InvalidInput
        );
        asked(caller, image.clone(), "content.generate").await;
        asked(caller, video.clone(), "content.generate").await;
    }
    assert_eq!(
        k.db()
            .read(|db| Ok(db.query_row("SELECT COUNT(*) FROM policy_uses", [], |r| r.get::<_, i64>(0))?))
            .unwrap(),
        0
    );
    assert_eq!(call(&w, "content.generate", speech.clone()).await["generation"]["kind"], "voice");
    select(&c, &["voice", "3d"]).await;
    asked(&a, speech, "content.generate").await;
    let free = json!({"kind":"voice","provider":"system_speech","prompt":"Hello","confirm_cost":true});
    let (_, facts) = a.facts("content.generate", &free).await.unwrap();
    assert!(facts.media_review.is_none() && facts.effect == Some(chausar_kernel::Effect::Write));
    assert_eq!(call(&a, "content.generate_quote", free).await["paid"], false);
    let unknown = json!({"kind":"3d","provider":"replicate","model":"fixture/shape","prompt":"Clay cup","confirm_cost":true});
    let price = call(&w, "content.generate_quote", unknown.clone()).await;
    assert!(price["amount"].is_null() && price["paid"] == true);
    let (_, checked) = w.facts("content.generate", &unknown).await.unwrap();
    assert_eq!(checked.media_review.unwrap().kind, chausar_content::generation::GenKind::ThreeD);
    asked(&w, unknown.clone(), "content.generate").await;
    select(&c, &[]).await;
    asked(&a, unknown, "content.generate").await;
    assert_eq!(call(&a, "content.generate", video).await["generation"]["kind"], "video");
    assert_eq!(spend(&c).await["open_units"], 1);
    assert!(f.hits.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn new_category_stops_queued_automatic_orders_but_keeps_explicit_confirmation_and_uncertain_receipts() {
    let k = open(testkit::temp_home());
    let c = owner(&k);
    let f = serve().await;
    f.hit("missing-id");
    connect(&k, "fal", &f.base(), "fal");
    connect(&k, "gemini", &f.base(), "gemini_images");
    allow_media(&c).await;
    let a = agent(&k, "artist");
    let w = catalog_workflow(&c);
    let queued = call(&a, "content.generate", order("gemini_images", 1)).await;
    select(&c, &["image"]).await;
    let input = order("fal", 1);
    let direct = call(&c, "content.generate", input.clone()).await;
    let agree = asked(&w, order("gemini_images", 1), "content.generate").await;
    chausar_kernel::approval::answer(&c, approval_ask(&agree)).await.unwrap();
    assert_eq!(spend(&c).await["open_units"], 2);
    k.start().await.unwrap();
    assert_eq!(settle(&k, &c, queued["generation"]["id"].as_str().unwrap()).await["state"], "failed");
    let uncertain = settle(&k, &c, direct["generation"]["id"].as_str().unwrap()).await;
    assert_eq!(uncertain["state"], "uncertain");
    testkit::eventually("approved picture", || f.hits("gemini") == 1).await;
    let approved = k.db().read(|db| chausar_kernel::approval::get(db, &agree)).unwrap();
    let id = approved.result.unwrap()["generation"]["id"].as_str().unwrap().to_owned();
    assert_eq!(settle(&k, &c, &id).await["state"], "done");
    select(&c, &["voice"]).await;
    assert_eq!(call(&c, "content.generate", input).await["generation"], uncertain);
    let report = spend(&c).await;
    assert_eq!(report["outstanding"], 1);
    assert_eq!(report["open_units"], 1);
    assert_eq!(report["pending_estimates"], json!([uncertain["quote"]["amount"]]));
    assert_eq!(f.hits("fal"), 1);
    assert_eq!(f.hits("gemini"), 1);
    k.shutdown().await;
}

#[tokio::test]
async fn a_new_denial_wins_when_answering_a_pending_category_request() {
    let k = open(testkit::temp_home());
    let c = owner(&k);
    let f = serve().await;
    connect(&k, "gemini", &f.base(), "gemini_images");
    allow_media(&c).await;
    select(&c, &["image"]).await;
    let id = asked(&agent(&k, "artist"), order("gemini_images", 1), "content.generate").await;
    call(
        &c,
        "permissions.save",
        json!({"policy":{"rule":"deny","title":"No media",
            "scope":{"tools":["content.generate"],"effects":["spend"]}}}),
    )
    .await;
    let error = chausar_kernel::approval::answer(&c, approval_ask(&id)).await.unwrap_err();
    assert_eq!(error.code, Code::Denied);
    assert_eq!(spend(&c).await["outstanding"], 0);
    assert!(f.hits.lock().unwrap().is_empty());
}
