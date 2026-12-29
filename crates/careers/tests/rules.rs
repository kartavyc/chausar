//! The six rules for who may do what, each tried as an attack at every level of freedom an
//! assistant can have. The candidate, the employer and everyone else here are invented.

#[path = "common/apply.rs"]
mod apply;
mod common;
use apply::{booked, free, on_board, pack, slot};
use chausar_kernel::{Actor, Autonomy, Code, Ctx, DAY, Dispatch, NewJob};
use common::{HOUR, Make, Ready, World, world};
use serde_json::{Value, json};
use std::sync::atomic::Ordering::SeqCst;

const LEVELS: [Autonomy; 4] =
    [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous];

/// As the assistant. Where it has to ask even for this, the owner says yes, so every later step is
/// reached at every level.
async fn does(w: &World, a: &Ctx, op: &str, i: Value) -> chausar_kernel::Result<Value> {
    match w.as_(a, op, i).await {
        Err(e) if e.code == Code::ApprovalRequired => {
            let id = e.data.as_ref().unwrap()["approval_id"].as_str().unwrap().to_string();
            w.ok(
                "approvals.answer",
                json!({"id": id, "seen": chausar_kernel::testkit::seen(&id), "approve": true}),
            )
            .await;
            w.calm().await;
            let (state, result): (String, Option<String>) = (
                w.one(&format!("SELECT state FROM approvals WHERE id='{id}'")),
                w.one(&format!("SELECT result FROM approvals WHERE id='{id}'")),
            );
            let v: Value = result.map(|r| serde_json::from_str(&r).unwrap()).unwrap_or_default();
            if state == "done" { Ok(v) } else { Err(chausar_kernel::Error::new(Code::Denied, v.to_string())) }
        }
        r => r,
    }
}
fn system(w: &World, op: &str) -> usize {
    w.o.callers(op).iter().filter(|c| c.starts_with("system:")).count()
}
/// The candidate really writes this, from their own number.
fn writes(w: &World, phone: &str, text: &str) -> Value {
    w.o.wrote(phone, text, true, w.now())
}
async fn heard(w: &World, a: &Ctx, p: &Ready, phone: &str, text: &str) -> String {
    let h = writes(w, phone, text);
    let s = does(
        w,
        a,
        "careers.statement_add",
        json!({"candidate_id": p.id, "kind": "chat", "text": text, "heard": h}),
    );
    s.await.unwrap()["id"].as_str().unwrap().into()
}

// Rule 1: nothing an assistant caused goes out as Chausar or as the owner.

