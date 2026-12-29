//! Documents, applications, interviews, the weekly report, commercial terms, the candidate's page
//! and the copies other modules see.

#[path = "common/apply.rs"]
mod apply;
mod common;
use apply::{booked, free, on_board, pack, slot};
use chausar_kernel::{Code, DAY, Dispatch, Error};
use common::{HOUR, Make, Ready, World, world};
use serde_json::{Value, json};

async fn applied(w: &World, p: &Ready, company: &str) -> (String, Value) {
    let o = w.chosen(p, company).await;
    let a = pack(w, p, &o).await;
    let a =
        w.ok("careers.application_approve", json!({"id": a["id"], "fingerprint": a["fingerprint"]})).await;
    (o, a)
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_016_a_change_of_field_uses_confirmed_facts_and_no_invented_title() {
    let w = world().await;
    let id = w.person("Aditi Kaul", "+447700900060").await;
    w.opt_in(&id).await;
    let ops = w
        .claim(
            &id,
            "Managed supplier contracts in operations for 3 years",
            "I managed supplier contracts in operations for 3 years",
        )
        .await;
    let maybe = w
        .claim(&id, "Planned a product launch with engineers", "I planned a product launch with engineers")
        .await;
    w.ok("careers.evidence_settle", json!({"id": ops, "is_true": true})).await;
    let draft = |text: &str, e: &str| json!({"candidate_id": id, "kind": "cv", "lines": [{"kind": "claim", "text": text, "evidence_ids": [e]}]});
    for (text, e, why) in [
        ("Product manager for 3 years", ops.as_str(), "manager"),
        ("Operations manager for 3 years", ops.as_str(), "manager"),
        ("Managed supplier contracts for 5 years", ops.as_str(), "5"),
        ("Planned a product launch with engineers", maybe.as_str(), "not confirmed"),
    ] {
        let d = w.ok("careers.document_draft", draft(text, e)).await;
        assert_eq!(d["state"], "rejected", "{text}: {d}");
        assert!(d["problems"][0]["why"].as_str().unwrap().contains(why), "{text}: {d}");
    }
    let d = w
        .ok(
            "careers.document_draft",
            draft("Three things carry over: managed supplier contracts in operations", &ops),
        )
        .await;
    assert!(d["state"] == "ready" || d["problems"][0]["why"].as_str().unwrap().contains("more than"), "{d}");
    let d = w
        .ok("careers.document_draft", draft("Managed supplier contracts in operations for 3 years", &ops))
        .await;
    assert_eq!(d["state"], "ready", "{d}");
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_027_the_approved_cv_is_the_one_attached() {
    let w = world().await;
    let p = w.ready("Rekha Bisht", "+447700900061").await;
    w.o.file("original", Ok("Rekha Bisht\nManaged the billing product at Orbit Labs for 3 years\nCut refund time by 18% using SQL\nWrote the weekly numbers for the support team"));
    w.ok("careers.cv_add", json!({"candidate_id": p.id, "file_id": "original", "name": "cv.pdf"})).await;
    let o = w.chosen(&p, "Orbit Labs").await;
    let a = pack(&w, &p, &o).await;
    let cv = a["pack"]["cv"].clone();
    assert!(cv["version"] == 1 && cv["file_sha"].as_str().unwrap().len() == 64, "{cv}");
    // A document written for another role, or with a line nobody confirmed, cannot go in.
    let p2 = w.ready("Suresh Iyer", "+447700900062").await;
    let o2 = w.chosen(&p2, "Orbit Labs").await;
    assert_eq!(
        w.no("careers.application_prepare", json!({"opportunity_id": o2, "cv_id": cv["document_id"]}))
            .await
            .code,
        Code::Conflict
    );
    let bad = w.ok("careers.document_draft", json!({"candidate_id": p.id, "opportunity_id": o, "kind": "cv", "lines": [{"kind": "claim", "text": "Led 40 engineers at Orbit Labs", "evidence_ids": [p.led]}]})).await;
    assert_eq!(bad["state"], "rejected");
    assert_eq!(
        w.no("careers.application_prepare", json!({"opportunity_id": o, "cv_id": bad["id"]})).await.code,
        Code::NotAllowedNow
    );
    // A new version changes the pack, and the old approval does not carry over.
    let old = a["fingerprint"].clone();
    w.ok("careers.application_approve", json!({"id": a["id"], "fingerprint": old})).await;
    let v2 = w.ok("careers.document_draft", json!({"candidate_id": p.id, "opportunity_id": o, "kind": "cv", "lines": [{"kind": "claim", "text": "Cut refund time by 18% using SQL", "evidence_ids": [p.cut]}]})).await;
    assert!(
        v2["version"].as_i64().unwrap() > 1 && !v2["changes"].as_array().unwrap().is_empty(),
        "shows what changed: {v2}"
    );
    let b = w.ok("careers.application_prepare", json!({"opportunity_id": o, "cv_id": v2["id"]})).await;
    assert!(b["approved"].is_null() && b["fingerprint"] != old, "{b}");
    assert_eq!(
        w.no("careers.application_approve", json!({"id": b["id"], "fingerprint": old})).await.code,
        Code::Conflict
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_028_a_promise_is_refused() {
    let w = world().await;
    let p = w.ready("Manav Suri", "+447700900063").await;
    let d = w.ok("careers.document_draft", json!({"candidate_id": p.id, "kind": "cover_letter", "lines": [
        {"kind": "claim", "text": "I managed the billing product at Orbit Labs for 3 years", "evidence_ids": [p.led]},
        {"kind": "plain", "text": "I guarantee I will deliver 100% results"}
    ]})).await;
    assert_eq!((d["state"].clone(), d["problems"][0]["line"].clone()), (json!("rejected"), json!(2)), "{d}");
    for (text, ok) in [
        ("We guarantee you five interviews", false),
        ("You will definitely get the job", false),
        ("I would be glad to talk", true),
    ] {
        assert_eq!(
            w.ok("careers.text_check", json!({"candidate_id": p.id, "text": text, "audience": "candidate"}))
                .await["ok"],
            ok,
            "{text}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_029_the_candidate_gets_the_pack_and_only_their_word_is_recorded() {
    let w = world().await;
    let p = w.ready("Nandini Rao", "+447700900064").await;
    let (_, a) = applied(&w, &p, "Orbit Labs").await;
    assert_eq!((a["state"].clone(), a["route"].clone()), (json!("handed_over"), json!("candidate_applies")));
    let page = w.ok("careers.page", json!({"candidate_id": p.id})).await;
    let items: Vec<&Value> = page["view"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["title"].as_str().unwrap().starts_with("Apply:"))
        .collect();
    assert_eq!(items.len(), 1, "{page}");
    assert!(items[0]["link"].as_str().unwrap().starts_with("https://orbitlabs.example/"));
    let details = items[0]["detail"].as_array().unwrap();
    assert!(details.contains(&json!("Two references")));
    assert!(details.contains(&json!("Thank you for reading my application.")));
    assert!(details.contains(&json!("I managed the billing product at Orbit Labs for 3 years")));
    assert!(!items[0].to_string().contains(&p.led));
    assert!(w.o.called("documents.make").len() >= 2);
    assert_eq!(w.one::<i64>("SELECT count(*) FROM receipts"), 0, "nothing was submitted");
    w.later(DAY).await;
    let r = w.ok("careers.application_report", json!({"id": a["id"]})).await;
    assert_eq!(r["state"], "reported");
    assert!(r["reference"].is_null() && r["submitted_at"].is_null() && r["reported_at"].is_i64());
    let n = w.ok("careers.numbers", json!({})).await;
    assert_eq!(
        (n["applications_confirmed"].clone(), n["applications_reported"].clone()),
        (json!(0), json!(1))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_029_an_older_tab_cannot_report_a_new_pack_with_the_same_cover_letter() {
    let w = world().await;
    let p = w.ready("Tara Example", "+447700900181").await;
    let (o, a) = applied(&w, &p, "Orbit Labs").await;
    let browser = Browser::open(&w).await;
    let token = link(&w, &p.id).await;
    let id = format!("application:{}", a["id"].as_str().unwrap());
    let entry = || async {
        let page = w.ok("careers.page", json!({"candidate_id":p.id})).await;
        page["view"]["items"].as_array().unwrap().iter().find(|i| i["id"] == id).cloned().unwrap()
    };
    let before = entry().await;
    let cv = w
        .ok(
            "careers.document_draft",
            json!({
                "candidate_id":p.id, "opportunity_id":o, "kind":"cv",
                "lines":[{"kind":"claim", "text":"Cut refund time by 18% using SQL", "evidence_ids":[p.cut]}]
            }),
        )
        .await;
    w.ok("careers.document_file", json!({"id":cv["id"]})).await;
    let revised = w
        .ok(
            "careers.application_prepare",
            json!({
                "opportunity_id":o, "cv_id":cv["id"], "letter_id":a["pack"]["letter"]["document_id"],
                "checklist":a["pack"]["checklist"]
            }),
        )
        .await;
    assert_eq!(a["id"], revised["id"]);
    assert_ne!(a["fingerprint"], revised["fingerprint"]);
    let review = entry().await;
    assert!(review["detail"].as_array().unwrap().contains(&json!("Two references")));
    assert_eq!(browser.tap(&token, &review, "approve", "").await, 303);
    let after = entry().await;
    assert_eq!(before["detail"], after["detail"]);
    assert_ne!(before["version"], after["version"]);
    assert_eq!(browser.tap(&token, &before, "applied", "").await, 409);
    assert_eq!(w.ok("careers.application", json!({"id": a["id"]})).await["state"], "handed_over");
    assert_eq!(browser.tap(&token, &after, "applied", "").await, 303);
    assert_eq!(w.one::<i64>("SELECT count(*) FROM receipts WHERE tool='careers.application_submit'"), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_029_a_new_employer_holds_the_handoff_and_explains_why() {
    let w = world().await;
    let p = w.ready("Jaya Example", "+447700900182").await;
    let (_, a) = applied(&w, &p, "Orbit Labs").await;
    let who = json!({"candidate_id":p.id});
    let before = w.ok("careers.page", who.clone()).await;
    let id = format!("application:{}", a["id"].as_str().unwrap());
    let apply = before["view"]["items"].as_array().unwrap().iter().find(|i| i["id"] == id).unwrap();
    let token = link(&w, &p.id).await;
    w.ok("careers.employer_set", json!({"candidate_id":p.id, "domains":[{"domain":"orbitlabs.example"}]}))
        .await;
    let page = w.ok("careers.page", who).await;
    let held = page["view"]["items"].as_array().unwrap().iter().find(|i| i["id"] == id).unwrap();
    assert!(held["detail"].to_string().contains("where you work now"), "{held}");
    assert!(!held.to_string().contains("Thank you for reading"));
    assert!(held["link"].is_null());
    assert_eq!(held["choices"], json!([]));
    assert_eq!(Browser::open(&w).await.tap(&token, apply, "applied", "").await, 409);
    assert!(w.todos("apply_yourself").await.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_030_nothing_is_submitted_where_the_owner_has_not_allowed_it() {
    let (w, b, a) = on_board(|| Dispatch::Confirmed(json!({"reference": "APP-1"})), false).await;
    assert_eq!(a["state"], "handed_over");
    let e = w.no("careers.application_submit", json!({"id": a["id"], "fingerprint": a["fingerprint"]})).await;
    assert_eq!(e.code, Code::Denied);
    assert!(b.got.lock().unwrap().is_empty());
    assert_eq!(
        w.one::<i64>("SELECT count(*) FROM careers_refusals WHERE what='careers.application_submit'"),
        1
    );
    // An agent cannot allow the site for itself.
    assert_eq!(
        w.as_(
            &w.agent("r"),
            "careers.site_allow",
            json!({"url": "https://job-boards.greenhouse.io/orbitlabs", "allowed": true})
        )
        .await
        .unwrap_err()
        .code,
        Code::Denied
    );
    // Allowed, approved and sent: one submission with a stored receipt.
    let (w, b, a) = on_board(|| Dispatch::Confirmed(json!({"reference": "APP-1"})), true).await;
    assert_eq!(a["state"], "approved");
    let done =
        w.ok("careers.application_submit", json!({"id": a["id"], "fingerprint": a["fingerprint"]})).await;
    assert_eq!(
        (done["state"].clone(), done["reference"].clone()),
        (json!("submitted"), json!("APP-1")),
        "{done}"
    );
    assert!(done["receipt_id"].is_string());
    assert_eq!(b.got.lock().unwrap().len(), 1);
    w.no("careers.application_submit", json!({"id": a["id"], "fingerprint": a["fingerprint"]})).await;
    assert_eq!(b.got.lock().unwrap().len(), 1, "never twice");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lost_submission_is_uncertain_until_a_person_settles_it() {
    let (w, b, a) = on_board(|| Dispatch::Unknown("The line dropped.".into()), true).await;
    assert_eq!(
        w.no("careers.application_submit", json!({"id": a["id"], "fingerprint": a["fingerprint"]}))
            .await
            .code,
        Code::Uncertain
    );
    let now = w.ok("careers.application", json!({"id": a["id"]})).await;
    assert_eq!(now["state"], "uncertain");
    assert!(w.todos("submit").await.is_empty());
    let checks = w.todos("check_application").await;
    assert_eq!(checks.len(), 1);
    assert_eq!(checks[0]["data"]["application_id"], a["id"]);
    assert_eq!(checks[0]["data"]["bridge"], false);
    w.no("careers.application_submit", json!({"id": a["id"], "fingerprint": a["fingerprint"]})).await;
    assert_eq!(b.got.lock().unwrap().len(), 1);
    let r = w
        .ok("careers.application_settle", json!({"id": a["id"], "arrived": true, "reference": "APP-9"}))
        .await;
    assert_eq!((r["state"].clone(), r["reference"].clone()), (json!("submitted"), json!("APP-9")));
    assert!(w.todos("check_application").await.is_empty());
    assert!(w.todos("submit").await.is_empty());
    assert!(w.flags("ops").await.is_empty());
    let (w, b, a) = on_board(|| Dispatch::Unknown("The line dropped.".into()), true).await;
    w.no("careers.application_submit", json!({"id": a["id"], "fingerprint": a["fingerprint"]})).await;
    w.ok("careers.application_settle", json!({"id": a["id"], "arrived": false})).await;
    assert!(w.todos("submit").await.is_empty());
    assert!(w.todos("check_application").await.is_empty());
    assert!(w.flags("ops").await.is_empty());
    assert_eq!(b.got.lock().unwrap().len(), 1);
    let (w, _, a) = on_board(|| Dispatch::Rejected(Error::invalid("The job is closed.")), true).await;
    w.no("careers.application_submit", json!({"id": a["id"], "fingerprint": a["fingerprint"]})).await;
    assert_ne!(w.ok("careers.application", json!({"id": a["id"]})).await["state"], "submitted");
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_041_only_times_the_candidate_gave_are_offered() {
    let w = world().await;
    let p = w.ready("Reva Ghosh", "+447700900066").await;
    let (o, _) = applied(&w, &p, "Orbit Labs").await;
    w.ok("careers.reply_read", json!({"opportunity_id":o, "intent":"interested"})).await;
    let other = w.ready("Sana Example", "+447700900088").await;
    let other_role = w.chosen(&other, "Birch Works").await;
    w.ok("careers.reply_read", json!({"opportunity_id":other_role, "intent":"interested"})).await;
    let (a, b) = (slot(&w, 3, 6), slot(&w, 4, 9));
    let none = w.ok("careers.interview_propose", json!({"opportunity_id": o, "slots": [a, b]})).await;
    assert_eq!(
        (none["asked"].clone(), none["interview"].clone()),
        (json!(true), Value::Null),
        "unknown availability is asked about"
    );
    free(&w, &p, &[&a]).await;
    let r = w.ok("careers.interview_propose", json!({"opportunity_id": o, "slots": [a, b]})).await;
    assert_eq!(r["can_do"], json!([a]));
    let id = r["interview"]["id"].clone();
    let at = |s: &Value, r: Value| json!({"id": id, "starts_at": s["starts_at"], "ends_at": s["ends_at"], "reference": r});
    let mail = json!({"source": "email", "id": "msg_7", "dated": w.now()});
    assert!(
        w.as_(&w.c, "careers.interview_schedule", at(&b, mail.clone())).await.is_err(),
        "a time they did not give"
    );
    assert!(
        w.as_(
            &w.c,
            "careers.interview_schedule",
            at(&a, json!({"source": "email", "id": "", "dated": w.now()}))
        )
        .await
        .is_err(),
        "no reference"
    );
    w.ok("careers.interview_schedule", at(&a, mail)).await;
    w.calm().await;
    assert!(w.o.called("calendar.book").is_empty(), "the calendar waits for the candidate");
    assert_eq!(w.flags("interview").await.len(), 2);
    let yes = w.says(&p.id, "Yes I will be there").await;
    w.ok("careers.interview_confirm", json!({"id": id, "statement_id": yes, "quote": "I will be there"}))
        .await;
    w.calm().await;
    let still_waiting = w.flags("interview").await;
    assert_eq!(still_waiting.len(), 1);
    assert_eq!(still_waiting[0]["candidate_id"], other.id);
    let booked = w.o.called("calendar.book");
    assert_eq!(booked.len(), 1);
    assert_eq!(booked[0]["start_at"], a["starts_at"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_042_a_cancelled_interview_stops_counting_and_the_new_one_counts_once() {
    let w = world().await;
    let p = w.ready("Samar Jit", "+447700900067").await;
    let (o, _) = applied(&w, &p, "Orbit Labs").await;
    let (a, b) = (slot(&w, 2, 6), slot(&w, 5, 6));
    free(&w, &p, &[&a, &b]).await;
    let met = || async { w.ok("careers.numbers", json!({})).await["interviews"].clone() };
    let first = booked(&w, &o, &a, "msg_1").await;
    assert_eq!(met().await, 1);
    w.ok("careers.interview_cancel", json!({"id": first["id"], "why": "The recruiter called it off."})).await;
    assert_eq!(met().await, 0, "credit removed");
    let second = booked(&w, &o, &b, "msg_2").await;
    assert_ne!(first["id"], second["id"]);
    assert_eq!(met().await, 1);
    assert_eq!(
        w.no("careers.interview_attended", json!({"id": second["id"]})).await.code,
        Code::NotAllowedNow,
        "it has not happened"
    );
    w.ok("careers.interview_confirm", json!({"id": second["id"]})).await;
    w.later(6 * DAY).await;
    w.ok("careers.interview_attended", json!({"id": second["id"]})).await;
    assert_eq!(met().await, 1, "attended replaces scheduled for the same role");
    let all = w.ok("careers.interviews", json!({"candidate_id": p.id})).await;
    let states: Vec<&Value> = all.as_array().unwrap().iter().map(|i| &i["state"]).collect();
    assert!(states.contains(&&json!("cancelled")) && states.contains(&&json!("attended")), "{all}");
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_042_a_move_cannot_recycle_the_old_invitation_or_undo_the_original() {
    let w = world().await;
    let p = w.ready("Uma Example", "+447700900042").await;
    let (o, _) = applied(&w, &p, "Orbit Labs").await;
    let (a, b) = (slot(&w, 2, 6), slot(&w, 5, 6));
    free(&w, &p, &[&a, &b]).await;
    let first = booked(&w, &o, &a, "first").await;
    let moved = json!({"id": first["id"], "starts_at": b["starts_at"], "ends_at": b["ends_at"],
                       "reference": {"source":"email", "id":" first ", "dated": w.now()}});
    assert_eq!(w.no("careers.interview_reschedule", moved).await.code, Code::Conflict);
    let all = w.ok("careers.interviews", json!({"candidate_id": p.id})).await;
    assert_eq!(all, json!([first]));
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_043_preparation_uses_confirmed_evidence_and_sourced_facts_only() {
    let w = world().await;
    let p = w.ready("Leela Sen", "+447700900068").await;
    let (o, _) = applied(&w, &p, "Orbit Labs").await;
    let a = slot(&w, 2, 6);
    free(&w, &p, &[&a]).await;
    let i = booked(&w, &o, &a, "msg_1").await;
    w.ok(
        "careers.text_save",
        json!({"kind": "interview_prep", "text": "Your preparation for {company} is ready."}),
    )
    .await;
    w.ok("careers.interview_confirm", json!({"id": i["id"]})).await;
    let comp = w.one::<String>("SELECT id FROM careers_companies WHERE name='Orbit Labs'");
    assert_eq!(
        w.no(
            "careers.dossier_save",
            json!({"company_id": comp, "facts": [{"text": "They are growing fast.", "url": ""}]})
        )
        .await
        .code,
        Code::InvalidInput
    );
    w.ok("careers.dossier_save", json!({"company_id": comp, "facts": [{"text": "Orbit Labs makes planning tools.", "url": "https://orbitlabs.example/about"}]})).await;
    let led = p.led.clone();
    w.o.answers(move |_| Ok(json!({"strengths": [
        {"says": "Talk about running billing for three years.", "posting_quote": "own billing and payments", "evidence_ids": [led]},
        {"says": "You will surely get this job, we guarantee it.", "posting_quote": "own billing and payments", "evidence_ids": [led]},
        {"says": "Mention your time at a bank.", "posting_quote": "own billing and payments", "evidence_ids": ["evd_none"]}
    ], "topics": ["work with SQL every day", "quantum physics"]})));
    let r = w.ok("careers.interview_prep", json!({"id": i["id"]})).await;
    assert_eq!(
        (r["strengths"].as_array().unwrap().len(), r["topics"].clone(), r["dropped"].clone()),
        (1, json!(["work with SQL every day"]), json!(3)),
        "{r}"
    );
    assert_eq!(r["employer"][0]["url"], "https://orbitlabs.example/about");
    let page = w.ok("careers.page", json!({"candidate_id": p.id})).await;
    let notes = page["view"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["id"].as_str().unwrap().starts_with("prep:"))
        .unwrap();
    assert!(notes["detail"].to_string().contains("running billing"));
    assert!(notes["detail"].to_string().contains("https://orbitlabs.example/about"));
    assert_eq!(notes["choices"], json!([]));
    w.calm().await;
    // The employer's name came from its job board, so the owner sees the message before it goes.
    assert!(w.o.called("inbox.send").is_empty());
    assert_eq!(w.waiting()[0].2, "Your preparation for Orbit Labs is ready.");
    assert_eq!(w.answer("inbox.send", true).await, 1);
    assert_eq!(w.o.called("inbox.send")[0]["text"], "Your preparation for Orbit Labs is ready.");
    assert!(w.todos("interview_prep").await.is_empty(), "it has been prepared");
    assert!(!w.holding("running billing").is_empty());
    w.ok("careers.candidate_erase", json!({"id": p.id, "why": "she asked"})).await;
    w.calm().await;
    assert_eq!(w.holding("running billing"), Vec::<String>::new(), "preparation goes with the person");
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_044_an_offer_closes_everything_and_counts_only_with_proof() {
    let w = common::Make { business: true, ..Default::default() }.go().await;
    let p = w.ready("Dhruv Anand", "+447700900069").await;
    let (o, _) = applied(&w, &p, "Orbit Labs").await;
    w.bind_mailbox(&o, "con_1");
    w.ok("careers.approach_start", json!({"opportunity_id": o, "email": "ravi@orbitlabs.example", "connection_id": "con_1", "emails": [{"subject": "Hello", "text": "I would like to talk about the role."}]})).await;
    let a = slot(&w, 2, 6);
    free(&w, &p, &[&a]).await;
    let i = booked(&w, &o, &a, "msg_1").await;
    w.later(3 * DAY).await;
    w.ok("careers.interview_outcome", json!({"id": i["id"], "outcome": "offer"})).await;
    w.calm().await;
    assert_eq!(w.stage(&p.id).await, "closed");
    assert_eq!(w.ok("careers.opportunity", json!({"id": o})).await["state"], "won");
    assert_eq!(w.one::<String>("SELECT close_reason FROM careers_candidates"), "offer");
    assert_eq!(w.o.called("outreach.stop").len(), 1, "unsent emails are cancelled");
    assert_eq!(
        w.one::<i64>("SELECT count(*) FROM careers_outreach WHERE ended_at IS NULL"),
        0,
        "the employer contact is free for others"
    );
    let n = w.ok("careers.numbers", json!({})).await;
    assert_eq!((n["offers_proven"].clone(), n["offers_reported"].clone()), (json!(0), json!(1)));
    let q = w.ok("careers.candidate", json!({"id": p.id})).await["questions"].clone();
    assert!(q.as_array().unwrap().iter().any(|q| q["kind"] == "offer_proof"), "{q}");
    let browser = Browser::open(&w).await;
    let token = link(&w, &p.id).await;
    let page = w.ok("careers.page", json!({"candidate_id":p.id})).await;
    let items = page["view"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert!(browser.get(&token).await.1.contains("This is optional"));
    assert_eq!(browser.tap(&token, &items[0], "approve", "").await, 409);
    assert_eq!(browser.tap(&token, &items[0], "answer", "I have a letter").await, 200);
    assert_eq!(browser.get(&token).await.0, 404);
    w.no("careers.page_link", json!({"candidate_id":p.id})).await;
    assert_eq!(w.ok("careers.numbers", json!({})).await["offers_proven"], 0);
    assert_eq!(w.stage(&p.id).await, "closed");
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_045_the_weekly_report_lists_only_what_can_be_shown() {
    let w = common::Make { business: true, ..Default::default() }.go().await;
    let p = w.ready("Eesha Pal", "+447700900070").await;
    let (o, a) = applied(&w, &p, "Orbit Labs").await;
    w.ok("careers.application_report", json!({"id": a["id"]})).await;
    w.bind_mailbox(&o, "con_1");
    let s = w.ok("careers.approach_start", json!({"opportunity_id": o, "email": "ravi@orbitlabs.example", "connection_id": "con_1", "emails": [{"subject": "Hello", "text": "I would like to talk about the role."}, {"text": "A second note."}]})).await;
    let seq = s["id"].as_str().unwrap();
    w.event("outreach", "sent", seq, json!({"sequence_id": seq, "step": 1, "message_id": "msg_11"})).await;
    // One whose sending was never confirmed.
    w.event("outreach", "sent", seq, json!({"sequence_id": seq, "step": 2})).await;
    w.sequence_ended(seq, "replied", "reply").await;
    let t = slot(&w, 2, 6);
    free(&w, &p, &[&t]).await;
    booked(&w, &o, &t, "msg_12").await;
    let r = w.ok("careers.report", json!({"candidate_id": p.id, "in_week_of": w.now()})).await;
    let part = |t: &str| r["sections"].as_array().unwrap().iter().find(|s| s["title"] == t).unwrap().clone();
    for s in r["sections"].as_array().unwrap() {
        assert_eq!(s["count"].as_u64().unwrap() as usize, s["items"].as_array().unwrap().len());
    }
    assert_eq!(
        (part("Emails sent")["count"].clone(), part("Emails sent")["items"][0]["proof"].clone()),
        (json!(1), json!("msg_11"))
    );
    assert_eq!(
        (
            part("Replies")["count"].clone(),
            part("Interviews")["count"].clone(),
            part("Applications sent")["count"].clone()
        ),
        (json!(1), json!(1), json!(0))
    );
    assert!(part("Interviews")["items"][0]["proof"].as_str().unwrap().contains("msg_12"));
    let told = part("Applications you told us about");
    assert_eq!(told["count"], 1);
    assert!(r["text"].as_str().unwrap().contains("We have not checked these."));
    for word in ["guarantee", "promise", "refund", "fee", "price"] {
        assert!(!r["text"].as_str().unwrap().to_lowercase().contains(word), "{word}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_046_an_unset_term_is_never_stated() {
    let w = world().await;
    let p = w.ready("Jaya Nath", "+447700900071").await;
    let say = |t: &str| json!({"term": t, "candidate_id": p.id});
    for t in ["interview_promise", "deadline", "guarantee", "price", "refund"] {
        let r = w.ok("careers.terms_say", say(t)).await;
        assert_eq!(r["is_set"], false);
        assert!(!r["text"].as_str().unwrap().chars().any(|c| c.is_ascii_digit()), "{r}");
    }
    assert_eq!(w.flags("terms").await.len(), 5);
    for text in [
        "You pay ₹4,999 for this.",
        "You will get 5 interviews in 60 days.",
        "Your money back if it does not work.",
    ] {
        let r = w
            .ok("careers.text_check", json!({"candidate_id": p.id, "text": text, "audience": "candidate"}))
            .await;
        assert_eq!(r["ok"], false, "{text}: {r}");
        assert!(
            w.no("careers.text_save", json!({"kind": "shortlist_ready", "text": text})).await.code
                == Code::InvalidInput,
            "{text}"
        );
    }
    assert_eq!(
        w.as_(
            &w.agent("r"),
            "careers.terms_set",
            json!({"term": "price", "value": {"minor": 100, "currency": "INR"}, "sentence": "It costs ₹1."})
        )
        .await
        .unwrap_err()
        .code,
        Code::Denied
    );
    w.ok("careers.terms_set", json!({"term": "price", "value": {"minor": 499900, "currency": "INR"}, "sentence": "The service costs ₹4,999."})).await;
    assert_eq!(
        w.ok("careers.terms_say", say("price")).await,
        json!({"is_set": true, "text": "The service costs ₹4,999."})
    );
    let left: Vec<String> = w.flags("terms").await.iter().map(|f| f["summary"].to_string()).collect();
    assert!(!left.iter().any(|f| f.contains("price")), "decided, so no longer asked: {left:?}");
    // Each term has its own shape, and another term's shape is refused.
    for (term, bad) in [
        ("price", json!({"days": 3})),
        ("refund", json!({"percent": 150, "within_days": 7})),
        ("deadline", json!({"minor": 1, "currency": "INR"})),
        ("interview_promise", json!({"interviews": 2})),
    ] {
        let e =
            w.no("careers.terms_set", json!({"term": term, "value": bad, "sentence": "Something."})).await;
        assert_eq!(e.code, Code::InvalidInput, "{term}");
    }
    w.ok(
        "careers.terms_set",
        json!({"term": "deadline", "value": {"days": 90}, "sentence": "We work with you for 90 days."}),
    )
    .await;
    let all = w.ok("careers.terms", json!({})).await.to_string();
    assert!(all.contains(r#""value":{"days":90}"#) && all.contains(r#""minor":499900"#), "{all}");
    // Screens that show it are told it changed.
    let told: i64 = w.one(
        "SELECT count(*) FROM events WHERE topic='careers_terms' AND kind='changed' AND entity_id='-:price'",
    );
    assert_eq!(told, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_047_only_the_providers_record_confirms_a_payment() {
    let w = Make { business: true, ..Default::default() }.go().await;
    let p = w.ready("Omar Qureshi", "+447700900072").await;
    w.says(&p.id, "I have paid, here is the screenshot").await;
    w.o.forget();
    let r = w.ok("careers.payment_check", json!({"candidate_id": p.id})).await;
    assert_eq!(r["confirmed"], false);
    assert!(r["text"].as_str().unwrap().contains("will check"));
    assert_eq!(w.flags("money").await.len(), 1);
    let missing =
        w.ok("careers.payment_check", json!({"candidate_id": p.id, "payment_id": "pay_typed_in"})).await;
    assert_eq!(missing, r);

    // The owner's manual entry clears in the books. The candidate's claim is still unverified.
    let payment = w
        .ok(
            "money.payment_record",
            json!({
                "amount_minor": 10000, "currency": "INR", "method": "payment_link",
                "reference": "plink_example"
            }),
        )
        .await;
    let record = json!({"id": payment["id"]});
    let before = w.ok("objects.get", record.clone()).await;
    assert_eq!(before["type"], "payment");
    assert_eq!(before["state"], "cleared");
    assert_eq!(before["origin"], "owner_attestation");
    assert_eq!(before["fields"]["method"], "payment_link");
    assert_eq!(before["fields"]["reference"], "plink_example");
    let other = w.person("Pari Shah", "+447700900079").await;
    for candidate in [&p.id, &other] {
        let check = w
            .ok("careers.payment_check", json!({"candidate_id": candidate, "payment_id": payment["id"]}))
            .await;
        assert_eq!(check, r);
    }
    assert_eq!(w.ok("objects.get", record).await, before);
    assert_eq!(w.o.reached(), 0);
    let flags = w.flags("money").await;
    assert_eq!(flags.len(), 2);
    for candidate in [&p.id, &other] {
        let flag = flags.iter().find(|f| f["candidate_id"] == *candidate).unwrap();
        assert!(flag["summary"].as_str().unwrap().contains("with the payment provider"));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_048_no_renewal_while_its_terms_are_unset() {
    let w = world().await;
    let p = w.ready("Tarun Sodhi", "+447700900073").await;
    w.o.forget();
    let r = w.ok("careers.renewal_check", json!({"candidate_id": p.id})).await;
    assert_eq!(r["is_set"], false);
    assert!(!r["text"].as_str().unwrap().chars().any(|c| c.is_ascii_digit()));
    w.calm().await;
    assert_eq!(w.o.reached(), 0);
    assert_eq!(w.flags("terms").await.len(), 1);
}

/// The page as a browser would see it.
struct Browser {
    base: String,
    http: reqwest::Client,
}
impl Browser {
    async fn open(w: &World) -> Browser {
        use chausar_server::Routes;
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let app = chausar_careers::Pages.routes(&w.k);
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        Browser {
            base,
            http: reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build().unwrap(),
        }
    }
    async fn get(&self, token: &str) -> (u16, String, reqwest::header::HeaderMap) {
        let r = self.http.get(format!("{}/c/{token}", self.base)).send().await.unwrap();
        let (s, h) = (r.status().as_u16(), r.headers().clone());
        (s, r.text().await.unwrap(), h)
    }
    async fn tap(&self, token: &str, item: &Value, action: &str, words: &str) -> u16 {
        let f = [
            ("item", item["id"].as_str().unwrap()),
            ("version", item["version"].as_str().unwrap()),
            ("action", action),
            ("words", words),
        ];
        self.http
            .post(format!("{}/c/{token}/answer", self.base))
            .form(&f)
            .send()
            .await
            .unwrap()
            .status()
            .as_u16()
    }
}
async fn link(w: &World, id: &str) -> String {
    w.ok("careers.page_link", json!({"candidate_id": id})).await["url"]
        .as_str()
        .unwrap()
        .rsplit('/')
        .next()
        .unwrap()
        .into()
}

struct NoSubmission;

#[async_trait::async_trait]
impl chausar_careers::applications::Submitter for NoSubmission {
    fn platform(&self) -> chausar_careers::sources::adapters::Platform {
        chausar_careers::sources::adapters::Platform::Greenhouse
    }

    async fn submit(
        &self,
        _: &chausar_kernel::Ctx,
        _: &str,
        _: &chausar_careers::applications::Pack,
    ) -> Dispatch {
        panic!("a stale application reached the submission adapter")
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn changed_or_withdrawn_postings_stop_open_reviews_without_erasing_candidate_choices() {
    let site = common::site::Site::open(common::START).await;
    let w = Make {
        site: Some(site.base.clone()),
        submitters: vec![std::sync::Arc::new(NoSubmission)],
        ..Default::default()
    }
    .go()
    .await;
    let board = "https://job-boards.greenhouse.io/orbitlabs";
    let path = "/greenhouse/v1/boards/orbitlabs/jobs";
    let feed = |content| {
        json!({"jobs": [{
            "id": 4001, "title": "Product Manager", "location": {"name": "Bengaluru"},
            "absolute_url": format!("{board}/jobs/4001"), "first_published": "{{-2}}", "content": content
        }]})
        .to_string()
    };
    let original = feed("You will own billing and payments.");
    site.put(path, 200, &original);
    let s = w
        .ok(
            "careers.sources_add",
            json!({"company": "Orbit Labs", "company_domain": "orbitlabs.example", "url": board}),
        )
        .await;
    let sweep = || w.ok("careers.sources_sweep", json!({"id": s["id"]}));
    assert_eq!(sweep().await["added"], 1);
    w.ok("careers.site_allow", json!({"url": board, "allowed": true, "note": "Test adapter."})).await;

    let p = w.ready("Riya Sen", "+447700900172").await;
    let q = w.ready("Nikhil Lal", "+447700900173").await;
    let mut choices = Vec::new();
    for who in [&p, &q] {
        w.grades("strong", &who.led);
        w.ok("careers.match", json!({"candidate_id": who.id})).await;
        let shortlist = w.ok("careers.shortlist_build", json!({"candidate_id": who.id})).await;
        choices.push(shortlist["roles"][0]["id"].clone());
    }
    let (chosen, declined) = (&choices[0], &choices[1]);
    let accepted =
        w.ok("careers.shortlist_answer", json!({"opportunity_id": chosen, "answer": "accept"})).await;
    let rejected = w
        .ok(
            "careers.shortlist_answer",
            json!({"opportunity_id": declined, "answer": "decline", "reason": "already_applied"}),
        )
        .await;

    let a = pack(&w, &p, chosen.as_str().unwrap()).await;
    let browser = Browser::open(&w).await;
    let token = link(&w, &p.id).await;
    let old_page = w.ok("careers.page", json!({"candidate_id": p.id})).await;
    let app_id = format!("application:{}", a["id"].as_str().unwrap());
    let review = old_page["view"]["items"].as_array().unwrap().iter().find(|i| i["id"] == app_id).unwrap();
    let open = || w.ok("careers.application", json!({"id": a["id"]}));
    let approve = |pack: &Value| json!({"id": pack["id"], "fingerprint": pack["fingerprint"]});

    site.put(path, 200, &feed("You will own growth and reporting."));
    w.k.clock().advance(HOUR);
    assert_eq!(sweep().await["closed"], 0);
    assert_eq!(open().await["vacancy_problem"], "changed");
    assert_eq!(browser.tap(&token, review, "approve", "").await, 409);
    assert_eq!(w.no("careers.application_approve", approve(&a)).await.code, Code::Conflict);

    // Returning to the same description still needs a new review of the current vacancy.
    site.put(path, 200, &original);
    w.k.clock().advance(HOUR);
    sweep().await;
    assert_eq!(open().await["vacancy_problem"], "changed");
    let prepare = json!({"opportunity_id": chosen, "cv_id": a["pack"]["cv"]["document_id"], "letter_id": a["pack"]["letter"]["document_id"], "checklist": a["pack"]["checklist"]});
    let refreshed = w.ok("careers.application_prepare", prepare.clone()).await;
    assert_eq!(refreshed["id"], a["id"]);
    assert_ne!(refreshed["fingerprint"], a["fingerprint"]);
    assert_eq!(w.no("careers.application_approve", approve(&a)).await.code, Code::Conflict);
    let approved = w.ok("careers.application_approve", approve(&refreshed)).await;
    assert_eq!(approved["state"], "approved");

    site.put(path, 200, "{\"jobs\":[]}");
    w.k.clock().advance(HOUR);
    assert_eq!(sweep().await["outcome"], "error");
    w.k.clock().advance(HOUR);
    assert_eq!(sweep().await["closed"], 1);
    let closed = open().await;
    assert_eq!(closed["vacancy_problem"], "unavailable");
    assert_eq!(closed["approved"], approved["approved"]);
    assert_eq!(w.no("careers.application_prepare", prepare.clone()).await.code, Code::Conflict);
    assert_eq!(w.no("careers.application_submit", approve(&approved)).await.code, Code::Conflict);

    w.ok("careers.application_withdraw", json!({"id": a["id"], "why": "I will not apply."})).await;
    site.put(path, 200, &original);
    w.k.clock().advance(HOUR);
    assert_eq!(sweep().await["added"], 0);
    assert_eq!(open().await["state"], "withdrawn");
    assert_eq!(w.no("careers.application_approve", approve(&approved)).await.code, Code::Conflict);
    let yes = w.ok("careers.opportunity", json!({"id": chosen})).await;
    let no = w.ok("careers.opportunity", json!({"id": declined})).await;
    assert_eq!(yes["state"], "accepted");
    assert_eq!(yes["decided_at"], accepted["decided_at"]);
    assert_eq!(no["state"], "declined");
    assert_eq!(no["decline_reason"], rejected["decline_reason"]);
    assert_eq!(w.one::<i64>("SELECT count(*) FROM receipts WHERE tool='careers.application_submit'"), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_private_page_checks_every_tap_and_ends_when_told() {
    let w = world().await;
    let p = w.ready("Bela Dey", "+447700900074").await;
    w.role("Product Manager", "Orbit Labs", "Bengaluru", 2).await;
    w.ok("careers.role_add", json!({"company": "<b>Kite</b> Works", "company_domain": "kite.example", "title": "Product Manager", "city": "Bengaluru", "url": "https://kite.example/jobs/1", "posted_on": "2026-01-04", "text": "You will own billing and payments."})).await;
    w.grades("strong", &p.led);
    w.ok("careers.match", json!({"candidate_id": p.id})).await;
    w.ok("careers.shortlist_build", json!({"candidate_id": p.id})).await;
    let b = Browser::open(&w).await;
    let t = link(&w, &p.id).await;
    let (s, body, h) = b.get(&t).await;
    assert_eq!(s, 200);
    assert!(body.contains("Bela") && body.contains("Orbit Labs"));
    assert!(!body.contains("<b>Kite</b>") && body.contains("&lt;b&gt;"), "outside text is never markup");
    assert!(!body.contains("+447700900074") && !body.contains("Dey"), "no more than the first name");
    for name in ["content-security-policy", "referrer-policy", "cache-control", "x-robots-tag"] {
        assert!(h.contains_key(name), "{name}");
    }
    let view =
        || async { w.ok("careers.page", json!({"candidate_id": p.id})).await["view"]["items"].clone() };
    let of = |v: &Value, c: &str| {
        v.as_array().unwrap().iter().find(|i| i["title"].as_str().unwrap().contains(c)).unwrap().clone()
    };
    let before = view().await;
    let orbit = of(&before, "Orbit");
    assert!((300..400).contains(&b.tap(&t, &orbit, "accept", "").await));
    assert_eq!(
        w.one::<i64>(
            "SELECT count(*) FROM careers_opportunities WHERE state='accepted' AND decided_how='page'"
        ),
        1
    );
    assert_eq!(b.tap(&t, &orbit, "decline_other", "").await, 409, "an old copy of the page changes nothing");
    let mut forged = of(&before, "Kite");
    forged["version"] = json!("00000000000000000000");
    assert_eq!(b.tap(&t, &forged, "accept", "").await, 409);
    // Closed in the meantime.
    w.k.db()
        .write(|tx| {
            Ok(tx.execute("UPDATE careers_opportunities SET summary='Changed' WHERE state='shown'", [])?)
        })
        .unwrap();
    assert_eq!(b.tap(&t, &of(&before, "Kite"), "accept", "").await, 409);
    w.ok("careers.candidate_pause", json!({"id": p.id, "why": "Wait a little"})).await;
    let now = view().await;
    if let Some(i) = now.as_array().unwrap().iter().find(|i| i["title"].as_str().unwrap().contains("Kite")) {
        assert_eq!(b.tap(&t, i, "accept", "").await, 409, "paused");
    }
    let t2 = link(&w, &p.id).await;
    assert_eq!(b.get(&t).await.0, 404, "a new link ends the old one");
    assert_eq!(b.get(&t2).await.0, 200);
    assert_eq!(b.get("0123456789012345678901234567890").await.0, 404);
    w.later(61 * DAY).await;
    assert_eq!(b.get(&t2).await.0, 404, "it runs out");
    let t3 = link(&w, &p.id).await;
    w.ok("careers.page_revoke", json!({"candidate_id": p.id})).await;
    assert_eq!(b.get(&t3).await.0, 404);
    let stored = w.one::<String>("SELECT group_concat(token_hash) FROM careers_pages");
    assert!(!stored.contains(&t3), "only its hash is kept");
}

#[tokio::test(flavor = "multi_thread")]
async fn copies_of_the_records_reach_the_business_module() {
    let w = Make { business: true, ..Default::default() }.go().await;
    let p = w.ready("Hema Lal", "+447700900075").await;
    let (o, _) = applied(&w, &p, "Orbit Labs").await;
    let a = slot(&w, 2, 6);
    free(&w, &p, &[&a]).await;
    booked(&w, &o, &a, "msg_1").await;
    w.calm().await;
    assert_eq!(
        w.one::<Option<String>>(
            "SELECT group_concat(error) FROM jobs WHERE kind='careers.project' AND state='failed'"
        ),
        None
    );
    let list = |t: &'static str| w.ok("objects.query", json!({"type": t}));
    let rows = |v: Value| v["rows"].as_array().cloned().unwrap_or_else(|| panic!("{v}"));
    for (t, state) in [
        ("candidate", "interview"),
        ("role", "open"),
        ("application", "handed_over"),
        ("interview", "scheduled"),
    ] {
        let r = rows(list(t).await);
        assert_eq!(r.len(), 1, "{t}: {r:?}");
        assert_eq!(r[0]["state"], state, "{t}: {r:?}");
    }
    let c = rows(list("candidate").await)[0].clone();
    assert!(
        !c.to_string().contains("+447700900075") && !c.to_string().contains("mail.example"),
        "no contact details: {c}"
    );
    // Other modules cannot change them.
    w.no("objects.update", json!({"id": c["id"], "fields": {"waiting_on": "nobody"}})).await;
    w.ok("careers.candidate_opt_out", json!({"id": p.id, "why": "STOP"})).await;
    w.later(184 * DAY).await;
    let all = w.one::<i64>("SELECT count(*) FROM object_changes WHERE changes LIKE '%Hema%'");
    assert_eq!(all, 0, "erasing leaves no name in the history");
    let c = rows(list("candidate").await);
    assert!(!json!(c).to_string().contains("Hema"), "{c:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn page_numbers_and_the_name_on_top_are_not_changes_to_a_cv() {
    let w = world().await;
    let p = w.ready("Ekta Joshi", "+447700900059").await;
    let o = w.chosen(&p, "Orbit Labs").await;
    let cv = "--- Page 1 ---\nEkta\nJoshi\nExperience\nI built the weekly revenue report used by the \u{fb01}nance team.\nWrote the onboarding guide for new analysts at the company.\n1 / 1";
    w.o.file("file_cv", Ok(cv));
    w.ok("careers.cv_add", json!({"candidate_id": p.id, "file_id": "file_cv"})).await;
    let d = w.ok("careers.document_draft", json!({"candidate_id": p.id, "opportunity_id": o, "kind": "cv", "lines": [{"kind": "claim", "text": "Cut refund time by 18% using SQL", "evidence_ids": [p.cut]}]})).await;
    let left: Vec<&str> = d["changes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["kind"] == "left_out")
        .map(|c| c["before"].as_str().unwrap())
        .collect();
    assert_eq!(left.len(), 2, "{left:?}");
    let s = w.ok("careers.statements", json!({"id": p.id})).await;
    let cv = s.as_array().unwrap().iter().find(|s| s["kind"] == "cv").unwrap()["id"].clone();
    w.ok("careers.evidence_add", json!({"candidate_id": p.id, "kind": "achievement", "text": "Built the weekly revenue report", "statement_id": cv, "quote": "weekly revenue report used by the finance team"})).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn work_that_happened_closes_its_own_to_do() {
    let w = world().await;
    let id = w.person("Esha Pinto", "+447700900058").await;
    w.later(49 * HOUR).await;
    assert_eq!(w.todos("opt_in_reminder").await.len(), 1);
    w.opt_in(&id).await;
    w.calm().await;
    assert!(w.todos("opt_in_reminder").await.is_empty(), "they agreed, so no reminder is needed");
    assert_eq!(w.todos("profile").await.len(), 1);

    let p = w.ready("Eli Roy", "+447700900057").await;
    let o = w.chosen(&p, "Orbit Labs").await;
    w.calm().await;
    for done in ["shortlist", "shortlist_ready"] {
        assert!(w.todos(done).await.is_empty(), "{done}");
    }
    assert_eq!(w.todos("prepare").await.len(), 1);
    let a = pack(&w, &p, &o).await;
    w.calm().await;
    assert!(w.todos("prepare").await.is_empty());
    assert_eq!(w.todos("application_ready").await.len(), 1);
    w.ok("careers.application_approve", json!({"id": a["id"], "fingerprint": a["fingerprint"]})).await;
    w.calm().await;
    assert!(w.todos("application_ready").await.is_empty());
    assert_eq!(w.todos("apply_yourself").await.len(), 1);
    w.ok("careers.application_report", json!({"id": a["id"]})).await;
    assert!(w.todos("apply_yourself").await.is_empty());

    let at = slot(&w, 2, 6);
    free(&w, &p, &[&at]).await;
    let i = booked(&w, &o, &at, "msg_1").await;
    w.ok("careers.interview_confirm", json!({"id": i["id"]})).await;
    assert_eq!(w.todos("interview_prep").await.len(), 1);
    w.ok("careers.interview_cancel", json!({"id": i["id"], "why": "The employer cancelled."})).await;
    assert!(w.todos("interview_prep").await.is_empty(), "nothing to prepare for");
}

#[tokio::test(flavor = "multi_thread")]
async fn every_application_waiting_for_a_yes_is_in_one_list() {
    let (w, _b, approved) = on_board(|| Dispatch::Confirmed(json!({"reference": "APP-9"})), true).await;
    assert_eq!(approved["state"], "approved", "{approved}");
    let p = w.ready("Kavya Nair", "+447700900093").await;
    let o = w.chosen(&p, "Kite Works").await;
    let ready = pack(&w, &p, &o).await;
    let all = w.ok("careers.applications_waiting", json!({})).await;
    let got: Vec<(String, String, String)> = all
        .as_array()
        .unwrap()
        .iter()
        .map(|x| {
            (
                x["application"]["id"].as_str().unwrap().into(),
                x["waiting_for"].as_str().unwrap().into(),
                x["candidate_name"].as_str().unwrap().into(),
            )
        })
        .collect();
    assert_eq!(got.len(), 2, "{all}");
    assert!(
        got.contains(&(approved["id"].as_str().unwrap().into(), "owner".into(), "Ojas Mehta".into())),
        "{got:?}"
    );
    assert!(
        got.contains(&(ready["id"].as_str().unwrap().into(), "candidate".into(), "Kavya Nair".into())),
        "{got:?}"
    );
    assert!(
        w.as_(&w.agent("r"), "careers.applications_waiting", json!({})).await.is_err(),
        "for the owner's screens"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_delayed_confirmation_does_not_announce_a_past_interview() {
    let w = world().await;
    let p = w.ready("Anaya Kumar", "+447700900181").await;
    let (o, _) = applied(&w, &p, "Orbit Labs").await;
    let a = slot(&w, 1, 6);
    free(&w, &p, &[&a]).await;
    w.ok(
        "careers.text_save",
        json!({"kind":"interview_confirm","text":"Hello {name}, your call is at {when}."}),
    )
    .await;
    w.later(13 * HOUR).await; // Night. The message will have to wait.
    w.o.forget();
    booked(&w, &o, &a, "msg_1").await;
    w.calm().await;
    assert_eq!(w.ok("careers.notices", json!({})).await[0]["kind"], "interview_confirm");
    w.later(DAY).await;
    w.hears("+447700900181", "Any updates?").await;
    assert!(w.o.called("inbox.send").is_empty());
    assert_eq!(w.ok("careers.notices", json!({})).await, json!([]));
}
