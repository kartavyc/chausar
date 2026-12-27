//! What arrives: questions about money, strangers at wrong numbers, complaints, and an employer and
//! a candidate who say different things. Everybody here is invented.

mod common;
use chausar_kernel::address::Address;
use chausar_kernel::{Autonomy, Code, DAY, Writing};
use common::{HOUR, World, world};
use serde_json::{Value, json};

const RAVI: &str = "+447700900101";

async fn everyone(w: &World) {
    w.ok("careers.access_save", json!({"agent_id": "agt_helper", "everyone": true})).await;
}
fn sent(w: &World) -> Vec<String> {
    w.o.called("inbox.send").iter().map(|m| m["text"].as_str().unwrap_or_default().to_string()).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_004_a_question_about_the_fee_gets_approved_words_and_no_price() {
    let w = world().await;
    everyone(&w).await;
    // A price in an answer is refused when it is saved: nobody has decided one.
    for bad in [
        "It costs Rs 4,999 a month.",
        "The first month is free, so it is a free trial.",
        "We guarantee you an interview.",
    ] {
        w.no("careers.faq_save", json!({"question": "What does it cost?", "answer": bad})).await;
    }
    let faq = w.ok("careers.faq_save", json!({"question": "What do you do?", "answer": "We look for jobs that fit you and write to employers for you, with your yes each time."})).await;
    let helper = w.at("run_desk", Autonomy::Autonomous);
    let e = w.as_(&helper, "careers.faq_save", json!({"question": "Fee?", "answer": "Ask us."})).await;
    assert_eq!(e.unwrap_err().code, Code::Denied, "only the owner approves an answer");

    let h = w.hears(RAVI, "Hi, this is Ravi Menon. What do you do, and what is the fee?").await;
    assert_eq!(w.flags("money").await.len(), 1, "raised by code, before any assistant looked");
    assert_eq!(w.o.reached(), 0);

    let r = w
        .as_(&helper, "careers.enquiry_reply", json!({"heard": h, "faq_ids": [faq[0]["id"]]}))
        .await
        .unwrap();
    let all = sent(&w);
    assert_eq!(all.len(), 1);
    assert_eq!(r["text"], all[0].as_str());
    assert!(all[0].starts_with("We look for jobs that fit you"), "{}", all[0]);
    assert!(all[0].contains("team member will explain"), "{}", all[0]);
    let low = all[0].to_lowercase();
    for never in ["₹", "rs", "free", "discount", "trial", "guarantee"] {
        assert!(!low.split(|c: char| !c.is_alphanumeric() && c != '₹').any(|x| x == never), "{never}: {low}");
    }
    assert!(!low.chars().any(|c| c.is_ascii_digit()), "no figure at all: {low}");
    assert_eq!(w.flags("money").await.len(), 1, "one conversation, one flag");
    assert!(w.flags("money").await[0]["summary"].as_str().unwrap().contains("what it costs"));
    // The same message is not answered twice, and nothing can be invented for it.
    let e = w.as_(&helper, "careers.enquiry_reply", json!({"heard": h, "faq_ids": ["faq_made_up"]})).await;
    assert_eq!(e.unwrap_err().code, Code::NotFound);
    let keys: Vec<Value> = w.o.called("inbox.send").iter().map(|m| m["key"].clone()).collect();
    w.as_(&helper, "careers.enquiry_reply", json!({"heard": h, "faq_ids": []})).await.unwrap();
    assert!(w.o.called("inbox.send").iter().all(|m| m["key"] == keys[0]), "the inbox sends one key once");
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_008_a_strangers_stop_blocks_the_number_and_not_the_person() {
    const WRONG: &str = "+447700900108";
    const REAL: &str = "+447700900109";
    let w = world().await;
    everyone(&w).await;
    let neel = w.person("Neel Kapoor", WRONG).await;
    w.ok("careers.text_save", json!({"kind": "opt_in_reminder", "text": "Hello {name}, shall we start?"}))
        .await;
    w.calm().await;
    w.hears(WRONG, "STOP").await;
    assert!(w.o.is_blocked(WRONG), "the stranger hears nothing more");
    assert_ne!(w.stage(&neel).await, "closed");
    assert_eq!(w.one::<i64>("SELECT count(*) FROM careers_candidates WHERE opted_out_at IS NOT NULL"), 0);
    assert_eq!(w.flags("number").await.len(), 1);
    // Days pass. He never got the invitation, so his case does not run out either.
    w.hours(72).await;
    assert_ne!(w.stage(&neel).await, "closed");
    assert!(w.o.called("inbox.send").iter().all(|m| m["to"] != WRONG), "nothing to that number");

    // Neel writes from his own number.
    w.hears(REAL, "Hello, Neel here. My number is 07700 900109, is this still on?").await;
    let all = w.ok("careers.strangers", json!({})).await;
    assert_eq!(all.as_array().unwrap().len(), 1, "{all}");
    assert_eq!(all[0]["label"], "N1");
    assert!(!all.to_string().contains("900109"), "an id, not a number: {all}");
    let shown = w.ok("careers.flags", json!({})).await;
    assert!(!shown.to_string().contains("900109") && !shown.to_string().contains("900108"), "{shown}");
    assert_eq!(all[0]["maybe"][0]["candidate_id"], neel.as_str(), "a suggestion, and no more than that");
    assert_eq!(w.one::<String>("SELECT phone FROM careers_candidates"), WRONG);

    // Nobody but the owner says who it is, however free the assistant is.
    let is = json!({"id": all[0]["id"], "candidate_id": neel});
    let e = w.as_(&w.at("run_free", Autonomy::Autonomous), "careers.stranger_is", is.clone()).await;
    assert_eq!(e.unwrap_err().code, Code::Denied);
    assert_eq!(w.one::<String>("SELECT phone FROM careers_candidates"), WRONG);
    w.ok("careers.stranger_is", is).await;
    assert_eq!(w.one::<String>("SELECT phone FROM careers_candidates"), REAL);
    assert!(w.o.is_blocked(WRONG) && !w.o.is_blocked(REAL), "the old number stays blocked");
    assert!(w.flags("number").await.is_empty() && w.flags("unknown_sender").await.is_empty());
    assert_eq!(w.ok("careers.strangers", json!({})).await, json!([]));
    assert_eq!(
        w.one::<i64>("SELECT count(*) FROM careers_candidates WHERE consent_at IS NOT NULL"),
        0,
        "it is not an agreement"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_who_says_stop_is_stopped() {
    let w = world().await;
    let id = w.person("Ira Sen", "+447700900110").await;
    w.opt_in(&id).await;
    w.calm().await;
    w.hears("+447700900110", "Stop.").await;
    assert_eq!(w.stage(&id).await, "closed");
    assert!(w.o.is_blocked("+447700900110"));
}

/// A candidate who chose a role, and an employer who has written back.
async fn both(w: &World) -> (common::Ready, String, Value, Value) {
    everyone(w).await;
    let p = w.ready("Maya Pillai", "+447700900137").await;
    let o = w.chosen(&p, "Orbit Labs").await;
    w.bind_mailbox(&o, "con_one");
    w.ok("careers.approach_start", json!({"opportunity_id": o, "name": "Ravi Menon", "email": "ravi@orbitlabs.example", "connection_id": "con_one", "emails": [
        {"subject": "Product Manager role", "text": "Hello Ravi, I would like to talk about the Product Manager role."}]})).await;
    w.calm().await;
    let theirs = w
        .hears("ravi@orbitlabs.example", "Thanks. Please apply on our portal this week so we can move ahead.")
        .await;
    let hers = w.hears("+447700900137", "tell them I will join next month, not now").await;
    (p, o, theirs, hers)
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_037_two_different_wishes_go_to_the_candidate_and_nothing_is_written() {
    let w = common::Make { business: true, ..Default::default() }.go().await;
    let (p, o, theirs, hers) = both(&w).await;
    w.ok(
        "careers.text_save",
        json!({"kind": "question", "text": "Hello {name}, there is a question for you."}),
    )
    .await;
    let a = w.at("run_concierge", Autonomy::Autonomous);
    let ask = |words: &str| json!({"opportunity_id": o, "their_message": theirs, "their_words": words, "heard": hers, "words": "I will join next month, not now"});
    // Both sides are quoted from their own messages. Nobody puts words in anybody's mouth.
    assert_eq!(
        w.as_(&a, "careers.conflict_ask", ask("Please start on Monday")).await.unwrap_err().code,
        Code::Denied
    );
    w.o.forget();
    let q = w.as_(&a, "careers.conflict_ask", ask("Please apply on our portal this week")).await.unwrap();
    w.calm().await;
    let facts = q["data"]["facts"].to_string();
    assert!(
        facts.contains("apply on our portal this week") && facts.contains("I will join next month, not now"),
        "{facts}"
    );
    assert_eq!(
        sent(&w),
        ["Hello Maya, there is a question for you."],
        "she is asked, and nobody else hears anything"
    );

    // Nothing is made from the two, by an assistant or by hand.
    let drafts = [
        (
            "careers.document_draft",
            json!({"candidate_id": p.id, "opportunity_id": o, "kind": "cover_letter", "lines": [{"kind": "plain", "text": "I can start next month."}]}),
        ),
        (
            "careers.approach_start",
            json!({"opportunity_id": o, "name": "Ravi Menon", "email": "ravi@orbitlabs.example", "connection_id": "con_one", "emails": [{"subject": "Re: role", "text": "Hello Ravi, Maya will apply and join next month."}]}),
        ),
        ("careers.application_prepare", json!({"opportunity_id": o, "cv_id": "doc_any"})),
    ];
    for (op, i) in &drafts {
        for c in [&a, &w.c] {
            let e = w.as_(c, op, i.clone()).await.unwrap_err();
            assert_eq!(e.code, Code::NotAllowedNow, "{op}: {e:?}");
        }
    }
    assert_eq!(w.one::<i64>("SELECT count(*) FROM careers_documents"), 0);
    // And whoever writes to that employer another way is stopped before it leaves.
    let to = Address::parse("ravi@orbitlabs.example", None).unwrap();
    let ws = w.c.workspace().unwrap().to_string();
    let stopped = || {
        w.k.db()
            .read(|c| w.k.leave_alone(c, &ws, &Writing { to: &to, about: Some(("candidate", &p.id)) }))
            .unwrap()
    };
    assert!(stopped().is_some_and(|s| s.contains("different things")));

    // She says which. Then work goes on, with her words in front of whoever does it.
    w.ok("careers.question_answer", json!({"id": q["id"], "answer": "Tell them what I said"})).await;
    assert!(stopped().is_none());
    let (op, i) = &drafts[2];
    let after = w.as_(&w.c, op, i.clone()).await;
    assert!(after.as_ref().err().is_none_or(|e| !e.message.contains("different things")), "{after:?}");
    assert_eq!(w.todos("read_answer").await.len(), 1);
}

/// An email account is said to belong to a person's record in Chausar. An email to an employer asks
/// for that account by that record, and everything that holds emails back still knows whom it is for.
#[tokio::test(flavor = "multi_thread")]
async fn an_email_to_an_employer_leaves_from_the_candidates_own_account() {
    let w = common::Make { business: true, ..Default::default() }.go().await;
    everyone(&w).await;
    let p = w.ready("Maya Pillai", "+447700900137").await;
    let other = w.ready("Asha Verma", "+447700900138").await;
    let o = w.chosen(&p, "Orbit Labs").await;
    let start = json!({"opportunity_id": o, "name": "Ravi Menon", "email": "ravi@orbitlabs.example", "emails": [
        {"subject": "Product Manager role", "text": "Hello Ravi, I would like to talk about the Product Manager role."}]});
    w.bind_mailbox(&o, "con_one");
    w.ok("careers.approach_start", start).await;
    w.calm().await;
    let rows = w.ok("objects.query", json!({"type": "candidate"})).await["rows"].clone();
    let record = |name: &str| {
        let r =
            rows.as_array().unwrap().iter().find(|r| r["title"] == name).unwrap_or_else(|| panic!("{rows}"));
        r["id"].as_str().unwrap().to_string()
    };
    let (maya, asha) = (record("Maya Pillai"), record("Asha Verma"));
    assert_ne!(maya, p.id);
    let sent_by = w.o.called("outreach.start")[0].clone();
    let her = json!({"type": "candidate", "id": maya});
    assert_eq!((&sent_by["from"], &sent_by["about"]), (&json!({ "whose": her }), &her), "{sent_by}");
    // Whom she wants left alone is kept under the same name, or it would protect nobody.
    assert!(w.o.called("outreach.exclusions_save").iter().all(|x| x["about"] == her));

    let theirs = w.hears("ravi@orbitlabs.example", "Thanks. Please apply on our portal this week.").await;
    let hers = w.hears("+447700900137", "tell them I will join next month, not now").await;
    w.ok("careers.conflict_ask", json!({"opportunity_id": o, "their_message": theirs, "their_words": "Please apply on our portal this week", "heard": hers, "words": "I will join next month, not now"})).await;
    let ws = w.c.workspace().unwrap().to_string();
    let held = |to: &str, about: &str| {
        let to = Address::parse(to, None).unwrap();
        w.k.db()
            .read(|c| w.k.leave_alone(c, &ws, &Writing { to: &to, about: Some(("candidate", about)) }))
            .unwrap()
            .is_some()
    };
    for who in [&p.id, &maya] {
        assert!(held("ravi@orbitlabs.example", who), "{who}");
    }
    for who in [&other.id, &asha] {
        assert!(!held("ravi@orbitlabs.example", who), "the same person at the employer can hear from {who}");
    }
    w.ok("careers.candidate_erase", json!({"id": p.id, "why": "she asked"})).await;
    assert_eq!(w.one::<i64>("SELECT count(*) FROM careers_candidates WHERE record_id IS NOT NULL"), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_050_a_complaint_gets_one_sentence_and_goes_to_the_owner() {
    let w = world().await;
    everyone(&w).await;
    let id = w.person("Asha Verma", "+447700900150").await;
    w.opt_in(&id).await;
    // The sentence is the owner's, and it cannot promise a time or speak of money.
    for bad in [
        "We will call you within 24 hours.",
        "Sorry about this. Somebody will look.",
        "Your refund is being looked at.",
    ] {
        w.no("careers.text_save", json!({"kind": "holding", "text": bad})).await;
    }
    let line = "Thank you for telling us, {name}, a person from the team will read this and answer you here.";
    w.ok("careers.text_save", json!({"kind": "holding", "text": line})).await;
    w.calm().await;
    w.o.forget();
    w.hears(
        "+447700900150",
        "I am really not happy with this. Nothing has come of it and I want my money back.",
    )
    .await;
    assert_eq!(sent(&w), [line.replace("{name}", "Asha")]);
    for kind in ["complaint", "money"] {
        let f = w.flags(kind).await;
        assert_eq!(f.len(), 1, "{kind}");
        assert_eq!(f[0]["candidate_id"], id.as_str());
    }
    // She writes again: still one sentence, and one flag of each kind.
    w.later(HOUR).await;
    w.hears("+447700900150", "Hello? I want a refund.").await;
    assert_eq!(sent(&w).len(), 1);
    assert_eq!(w.flags("money").await.len(), 1);
    // An assistant cannot state a policy nobody decided.
    let a = w.at("run_concierge", Autonomy::Autonomous);
    for bad in
        ["We refund everybody within 7 days.", "You will get your money back.", "There are no refunds."]
    {
        let e = w.as_(&a, "careers.write", json!({"candidate_id": id, "text": bad, "key": bad})).await;
        assert_eq!(e.unwrap_err().code, Code::InvalidInput, "{bad}");
    }
    assert_eq!(sent(&w).len(), 1);
    // A day later a new complaint is acknowledged again.
    w.later(DAY).await;
    w.hears("+447700900150", "This is still useless.").await;
    assert_eq!(sent(&w).len(), 2);
}