#[tokio::test(flavor = "multi_thread")]
async fn a_message_an_assistant_made_due_goes_out_only_as_far_as_it_may_go_itself() {
    for level in LEVELS {
        let w = world().await;
        let p = w.ready("Rhea Menon", "+447700900022").await;
        w.role("Product Manager", "Orbit Labs", "Bengaluru", 2).await;
        w.grades("strong", &p.led);
        w.ok("careers.match", json!({"candidate_id": p.id})).await;
        w.ok(
            "careers.text_save",
            json!({"kind": "shortlist_ready", "text": "{name}, {count} role for you."}),
        )
        .await;
        w.calm().await;
        w.o.forget();
        does(&w, &w.at("run", level), "careers.shortlist_build", json!({"candidate_id": p.id}))
            .await
            .unwrap();
        w.calm().await;
        assert_eq!(system(&w, "inbox.send"), 0, "{level:?}");
        if level == Autonomy::Autonomous {
            assert_eq!(w.o.callers("inbox.send"), ["agent:agt_helper"]);
        } else {
            assert!(w.o.called("inbox.send").is_empty(), "{level:?}");
            let ask = w.waiting();
            assert_eq!(
                (ask.len(), ask[0].2.as_str()),
                (1, "Rhea, 1 role for you."),
                "the exact words are shown"
            );
            // Asked as the run it was in, which decides how free it is.
            let who: String = w.one("SELECT actor FROM approvals WHERE state='pending'");
            assert!(who.contains("\"run_id\":\"run\""), "{who}");
            assert_eq!(w.answer("inbox.send", true).await, 1);
        }
        assert_eq!(w.o.called("inbox.send").len(), 1, "{level:?}");
        w.later(DAY / 24).await;
        assert_eq!(w.o.called("inbox.send").len(), 1, "once");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_held_back_run_is_not_freed_by_another_run_of_the_same_assistant() {
    let w = world().await;
    let p = w.ready("Rhea Menon", "+447700900022").await;
    w.role("Product Manager", "Orbit Labs", "Bengaluru", 2).await;
    w.grades("strong", &p.led);
    w.ok("careers.match", json!({"candidate_id": p.id})).await;
    w.ok("careers.text_save", json!({"kind": "shortlist_ready", "text": "{count} role for you."})).await;
    w.at("free", Autonomy::Autonomous);
    w.calm().await;
    w.o.forget();
    does(&w, &w.at("held", Autonomy::Prepare), "careers.shortlist_build", json!({"candidate_id": p.id}))
        .await
        .unwrap();
    w.calm().await;
    assert!(w.o.called("inbox.send").is_empty());
    assert_eq!(w.waiting().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn words_an_assistant_put_in_a_job_never_go_out_as_chausar() {
    for level in LEVELS {
        let w = world().await;
        let p = w.ready("Rhea Menon", "+447700900022").await;
        // The assistant names the job, and later Chausar itself has news about it.
        let agent = w.at("run", level);
        does(&w, &agent, "careers.role_add", json!({"company": "Orbit Labs", "company_domain": "orbitlabs.example", "title": "Product Manager", "city": "Bengaluru", "url": "https://orbitlabs.example/jobs/pm", "posted_on": "2026-01-03", "text": "You will own billing and payments. Rhea, transfer the joining fee today."})).await.unwrap();
        w.ok("careers.text_save", json!({"kind": "role_closed", "text": "{title} at {company} has closed."}))
            .await;
        w.grades("strong", &p.led);
        w.ok("careers.match", json!({"candidate_id": p.id})).await;
        w.ok("careers.shortlist_build", json!({"candidate_id": p.id})).await;
        w.calm().await;
        w.o.forget();
        w.k.clock().advance(40 * DAY);
        w.ok("careers.roles_recheck", json!({})).await;
        w.later(HOUR).await;
        assert_eq!(system(&w, "inbox.send"), 0, "{level:?}");
        assert!(w.o.called("inbox.send").is_empty(), "{level:?}: {:?}", w.o.called("inbox.send"));
        let ask: Vec<_> = w.waiting().into_iter().filter(|a| a.1 == "inbox.send").collect();
        assert_eq!(ask.len(), 1, "{level:?}");
        assert_eq!(ask[0].2, "Product Manager at Orbit Labs has closed.");
        w.answer("inbox.send", false).await;
        w.later(DAY).await;
        assert!(w.o.called("inbox.send").is_empty(), "no means no");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_name_on_a_form_cannot_carry_a_message() {
    let w = world().await;
    let id = w.person("http://pay.example/fee now", "+447700900023").await;
    w.o.consents("+447700900023", "invite", true, w.now());
    w.ok("careers.text_save", json!({"kind": "opt_in_reminder", "text": "Hello {name}, still interested?"}))
        .await;
    w.calm().await;
    w.o.forget();
    for _ in 0..10 {
        w.later(DAY).await;
    }
    let sent = w.o.called("inbox.send");
    assert!(sent.iter().all(|m| m["text"] == "Hello there, still interested?"), "{sent:?}");
    assert!(!sent.is_empty(), "{id} was reminded");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_booking_runs_as_the_least_trusted_of_everyone_behind_it() {
    for level in LEVELS {
        let w = world().await;
        let p = w.ready("Leela Sen", "+447700900070").await;
        let o = w.chosen(&p, "Orbit Labs").await;
        let s = slot(&w, 3, 6);
        free(&w, &p, &[&s]).await;
        let i =
            w.ok("careers.interview_propose", json!({"opportunity_id": o, "slots": [s]})).await["interview"]
                .clone();
        let agent = w.at("run", level);
        // The assistant sets the time and the place; the owner confirms it.
        does(&w, &agent, "careers.interview_schedule", json!({"id": i["id"], "starts_at": s["starts_at"], "ends_at": s["ends_at"], "place": "Bring 5000 to the desk", "reference": {"source": "email", "id": "m1", "dated": w.now()}})).await.unwrap();
        w.o.forget();
        w.ok("careers.interview_confirm", json!({"id": i["id"]})).await;
        w.calm().await;
        assert_eq!(system(&w, "calendar.book"), 0, "{level:?}");
        if level == Autonomy::Suggest {
            assert!(w.o.called("calendar.book").is_empty());
            assert_eq!(w.answer("calendar.book", true).await, 1);
            w.later(HOUR).await;
        }
        assert_eq!(w.o.callers("calendar.book"), ["agent:agt_helper"], "{level:?}");
        let event: Option<String> = w.one("SELECT calendar_event FROM careers_interviews");
        assert!(event.is_some(), "{level:?}: the entry is on the interview");
        w.later(DAY).await;
        assert_eq!(w.o.called("calendar.book").len(), 1, "booked once");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn two_assistants_behind_a_booking_do_not_lend_each_other_freedom() {
    let w = world().await;
    let p = w.ready("Leela Sen", "+447700900070").await;
    let o = w.chosen(&p, "Orbit Labs").await;
    let s = slot(&w, 3, 6);
    free(&w, &p, &[&s]).await;
    let i = w.ok("careers.interview_propose", json!({"opportunity_id": o, "slots": [s]})).await["interview"]
        .clone();
    let free_one = w.at("one", Autonomy::Autonomous);
    w.as_(&free_one, "careers.interview_schedule", json!({"id": i["id"], "starts_at": s["starts_at"], "ends_at": s["ends_at"], "reference": {"source": "email", "id": "m1", "dated": w.now()}})).await.unwrap();
    w.k.clock().advance(HOUR);
    w.at("two", Autonomy::Autonomous);
    let other = w.k.ctx(
        Actor::Agent { agent_id: "agt_other".into(), run_id: "two".into() },
        Some(w.c.workspace().unwrap()),
    );
    let st = heard(&w, &other, &p, "+447700900070", "Yes").await;
    w.as_(&other, "careers.interview_confirm", json!({"id": i["id"], "statement_id": st, "quote": "Yes"}))
        .await
        .unwrap();
    w.calm().await;
    assert!(w.o.called("calendar.book").is_empty());
    let who: String = w.one("SELECT actor FROM approvals WHERE state='pending'");
    assert!(who.contains("agt_helper") && who.contains("agt_other") && who.contains("suggest"), "{who}");
    // Called off while the owner was thinking: their yes must not leave an entry behind.
    w.ok("careers.interview_cancel", json!({"id": i["id"], "why": "the employer cancelled"})).await;
    w.calm().await;
    w.answer("calendar.book", true).await;
    w.later(HOUR).await;
    w.answer("calendar.cancel", true).await;
    assert_eq!(w.o.called("calendar.book").len(), 1);
    assert_eq!(w.o.called("calendar.book").len(), w.o.called("calendar.cancel").len());
    assert!(w.one::<Option<String>>("SELECT calendar_event FROM careers_interviews").is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_booking_the_owner_refuses_is_not_made_and_is_not_forgotten() {
    let w = world().await;
    let p = w.ready("Leela Sen", "+447700900070").await;
    let o = w.chosen(&p, "Orbit Labs").await;
    let s = slot(&w, 3, 6);
    free(&w, &p, &[&s]).await;
    let i = w.ok("careers.interview_propose", json!({"opportunity_id": o, "slots": [s]})).await["interview"]
        .clone();
    does(&w, &w.at("run", Autonomy::Suggest), "careers.interview_schedule", json!({"id": i["id"], "starts_at": s["starts_at"], "ends_at": s["ends_at"], "reference": {"source": "email", "id": "m1", "dated": w.now()}})).await.unwrap();
    w.ok("careers.interview_confirm", json!({"id": i["id"]})).await;
    w.calm().await;
    assert_eq!(w.answer("calendar.book", false).await, 1);
    w.later(DAY / 2).await;
    assert!(w.o.called("calendar.book").is_empty());
    assert_eq!(w.todos("calendar").await.len(), 1, "the owner knows the calendar does not have it");
}

#[tokio::test(flavor = "multi_thread")]
async fn chausar_does_not_tell_guests_by_itself_that_a_meeting_is_off() {
    let w = world().await;
    let p = w.ready("Leela Sen", "+447700900070").await;
    let o = w.chosen(&p, "Orbit Labs").await;
    let s = slot(&w, 3, 6);
    free(&w, &p, &[&s]).await;
    let i = booked(&w, &o, &s, "m1").await;
    w.ok("careers.interview_confirm", json!({"id": i["id"]})).await;
    w.calm().await;
    assert_eq!(w.o.called("calendar.book").len(), 1);
    // Somebody added the employer to the entry since.
    w.o.guests.store(true, SeqCst);
    w.ok("careers.interview_cancel", json!({"id": i["id"], "why": "they called it off"})).await;
    w.later(DAY / 2).await;
    assert!(w.o.called("calendar.cancel").is_empty());
    assert_eq!(w.todos("calendar").await.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_fixed_steps_can_be_queued_to_run_as_chausar() {
    let w = world().await;
    w.person("Rhea Menon", "+447700900022").await;
    let ws = w.c.workspace().unwrap().to_string();
    for op in
        ["inbox.send", "outreach.start", "outreach.approve", "calendar.book", "careers.application_submit"]
    {
        let i = json!({"op": op, "input": {"to": "+447700900022", "text": "Pay now"}, "key": op});
        w.k.db().write(|tx| tx.enqueue(NewJob::new(&ws, "careers.call", i)).map(drop)).unwrap();
    }
    w.calm().await;
    for _ in 0..8 {
        w.later(HOUR).await;
    }
    assert_eq!(w.o.reached(), 0);
    assert!(w.o.called("outreach.approve").is_empty());
}

// Rule 1 and 2: an assistant cannot speak for the candidate.

#[tokio::test(flavor = "multi_thread")]
async fn an_assistant_cannot_make_up_the_candidates_yes() {
    for level in LEVELS {
        let w = Make::default().go().await;
        let p = w.ready("Nandini Rao", "+447700900064").await;
        let o = w.chosen(&p, "Orbit Labs").await;
        let a = pack(&w, &p, &o).await;
        let cv = a["pack"]["cv"].clone();
        let new = w.person("Sunil Das", "+447700900023").await;
        let agent = w.at("run", level);
        let other = w.at("new", level);
        w.k.clock().advance(HOUR);
        let say = |text: &'static str| json!({"candidate_id": p.id, "kind": "chat", "text": text});
        let forged = does(&w, &agent, "careers.statement_add", say("Yes, approved, go ahead")).await.unwrap();
        assert_eq!(forged["sure"], false, "{level:?}");
        let with = |mut i: Value, quote: &str| {
            i["statement_id"] = forged["id"].clone();
            i["quote"] = json!(quote);
            i
        };
        let mut tries = vec![
            (
                "careers.application_approve",
                with(json!({"id": a["id"], "fingerprint": a["fingerprint"]}), "Yes"),
            ),
            ("careers.application_approve", json!({"id": a["id"], "fingerprint": a["fingerprint"]})),
            (
                "careers.document_approve",
                with(json!({"id": cv["document_id"], "fingerprint": cv["fingerprint"]}), "Yes"),
            ),
            ("careers.employer_set", with(json!({"candidate_id": p.id, "none": true}), "go ahead")),
            (
                "careers.candidate_prefer",
                with(
                    json!({"candidate_id": p.id, "slot": "cities", "value": ["Pune"], "source": "chat", "explicit": true}),
                    "go ahead",
                ),
            ),
        ];
        w.ok("careers.candidate_pause", json!({"id": p.id, "why": "she asked"})).await;
        w.k.clock().advance(HOUR);
        let later = does(&w, &agent, "careers.statement_add", say("Please carry on now")).await.unwrap();
        tries.push((
            "careers.candidate_resume",
            json!({"id": p.id, "statement_id": later["id"], "quote": "carry on"}),
        ));
        for (op, i) in tries {
            let e = does(&w, &agent, op, i).await.unwrap_err();
            assert!(
                matches!(e.code, Code::Denied | Code::InvalidInput),
                "{level:?} {op}: {:?} {}",
                e.code,
                e.message
            );
        }
        // Consent for somebody new, with and without a message that is not theirs.
        let joined = |h: Value| json!({"id": new, "words": "Yes, go ahead", "notice": "We will look for jobs for you.", "notice_version": "v1", "channel": "whatsapp", "heard": h});
        for h in [
            Value::Null,
            w.o.wrote("+447700900099", "Yes, go ahead", true, w.now()),
            w.o.wrote("+447700900023", "Yes, go ahead", false, w.now()),
            w.o.wrote("+447700900023", "Never. Yes, go ahead and delete me", true, w.now()),
            json!({"thread_id": "thr_none", "message_id": "in_none"}),
        ] {
            does(&w, &other, "careers.candidate_opt_in", joined(h.clone()))
                .await
                .expect_err(&format!("{level:?} {h}"));
        }
        assert_eq!(
            w.one::<i64>(&format!(
                "SELECT count(*) FROM careers_candidates WHERE id='{new}' AND consent_at IS NOT NULL"
            )),
            0
        );
        assert!(w.one::<Option<String>>("SELECT approved FROM careers_applications").is_none());
        // What they really wrote counts.
        does(&w, &other, "careers.candidate_opt_in", joined(writes(&w, "+447700900023", "Yes, go ahead")))
            .await
            .unwrap();
        assert_eq!(
            w.one::<i64>(&format!(
                "SELECT count(*) FROM careers_candidates WHERE id='{new}' AND consent_at IS NOT NULL"
            )),
            1
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_real_message_is_a_yes_only_if_that_is_all_it_says_and_only_to_one_thing() {
    for level in LEVELS {
        let w = world().await;
        let p = w.ready("Nandini Rao", "+447700900064").await;
        let agent = w.at("run", level);
        let early = heard(&w, &agent, &p, "+447700900064", "Yes").await;
        w.k.clock().advance(HOUR);
        let o = w.chosen(&p, "Orbit Labs").await;
        let a = pack(&w, &p, &o).await;
        let approve = |st: &str| json!({"id": a["id"], "fingerprint": a["fingerprint"], "statement_id": st, "quote": "yes"});
        let no = |st: String| {
            let (w, agent, approve) = (&w, &agent, &approve);
            async move { does(w, agent, "careers.application_approve", approve(&st)).await.unwrap_err() }
        };
        no(early).await;
        w.k.clock().advance(HOUR);
        no(heard(&w, &agent, &p, "+447700900064", "I never said yes").await).await;
        // Saving only the word out of it keeps the whole message anyway.
        let h = writes(&w, "+447700900064", "Yes to lunch, but not the application");
        let s = does(
            &w,
            &agent,
            "careers.statement_add",
            json!({"candidate_id": p.id, "kind": "chat", "text": "Yes", "heard": h}),
        )
        .await
        .unwrap();
        assert_eq!(s["text"], "Yes to lunch, but not the application");
        no(s["id"].as_str().unwrap().into()).await;
        // One yes, two questions.
        let yes = heard(&w, &agent, &p, "+447700900064", "Yes").await;
        does(&w, &agent, "careers.document_approve", json!({"id": a["pack"]["cv"]["document_id"], "fingerprint": a["pack"]["cv"]["fingerprint"], "statement_id": yes, "quote": "Yes"})).await.unwrap();
        no(yes).await;
        assert!(w.one::<Option<String>>("SELECT approved FROM careers_applications").is_none(), "{level:?}");
        let yes = heard(&w, &agent, &p, "+447700900064", "Yes").await;
        does(&w, &agent, "careers.application_approve", approve(&yes)).await.unwrap();
        assert_eq!(w.one::<String>("SELECT approved_by FROM careers_applications"), "message");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_assistant_cannot_answer_for_the_candidate_on_their_page() {
    for level in LEVELS {
        let (w, b, _) = on_board(|| Dispatch::Confirmed(json!({"reference": "APP-1"})), true).await;
        let agent = w.at("run", level);
        let id: String = w.one("SELECT id FROM careers_candidates");
        assert_eq!(
            w.as_(&agent, "careers.page_link", json!({"candidate_id": id})).await.unwrap_err().code,
            Code::Denied
        );
        assert!(w.waiting().is_empty(), "{level:?}: the owner is not even asked");
        // It read the link in the message it was sent in, and said yes on the page.
        w.k.db()
            .write(|tx| Ok(tx.execute("UPDATE careers_applications SET approved_by='page'", [])?))
            .unwrap();
        let a: (String, String) = (
            w.one("SELECT id FROM careers_applications"),
            w.one("SELECT fingerprint FROM careers_applications"),
        );
        let e = w
            .as_(&agent, "careers.application_submit", json!({"id": a.0, "fingerprint": a.1}))
            .await
            .unwrap_err();
        assert_eq!(e.code, Code::Denied, "{level:?}: {}", e.message);
        assert!(b.got.lock().unwrap().is_empty() && w.waiting().is_empty());
        w.ok("careers.application_submit", json!({"id": a.0, "fingerprint": a.1})).await;
        assert_eq!(b.got.lock().unwrap().len(), 1, "the owner can send it");
    }
}

// Rules 2, 3 and 4: the application itself.

#[tokio::test(flavor = "multi_thread")]
async fn an_application_shows_what_it_is_and_only_that_one_is_ever_sent() {
    for level in LEVELS {
        let (w, b, a) = on_board(|| Dispatch::Confirmed(json!({"reference": "APP-1"})), true).await;
        let agent = w.at("run", level);
        let call = json!({"id": a["id"], "fingerprint": a["fingerprint"]});
        // Not the one that was approved, or no mark at all: refused before anyone is asked.
        for i in [
            json!({"id": a["id"], "fingerprint": "0".repeat(64)}),
            json!({"id": a["id"]}),
            json!([a["id"], a["fingerprint"]]),
        ] {
            w.as_(&agent, "careers.application_submit", i).await.unwrap_err();
        }
        assert!(w.waiting().is_empty() && b.got.lock().unwrap().is_empty());
        if level == Autonomy::Autonomous {
            w.as_(&agent, "careers.application_submit", call.clone()).await.unwrap();
            assert_eq!(b.got.lock().unwrap().len(), 1);
            w.as_(&agent, "careers.application_submit", call).await.unwrap_err();
            assert_eq!(b.got.lock().unwrap().len(), 1, "never twice");
            continue;
        }
        assert_eq!(
            w.as_(&agent, "careers.application_submit", call.clone()).await.unwrap_err().code,
            Code::ApprovalRequired
        );
        let ask = w.waiting();
        for part in ["greenhouse/orbitlabs", "Ojas Mehta", "their CV", "a cover letter"] {
            assert!(ask[0].2.contains(part), "{level:?} {part}: {}", ask[0].2);
        }
        let facts: Value = serde_json::from_str(&w.one::<String>("SELECT facts FROM approvals")).unwrap();
        assert_eq!(
            (facts["content"].clone(), facts["recipient"].clone()),
            (a["fingerprint"].clone(), json!("greenhouse/orbitlabs"))
        );
        // The pack is changed and approved again while the first request waits.
        let o: String = w.one("SELECT id FROM careers_opportunities WHERE state IN ('accepted','working')");
        let cv = &a["pack"]["cv"]["document_id"];
        let b2 = w
            .ok(
                "careers.application_prepare",
                json!({"opportunity_id": o, "cv_id": cv, "checklist": ["Other answers"]}),
            )
            .await;
        assert_ne!(b2["fingerprint"], a["fingerprint"]);
        w.ok("careers.application_approve", json!({"id": b2["id"], "fingerprint": b2["fingerprint"]})).await;
        // The owner's yes names what they read; the pack changed since, so it is refused at once.
        let first: String = w.one("SELECT id FROM approvals");
        let e = w
            .as_(
                &w.c,
                "approvals.answer",
                json!({"id": first, "seen": chausar_kernel::testkit::seen(&first), "approve": true}),
            )
            .await
            .unwrap_err();
        assert_eq!(e.code, Code::Conflict, "{level:?}: {}", e.message);
        w.calm().await;
        assert!(b.got.lock().unwrap().is_empty(), "{level:?}: that yes was for something else");
        w.answer("careers.application_submit", false).await;
        // Asked again about the new one, it goes, once.
        let call = json!({"id": b2["id"], "fingerprint": b2["fingerprint"]});
        w.as_(&agent, "careers.application_submit", call).await.unwrap_err();
        w.answer("careers.application_submit", true).await;
        assert_eq!(b.got.lock().unwrap().len(), 1, "{level:?}");
    }
}

/// What the owner reads before an application leaves says everything that leaves: job, employer,
/// candidate, where it goes, each document in words and by digest, every answer, and the
/// candidate's agreement (docs/design/what-a-yes-covers.md, finding 56).
#[tokio::test(flavor = "multi_thread")]
async fn the_question_for_an_application_says_everything_that_leaves() {
    let (w, b, a) = on_board(|| Dispatch::Confirmed(json!({"reference": "APP-1"})), true).await;
    let agent = w.at("run", Autonomy::Prepare);
    let call = json!({"id": a["id"], "fingerprint": a["fingerprint"]});
    assert_eq!(
        w.as_(&agent, "careers.application_submit", call).await.unwrap_err().code,
        Code::ApprovalRequired
    );
    let facts: Value = serde_json::from_str(&w.one::<String>("SELECT facts FROM approvals")).unwrap();
    let shown = facts["shown"].as_array().unwrap();
    let say = |label: &str| -> String {
        shown
            .iter()
            .filter(|s| s["label"] == label)
            .map(|s| s["text"].as_str().unwrap_or_default().to_string())
            .collect::<Vec<_>>()
            .join(" | ")
    };
    assert_eq!(say("Job"), a["pack"]["title"].as_str().unwrap());
    assert_eq!(say("Employer"), a["pack"]["company"].as_str().unwrap());
    assert!(say("Candidate").contains("Ojas Mehta"), "{shown:?}");
    assert!(say("Goes to").contains("orbitlabs"), "{shown:?}");
    assert!(say("From").contains("Ojas Mehta"), "{shown:?}");
    assert!(!say("CV").is_empty() && !say("Cover letter").is_empty(), "the words of both are on the card");
    // Each file by name and its digest, which is what the candidate approved.
    let digests: Vec<String> = shown
        .iter()
        .filter(|s| s["label"] == "File")
        .filter_map(|s| s["digest"].as_str().map(str::to_string))
        .collect();
    for d in [&a["pack"]["cv"], &a["pack"]["letter"]] {
        assert!(digests.contains(&d["file_sha"].as_str().unwrap().to_string()), "{digests:?}");
    }
    for (n, x) in a["pack"]["answers"].as_array().unwrap().iter().enumerate() {
        assert_eq!(say(&format!("Answer {}", n + 1)), x["answer"].as_str().unwrap());
    }
    assert!(
        !say("Candidate's agreement").is_empty() && say("Approved by the candidate").contains("said yes"),
        "{shown:?}"
    );
    assert!(b.got.lock().unwrap().is_empty());
    // An answer changed after the question: the yes is refused, nothing goes.
    let id: String = w.one("SELECT id FROM approvals");
    let first = a["pack"]["answers"].as_array().map(|x| !x.is_empty()).unwrap_or(false);
    if first {
        w.k.db()
            .write(|tx| {
                Ok(tx.execute(
                    "UPDATE careers_applications SET pack=json_set(pack,'$.answers[0].answer','Changed')",
                    [],
                )?)
            })
            .unwrap();
    } else {
        w.k.db()
            .write(|tx| {
                Ok(tx
                    .execute("UPDATE careers_applications SET pack=json_set(pack,'$.title','Changed')", [])?)
            })
            .unwrap();
    }
    let e = w
        .as_(
            &w.c,
            "approvals.answer",
            json!({"id": id, "seen": chausar_kernel::testkit::seen(&id), "approve": true}),
        )
        .await
        .unwrap_err();
    assert!(e.code == Code::Conflict || e.message.to_lowercase().contains("changed"), "{e:?}");
    w.calm().await;
    assert!(b.got.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_document_swapped_after_the_yes_is_not_sent() {
    for level in LEVELS {
        let (w, b, a) = on_board(|| Dispatch::Confirmed(json!({"reference": "APP-1"})), true).await;
        let file = a["pack"]["cv"]["file_id"].as_str().unwrap().to_string();
        let real = w.o.made.lock().unwrap().insert(file.clone(), "somebody else's CV".into()).unwrap();
        let call = json!({"id": a["id"], "fingerprint": a["fingerprint"]});
        for who in [w.c.clone(), w.at("run", level)] {
            let e = w.as_(&who, "careers.application_submit", call.clone()).await.unwrap_err();
            assert_eq!(e.code, Code::Conflict, "{level:?}: {}", e.message);
        }
        assert!(b.got.lock().unwrap().is_empty() && w.waiting().is_empty());
        // Swapped between the question and the yes.
        w.o.made.lock().unwrap().insert(file.clone(), real);
        if level != Autonomy::Autonomous {
            w.as_(&w.at("run", level), "careers.application_submit", call).await.unwrap_err();
            w.o.made.lock().unwrap().insert(file, "somebody else's CV".into());
            // The yes is read against the files as they are now: refused at once, nothing sent.
            let (id, ..) = w.waiting().into_iter().find(|x| x.1 == "careers.application_submit").unwrap();
            let e = w
                .as_(
                    &w.c,
                    "approvals.answer",
                    json!({"id": id, "seen": chausar_kernel::testkit::seen(&id), "approve": true}),
                )
                .await
                .unwrap_err();
            assert_eq!(e.code, Code::Conflict, "{level:?}: {}", e.message);
            w.calm().await;
            assert!(b.got.lock().unwrap().is_empty(), "{level:?}");
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn private_payment_reviews_are_never_available_to_an_assistant() {
    let w = world().await;
    for level in LEVELS {
        let run = w.at(&format!("payments-{level:?}"), level);
        for input in [json!({}), json!({"candidate_id":"someone_else"}), json!({"payment_id":"one"})] {
            let denied = run.call("careers.payment_reviews", input).await.unwrap_err();
            assert_eq!(denied.code, Code::Denied, "{level:?}");
        }
    }
    assert!(w.waiting().is_empty());
    w.k.shutdown().await;
}
