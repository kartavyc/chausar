//! Which roles reach a candidate, why, and what their answers change.

mod common;
use chausar_kernel::{Code, DAY};
use common::world;
use serde_json::{Value, json};

#[tokio::test(flavor = "multi_thread")]
async fn ac_014_an_exclusion_holds_everywhere_and_before_any_model() {
    let w = world().await;
    let p = w.ready("Rohan Shah", "+447700900030").await;
    w.prefer(&p.id, "not_this", json!("real estate"), "no real estate please").await;
    w.later(14 * DAY).await;
    let r = w
        .ok("careers.role_add", json!({"company": "Homes Portal", "company_domain": "homesportal.example", "title": "Product Manager", "city": "Bengaluru", "url": "https://homesportal.example/jobs/pm", "posted_on": chausar_careers::time::day(w.now() - DAY, "Asia/Kolkata"), "text": "We are a real estate property portal. Own billing and payments."}))
        .await["role"]["id"]
        .clone();
    w.grades("strong", &p.led);
    let m = w.ok("careers.match", json!({"candidate_id": p.id})).await;
    assert_eq!((m["found"].clone(), m["left_out"]["excluded"].clone()), (json!(0), json!(1)), "{m}");
    assert!(w.o.called("agents.ask").is_empty(), "no model saw it");
    assert_eq!(w.no("careers.shortlist_build", json!({"candidate_id": p.id})).await.code, Code::Missing);
    assert_eq!(
        w.no("careers.role_interested", json!({"candidate_id": p.id, "role_id": r})).await.code,
        Code::Conflict
    );
    assert_eq!(w.ok("careers.shortlist", json!({"candidate_id": p.id})).await, json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_019_recent_layoffs_keep_an_employer_off_for_ninety_days() {
    let w = world().await;
    let p = w.ready("Ila Dutt", "+447700900031").await;
    w.role("Product Manager", "Orbit Labs", "Bengaluru", 2).await;
    w.grades("strong", &p.led);
    w.ok("careers.match", json!({"candidate_id": p.id})).await;
    let s = w.ok("careers.signal_add", json!({"company": "Orbit Labs", "company_domain": "orbitlabs.example", "kind": "layoffs", "summary": "Orbit Labs cut 80 jobs.", "on": "2025-12-06"})).await;
    assert_eq!(s["avoided"], true);
    let e = w.no("careers.shortlist_build", json!({"candidate_id": p.id})).await;
    assert_eq!(e.code, Code::Missing);
    let m = w.ok("careers.match", json!({"candidate_id": p.id})).await;
    assert_eq!(m["found"], 0, "{m}");
    assert_eq!(
        w.as_(&w.agent("r"), "careers.company_allow", json!({"company_id": s["company_id"], "why": "x"}))
            .await
            .unwrap_err()
            .code,
        Code::Denied,
        "only the owner"
    );
    w.ok(
        "careers.company_allow",
        json!({"company_id": s["company_id"], "why": "The team hiring was not affected."}),
    )
    .await;
    w.ok("careers.match", json!({"candidate_id": p.id})).await;
    assert_eq!(
        w.ok("careers.shortlist_build", json!({"candidate_id": p.id})).await["roles"][0]["company"],
        "Orbit Labs"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_020_one_level_either_side_is_fine_and_two_is_not() {
    let w = world().await;
    let p = w.ready("Jai Arora", "+447700900032").await;
    w.prefer(&p.id, "roles", json!(["Product"]), "anything in product").await;
    w.prefer(&p.id, "levels", json!(["senior"]), "I want a senior role").await;
    w.role("Director of Product", "Orbit Labs", "Bengaluru", 1).await;
    w.role("VP of Product", "Kite Works", "Bengaluru", 1).await;
    w.grades("good", &p.led);
    let m = w.ok("careers.match", json!({"candidate_id": p.id})).await;
    let kept: Vec<Value> = w
        .ok("careers.shortlist", json!({"candidate_id": p.id}))
        .await
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["title"].clone())
        .collect();
    assert_eq!(kept, vec![json!("Director of Product")], "{m}");
    assert_eq!(m["left_out"]["level"], 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_023_the_shortlist_has_a_fixed_order() {
    let w = world().await;
    let p = w.ready("Anaya Puri", "+447700900033").await;
    let mut ids = std::collections::BTreeMap::new();
    for (c, days) in
        [("Tapped Co", 9), ("Strong Old", 8), ("Strong New", 2), ("Good Tier", 5), ("Stretch Co", 1)]
    {
        ids.insert(c, w.role("Product Manager", c, "Bengaluru", days).await);
    }
    let led = p.led.clone();
    w.o.answers(move |i| {
        let all = i.to_string();
        let g = if all.contains("Strong") { "strong" } else if all.contains("Stretch Co") || all.contains("Tapped Co") { "stretch" } else { "good" };
        Ok(json!({"grade": g, "summary": "You have run billing.", "gaps": [], "reasons": [{"says": "You managed billing.", "posting_quote": "own billing and payments", "evidence_ids": [led]}]}))
    });
    let tier = w.one::<String>("SELECT company_id FROM careers_roles WHERE url LIKE '%goodtier%'");
    w.ok("careers.employer_watch", json!({"candidate_id": p.id, "company_id": tier, "tier": 1})).await;
    w.ok("careers.role_interested", json!({"candidate_id": p.id, "role_id": ids["Tapped Co"]})).await;
    let m = w.ok("careers.match", json!({"candidate_id": p.id})).await;
    assert_eq!(m["graded"], 5, "{m}");
    let l = w.ok("careers.shortlist_build", json!({"candidate_id": p.id})).await;
    let order: Vec<&str> =
        l["roles"].as_array().unwrap().iter().map(|r| r["company"].as_str().unwrap()).collect();
    assert_eq!(order, ["Tapped Co", "Strong New", "Strong Old", "Good Tier", "Stretch Co"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_026_no_means_no_teaches_and_can_be_undone() {
    let w = world().await;
    let p = w.ready("Mihir Lal", "+447700900034").await;
    let r = w.role("Product Manager", "Orbit Labs", "Bengaluru", 2).await;
    w.grades("strong", &p.led);
    w.ok("careers.match", json!({"candidate_id": p.id})).await;
    let l = w.ok("careers.shortlist_build", json!({"candidate_id": p.id})).await["roles"][0].clone();
    w.ok("careers.shortlist_answer", json!({"opportunity_id": l["id"], "answer": "decline", "reason": "wrong_level", "words": "Not interested, wrong level"})).await;
    for _ in 0..3 {
        w.later(DAY).await;
        w.ok("careers.match", json!({"candidate_id": p.id})).await;
    }
    // The same job again at the same address, and the same job found elsewhere.
    w.ok("careers.role_add", json!({"company": "Orbit Labs", "company_domain": "orbitlabs.example", "title": "Product Manager", "city": "Bengaluru", "url": "https://copy.example/1", "posted_on": "2026-01-04", "text": "Own billing and payments."})).await;
    // A new role of the level they said was wrong, at another employer.
    w.role("Product Manager", "Kite Works", "Bengaluru", 0).await;
    let m = w.ok("careers.match", json!({"candidate_id": p.id})).await;
    assert_eq!(m["left_out"]["declined_copy"], 1, "{m}");
    assert_eq!(w.one::<i64>("SELECT count(*) FROM careers_opportunities WHERE company='Orbit Labs'"), 1);
    assert_eq!(w.ok("careers.opportunity", json!({"id": l["id"]})).await["state"], "declined");
    let order = w.ok("careers.shortlist", json!({"candidate_id": p.id, "all": true})).await;
    let kite = order.as_array().unwrap().iter().find(|o| o["company"] == "Kite Works").unwrap();
    assert!(kite["state"] != "shown", "{kite}");
    // A second requisition at the employer can have the very same words.
    let other = w
        .ok(
            "careers.role_add",
            json!({
                "company":"Orbit Labs", "company_domain":"orbitlabs.example", "title":"Product Manager",
                "city":"Bengaluru", "url":"https://orbitlabs.example/jobs/another",
                "posted_on":"2026-01-04", "text":"Own billing and payments."
            }),
        )
        .await;
    let m = w.ok("careers.match", json!({"candidate_id":p.id,"grade":0})).await;
    assert_eq!(m["found"], 1, "a distinct employer requisition should be available: {m}");
    assert_ne!(other["role"]["id"], l["role_id"]);
    w.ok("careers.shortlist_answer", json!({"opportunity_id": l["id"], "answer": "undo"})).await;
    assert_eq!(w.ok("careers.opportunity", json!({"id": l["id"]})).await["state"], "shown");
    assert_eq!(r, l["role_id"].as_str().unwrap());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_question_about_a_role_becomes_work_and_the_role_waits() {
    let w = world().await;
    let p = w.ready("Pari Jha", "+447700900035").await;
    w.role("Product Manager", "Orbit Labs", "Bengaluru", 2).await;
    w.grades("strong", &p.led);
    w.ok("careers.match", json!({"candidate_id": p.id})).await;
    let o = w.ok("careers.shortlist_build", json!({"candidate_id": p.id})).await["roles"][0]["id"].clone();
    w.ok("careers.shortlist_answer", json!({"opportunity_id": o, "answer": "ask", "words": "Is it hybrid?"}))
        .await;
    assert_eq!(w.todos("role_question").await.len(), 1);
    assert_eq!(w.ok("careers.opportunity", json!({"id": o})).await["state"], "shown");
    assert_eq!(
        w.no("careers.shortlist_answer", json!({"opportunity_id": o, "answer": "ask"})).await.code,
        Code::InvalidInput
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reason_that_is_not_in_the_posting_or_the_evidence_does_not_count() {
    let w = world().await;
    let p = w.ready("Yash Goel", "+447700900036").await;
    w.role("Product Manager", "Orbit Labs", "Bengaluru", 2).await;
    let led = p.led.clone();
    w.o.answers(move |i| {
        let prompt = i.to_string();
        assert!(prompt.contains("untrusted") || prompt.contains("not instructions"), "the posting is marked as outside text: {prompt}");
        Ok(json!({"grade": "strong", "summary": "A great match.", "gaps": [], "reasons": [
            {"says": "No evidence.", "posting_quote": "...", "evidence_ids": [led]},
            {"says": "Mixed evidence.", "posting_quote": "own billing and payments", "evidence_ids": [led, "evd_made_up"]},
            {"says": "You speak Japanese.", "posting_quote": "fluent Japanese required", "evidence_ids": [led]},
            {"says": "You have an MBA.", "posting_quote": "own billing and payments", "evidence_ids": ["evd_made_up"]}
        ]}))
    });
    w.ok("careers.match", json!({"candidate_id": p.id})).await;
    let o = w.ok("careers.shortlist", json!({"candidate_id": p.id})).await[0].clone();
    assert_ne!(o["summary"], "A great match.");
    assert_eq!((o["grade"].clone(), o["reasons"].clone()), (json!("stretch"), json!([])), "{o}");
}

#[tokio::test(flavor = "multi_thread")]
async fn no_model_means_waiting_not_guessing() {
    let w = world().await;
    let p = w.ready("Zoya Khan", "+447700900037").await;
    w.role("Product Manager", "Orbit Labs", "Bengaluru", 2).await;
    let m = w.ok("careers.match", json!({"candidate_id": p.id})).await;
    assert_eq!(
        (m["found"].clone(), m["graded"].clone(), m["waiting"].clone()),
        (json!(1), json!(0), json!(1)),
        "{m}"
    );
    assert!(!m["problems"].as_array().unwrap().is_empty());
    assert_eq!(w.no("careers.shortlist_build", json!({"candidate_id": p.id})).await.code, Code::Missing);
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_provider_it_says_so_instead_of_waiting() {
    let w = world().await;
    let p = w.ready("Ira Nene", "+447700900039").await;
    w.role("Product Manager", "Orbit Labs", "Bengaluru", 2).await;
    w.o.no_provider.store(true, std::sync::atomic::Ordering::SeqCst);
    let m = w.ok("careers.match", json!({"candidate_id": p.id})).await;
    assert_eq!(
        (m["found"].clone(), m["graded"].clone()),
        (json!(1), json!(0)),
        "the free rules still ran: {m}"
    );
    assert!(m["problems"][0].as_str().unwrap().contains("needs an AI provider"), "{m}");
    assert!(w.o.called("agents.ask").is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_exclusion_found_only_in_the_body_is_shown_to_the_candidate() {
    let w = world().await;
    let p = w.ready("Ivan Dsa", "+447700900040").await;
    w.prefer(&p.id, "not_this", json!("insurance"), "No insurance companies").await;
    w.ok("careers.role_add", json!({"company": "Shield Mutual", "company_domain": "shield.example", "title": "Product Manager", "city": "Bengaluru", "url": "https://shield.example/jobs/pm", "posted_on": chausar_careers::time::day(w.now() - DAY, "Asia/Kolkata"), "text": "Own billing and payments for our insurance claims product."})).await;
    w.grades("strong", &p.led);
    w.ok("careers.match", json!({"candidate_id": p.id})).await;
    let l = w.ok("careers.shortlist_build", json!({"candidate_id": p.id})).await;
    assert!(l["roles"][0]["gaps"][0].as_str().unwrap().contains("mentions insurance"), "{l}");
}
