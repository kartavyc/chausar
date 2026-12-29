//! Emails to employers and messages to candidates, against the real outreach module. Only the inbox
//! is ours, and it sends nothing.

mod common;
use chausar_kernel::{Code, DAY, MINUTE};
use common::post::Post;
use common::{HOUR, Make, Ready, World};
use serde_json::{Value, json};

const RAVI: &str = "ravi@orbitlabs.example";
const MEERA: &str = "meera@orbitlabs.example";
async fn desk() -> (World, Post) {
    let post = Post::default();
    let w = Make { post: Some(post.clone()), ..Default::default() }.go().await;
    (w, post)
}
async fn approach(w: &World, o: &str, to: &str) -> Value {
    let mut input = start(o, to);
    input["connection_id"] = Value::Null;
    w.ok("careers.approach_start", input).await
}
fn start(o: &str, to: &str) -> Value {
    json!({"opportunity_id": o, "name": "Ravi Menon", "email": to, "connection_id": "con_one", "emails": [
        {"subject": "Product Manager role", "text": "Hello Ravi, I would like to talk about the Product Manager role."},
        {"working_days": 4, "text": "Hello Ravi, did you have a moment to look at my note?"},
        {"working_days": 5, "text": "Hello Ravi, this is my last note about the role."}
    ]})
}
async fn approve(w: &World, id: &str, step: usize) -> Value {
    w.approve_email(&json!(id), step).await
}
/// Time passes and the outreach jobs run. Real seconds are needed because the runner looks once a second.
async fn pass(w: &World, ms: i64) {
    w.later(ms).await;
    tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
    w.calm().await;
}
async fn writing(w: &World, name: &str, phone: &str) -> (Ready, String) {
    let p = w.ready(name, phone).await;
    let o = w.chosen(&p, "Orbit Labs").await;
    let id = if w.one::<i64>("SELECT count(*) FROM connections WHERE connector='gmail'") == 0 {
        "con_one".into()
    } else {
        format!("con_{o}")
    };
    w.bind_mailbox(&o, &id);
    (p, o)
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_024_the_current_employer_is_never_written_to() {
    let (w, post) = desk().await;
    let (p, o) = writing(&w, "Karan Joshi", "+447700900040").await;
    let e = w.no("careers.approach_start", start(&o, "priya@hr.zenith.example")).await;
    assert!(e.message.contains("work"), "one plain line: {e:?}");
    // A role at the employer is never offered.
    let r = w.ok("careers.role_add", json!({"company": "Zenith Corp", "company_domain": "zenith.example", "title": "Product Manager", "city": "Bengaluru", "url": "https://zenith.example/jobs/1", "posted_on": "2026-01-04", "text": "Own billing and payments."})).await;
    let m = w.ok("careers.match", json!({"candidate_id": p.id})).await;
    assert_eq!(m["left_out"]["employer"], 1, "{m}");
    assert_eq!(
        w.no("careers.role_interested", json!({"candidate_id": p.id, "role_id": r["role"]["id"]})).await.code,
        Code::Conflict
    );
    // They move to Orbit Labs after approving an email there: it is stopped before it goes.
    let s = approach(&w, &o, RAVI).await;
    let id = s["id"].as_str().unwrap();
    approve(&w, id, 1).await;
    let said = w.says(&p.id, "I have just joined Orbit Labs").await;
    w.ok("careers.employer_set", json!({"candidate_id": p.id, "domains": [{"domain": "orbitlabs.example", "name": "Orbit Labs"}], "statement_id": said, "quote": "joined Orbit Labs"})).await;
    pass(&w, HOUR).await;
    assert!(post.left(RAVI).is_empty());
    assert_eq!(w.ok("outreach.get", json!({"id": id})).await["state"], "stopped");
    // Outreach knows it too, whatever asks.
    let v = w.ok("outreach.preflight", json!({"channel": "gmail", "to": "someone@orbitlabs.example", "text": "Hello", "purpose": "job_application", "about": {"type": "candidate", "id": p.id}})).await;
    assert_eq!(v["ok"], false, "{v}");
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_025_an_unknown_employer_blocks_sending_and_asks_once() {
    let (w, post) = desk().await;
    let (p, o) = writing(&w, "Rina Paul", "+447700900041").await;
    w.k.db().write(|tx| Ok(tx.execute("DELETE FROM careers_employers", [])?)).unwrap();
    w.k.db().write(|tx| Ok(tx.execute("UPDATE careers_candidates SET employer_none_at=NULL", [])?)).unwrap();
    for _ in 0..3 {
        assert_eq!(w.no("careers.approach_start", start(&o, RAVI)).await.code, Code::NotAllowedNow);
    }
    let q = w.ok("careers.candidate", json!({"id": p.id})).await["questions"].clone();
    let asked: Vec<&Value> = q.as_array().unwrap().iter().filter(|q| q["kind"] == "employer").collect();
    assert_eq!(asked.len(), 1, "{q}");
    // Everything else carries on.
    w.ok("careers.match", json!({"candidate_id": p.id})).await;
    assert!(post.left(RAVI).is_empty());
    let none = w.says(&p.id, "I am not working anywhere now").await;
    w.ok("careers.employer_set", json!({"candidate_id": p.id, "domains": [], "none": true, "statement_id": none, "quote": "not working anywhere"})).await;
    assert_eq!(approach(&w, &o, RAVI).await["state"], "needs_approval");
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_032_an_approved_email_waits_ten_minutes_and_goes_once() {
    let (w, post) = desk().await;
    let (_, o) = writing(&w, "Asha Nair", "+447700900042").await;
    let id = approach(&w, &o, RAVI).await["id"].as_str().unwrap().to_string();
    pass(&w, HOUR).await;
    assert!(post.left(RAVI).is_empty(), "nothing goes without approval");
    approve(&w, &id, 1).await;
    pass(&w, 4 * MINUTE).await;
    assert!(post.left(RAVI).is_empty(), "still time to take it back");
    pass(&w, 7 * MINUTE).await;
    pass(&w, HOUR).await;
    let left = post.left(RAVI);
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].from, "con_one", "from the account that was named");
    assert_eq!(w.one::<i64>("SELECT count(*) FROM careers_sends WHERE provider_id IS NOT NULL"), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_passes_on_a_yes_and_only_a_person_lets_it_go() {
    let post = Post::with_direct_mail();
    let w = Make { post: Some(post.clone()), ..Default::default() }.go().await;
    let (p, o) = writing(&w, "Deepa Roy", "+447700900043").await;
    let s = approach(&w, &o, RAVI).await;
    let run = w.agent("run_d");
    w.ok("careers.run_pin", json!({"run_id": "run_d", "candidate_id": p.id})).await;
    let print = w.ok("outreach.get", json!({"id": s["id"]})).await["steps"][0]["fingerprint"].clone();
    let question = w
        .ok("careers.approach_question", json!({"sequence_id": s["id"], "step": 1, "fingerprint": print}))
        .await;
    let heard = Post::direct_reply(&w.c, &question, "deepa@mail.example", "Yes");
    post.attest(&w.c, heard["message_id"].as_str().unwrap(), "deepa@mail.example");
    let yes = w
        .ok("careers.statement_add", json!({"candidate_id":p.id,"kind":"email","text":"Yes","heard":heard}))
        .await;
    let r = w.as_(&run, "careers.approach_approve", json!({"sequence_id": s["id"], "step": 1, "fingerprint": print, "question_id": question["id"], "statement_id": yes["id"], "quote": "Yes", "heard": heard})).await.unwrap();
    assert_eq!((r["approved"].clone(), r["waiting_for"].clone()), (json!(false), json!("owner")));
    pass(&w, HOUR).await;
    assert!(post.left(RAVI).is_empty());
    assert_eq!(w.todos("release_email").await.len(), 1);
    // The owner lets it go in outreach: the to-do is done, and the email leaves.
    w.ok("outreach.approve", json!({"id": s["id"], "step": "1", "fingerprint": print})).await;
    pass(&w, 11 * MINUTE).await;
    let open: Vec<Value> =
        w.todos("release_email").await.into_iter().filter(|t| t["state"] == "open").collect();
    assert!(open.is_empty(), "{open:?}");
    assert_eq!(post.left(RAVI).len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_033_an_edit_after_approval_needs_a_new_approval() {
    let (w, post) = desk().await;
    let (_, o) = writing(&w, "Kunal Vyas", "+447700900044").await;
    let s = approach(&w, &o, RAVI).await;
    approve(&w, s["id"].as_str().unwrap(), 1).await;
    let before = w.ok("outreach.get", json!({"id": s["id"]})).await;
    w.ok("outreach.revise", json!({"id": s["id"], "step": "1", "subject": "Product Manager role", "text": "Hello Ravi, please call me about the Product Manager role."})).await;
    pass(&w, HOUR).await;
    assert!(post.left(RAVI).is_empty());
    let old = json!({"sequence_id": s["id"], "step": 1, "fingerprint": before["steps"][0]["fingerprint"]});
    w.no("careers.approach_approve", old).await;
    approve(&w, s["id"].as_str().unwrap(), 1).await;
    pass(&w, HOUR).await;
    assert!(post.left(RAVI)[0].text.contains("please call me"));
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_034_a_blocked_domain_is_blocked_for_every_candidate() {
    let (w, post) = desk().await;
    let (_, a) = writing(&w, "Pooja Nanda", "+447700900045").await;
    let q = w.ready("Nikhil Rao", "+447700900046").await;
    let b = w.chosen(&q, "Orbit Labs").await;
    w.bind_mailbox(&b, "con_two");
    w.ok("suppression.add", json!({"value": "@orbitlabs.example", "reason": "They asked us not to write to anyone there.", "source": "Meera"})).await;
    for o in [&a, &b] {
        let mut input = start(o, RAVI);
        if o == &b {
            input["connection_id"] = json!("con_two");
        }
        let e = w.no("careers.approach_start", input).await;
        assert!(!format!("{e:?}").contains("Meera"), "does not say who added it: {e:?}");
    }
    assert!(post.left(RAVI).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_031_a_lost_answer_is_uncertain_and_never_sent_twice() {
    let (w, post) = desk().await;
    let (p, o) = writing(&w, "Tanvi Deo", "+447700900047").await;
    let s = approach(&w, &o, RAVI).await;
    post.loses(true);
    approve(&w, s["id"].as_str().unwrap(), 1).await;
    for _ in 0..4 {
        pass(&w, HOUR).await;
    }
    assert_eq!(post.left(RAVI).len(), 1);
    let r = w.ok("careers.report", json!({"candidate_id": p.id, "in_week_of": w.now()})).await;
    assert_eq!(r["sections"][0]["count"], 0, "not counted as sent until it is known: {r}");
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_038_one_follow_up_after_four_working_days_unless_they_reply() {
    let (w, post) = desk().await;
    let (_, o) = writing(&w, "Gita Shenoy", "+447700900048").await;
    let id = approach(&w, &o, RAVI).await["id"].as_str().unwrap().to_string();
    approve(&w, &id, 1).await;
    pass(&w, 11 * MINUTE).await;
    assert_eq!(post.left(RAVI).len(), 1);
    // Monday's email: nothing until Friday, and not without a second approval.
    for _ in 0..5 {
        pass(&w, DAY).await;
    }
    assert_eq!(post.left(RAVI).len(), 1, "the follow-up needs its own approval");
    approve(&w, &id, 2).await;
    // They answer before it goes.
    let thread = post.left(RAVI)[0].thread.clone();
    post.receive(&w.k, RAVI, Some(&thread), "We would like to speak. Can you do Tuesday?", false);
    for _ in 0..3 {
        pass(&w, DAY).await;
    }
    assert_eq!(post.left(RAVI).len(), 1, "cancelled by the reply");
    assert_eq!(w.ok("careers.opportunity", json!({"id": o})).await["state"], "replied");
    assert_eq!(w.todos("reply").await.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_036_an_out_of_office_note_does_not_undo_a_reply() {
    let (w, post) = desk().await;
    let (p, o) = writing(&w, "Harsh Vora", "+447700900049").await;
    let id = approach(&w, &o, RAVI).await["id"].as_str().unwrap().to_string();
    approve(&w, &id, 1).await;
    pass(&w, 11 * MINUTE).await;
    let thread = post.left(RAVI)[0].thread.clone();
    post.receive(&w.k, RAVI, Some(&thread), "We would like to speak, can you do Tuesday?", false);
    pass(&w, HOUR).await;
    post.receive(&w.k, RAVI, Some(&thread), "I am out of office until Monday.", true);
    pass(&w, HOUR).await;
    assert_eq!(w.ok("careers.opportunity", json!({"id": o})).await["state"], "replied");
    assert_eq!(w.todos("reply").await.len(), 1);
    assert_eq!(w.stage(&p.id).await, "replied");
    assert_eq!(w.one::<i64>("SELECT count(*) FROM careers_replies"), 1);
    // The second one was known for what it is, and not only ignored because an answer had come.
    let kinds: String =
        w.one("SELECT group_concat(kind) FROM (SELECT kind FROM outreach_replies ORDER BY received_at)");
    assert_eq!(kinds, "reply,auto");
    // And alone it is no answer: the role waits on, and nobody is told that somebody wrote back.
    let (q, o2) = writing(&w, "Isha Menon", "+447700900050").await;
    let id = approach(&w, &o2, MEERA).await["id"].as_str().unwrap().to_string();
    approve(&w, &id, 1).await;
    pass(&w, 11 * MINUTE).await;
    let thread = post.left(MEERA)[0].thread.clone();
    post.receive(&w.k, MEERA, Some(&thread), "I am out of office until Monday.", true);
    pass(&w, HOUR).await;
    assert_ne!(w.ok("careers.opportunity", json!({"id": o2})).await["state"], "replied");
    assert_ne!(w.stage(&q.id).await, "replied");
    assert_eq!(w.one::<i64>("SELECT count(*) FROM careers_replies"), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_039_three_emails_then_sixty_days_of_rest_then_eligible_again() {
    let (w, post) = desk().await;
    let (_, o) = writing(&w, "Farah Ali", "+447700900050").await;
    let id = approach(&w, &o, RAVI).await["id"].as_str().unwrap().to_string();
    for step in 1..=3 {
        approve(&w, &id, step).await;
        for _ in 0..9 {
            pass(&w, DAY).await;
            if post.left(RAVI).len() == step {
                break;
            }
        }
        assert_eq!(post.left(RAVI).len(), step, "email {step}");
    }
    let state = || w.one::<String>("SELECT state FROM careers_opportunities");
    assert_eq!(state(), "working");
    for _ in 0..8 {
        pass(&w, DAY).await;
    }
    assert_eq!(state(), "resting");
    assert_eq!(w.todos("second_contact").await.len(), 1);
    assert_eq!(post.left(RAVI).len(), 3);
    w.no("careers.approach_start", start(&o, RAVI)).await;
    let wake = w.one::<i64>("SELECT eligible_after FROM careers_opportunities");
    w.later(wake - w.now() - 1).await;
    assert_eq!(state(), "resting");
    w.later(2).await;
    assert_eq!(state(), "eligible");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_from_an_employer_closes_the_role_and_is_told_to_the_owner() {
    let (w, post) = desk().await;
    let (_, o) = writing(&w, "Lata Menon", "+447700900051").await;
    let id = approach(&w, &o, RAVI).await["id"].as_str().unwrap().to_string();
    approve(&w, &id, 1).await;
    pass(&w, 11 * MINUTE).await;
    let thread = post.left(RAVI)[0].thread.clone();
    post.receive(&w.k, RAVI, Some(&thread), "Please stop emailing me. Remove me from your list.", false);
    pass(&w, HOUR).await;
    assert_eq!(w.ok("careers.opportunity", json!({"id": o})).await["state"], "closed");
    assert_eq!(w.flags("complaint").await.len(), 1);
    let blocked = w.ok("suppression.check", json!({"addresses": [RAVI]})).await;
    assert!(blocked.to_string().contains("true"), "{blocked}");
}

#[tokio::test(flavor = "multi_thread")]
async fn messages_to_a_candidate_need_their_yes_and_stop_at_their_no() {
    let (w, post) = desk().await;
    w.ok(
        "careers.text_save",
        json!({"kind": "nudge_opted_in", "text": "Could you check your profile, {name}?"}),
    )
    .await;
    let id = w.person("Vani Rao", "+447700900052").await;
    w.opt_in(&id).await;
    w.calm().await;
    w.later(73 * HOUR).await;
    assert_eq!(post.left("+447700900052").len(), 1, "{:?}", post.0.lock().unwrap().held);
    w.ok("careers.candidate_opt_out", json!({"id": id, "why": "STOP"})).await;
    w.calm().await;
    for _ in 0..5 {
        w.later(DAY).await;
    }
    assert_eq!(post.left("+447700900052").len(), 1);
    let v = w
        .ok(
            "consent.check",
            json!({"about": {"type": "candidate", "id": id}, "purpose": "service", "channel": "whatsapp"}),
        )
        .await;
    assert_eq!(v["allowed"], false);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_number_needs_its_own_yes() {
    let (w, post) = desk().await;
    w.ok(
        "careers.text_save",
        json!({"kind": "nudge_opted_in", "text": "Could you check your profile, {name}?"}),
    )
    .await;
    let id = w.person("Esha Roy", "+447700900053").await;
    w.opt_in(&id).await;
    w.ok("careers.candidate_contact_set", json!({"id": id, "phone": "+447700900054"})).await;
    w.calm().await;
    w.later(73 * HOUR).await;
    assert!(post.left("+447700900054").is_empty(), "nobody at that number has agreed");
    assert!(post.left("+447700900053").is_empty());
    w.opt_in(&id).await;
    w.later(73 * HOUR).await;
    assert_eq!(post.left("+447700900054").len(), 1, "{:?}", post.0.lock().unwrap().held);
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_049_how_did_you_get_my_email_is_a_complaint_and_a_stop() {
    let (w, post) = desk().await;
    // Neutral, and the owner's own words: no company named, nothing said about the person.
    w.ok("careers.text_save", json!({"kind": "contact_declined", "text": "Hello {name}, one company asked us not to write to them again, so we have stopped."})).await;
    let (p, o) = writing(&w, "Uma Iyer", "+447700900049").await;
    let id = approach(&w, &o, RAVI).await["id"].as_str().unwrap().to_string();
    for step in 1..=3 {
        approve(&w, &id, step).await;
    }
    pass(&w, 11 * MINUTE).await;
    assert_eq!(post.left(RAVI).len(), 1);
    // A member already asking for an update can receive the neutral answer
    // while the complaint breaker blocks new conversations.
    post.receive(&w.k, "+447700900049", None, "Any updates?", false);
    w.calm().await;
    let thread = post.left(RAVI)[0].thread.clone();
    post.receive(&w.k, RAVI, Some(&thread), "How did you get my email? Stop contacting me.", false);
    pass(&w, HOUR).await;
    assert_eq!(w.ok("careers.opportunity", json!({"id": o})).await["state"], "closed");
    assert_eq!(w.flags("complaint").await.len(), 1, "the owner is told");
    let blocked = w.ok("suppression.check", json!({"addresses": [RAVI]})).await;
    assert!(blocked.to_string().contains("true"), "{blocked}");
    let health = w.ok("outreach.health", json!({})).await;
    assert_eq!(health["complained"], 1, "{health}");
    assert_eq!(health["breaker"]["state"], "open", "{health}");
    let check = w.ok("outreach.preflight", json!({"channel": "gmail", "to": MEERA, "text": "Hello", "purpose": "job_application", "about": {"type": "candidate", "id": p.id}})).await;
    assert!(check["blocks"].as_array().unwrap().iter().any(|b| b["code"] == "breaker_open"), "{check}");
    // The two follow-ups were approved already, and still never go.
    for _ in 0..12 {
        pass(&w, DAY).await;
    }
    assert_eq!(post.left(RAVI).len(), 1);
    let told = post.left("+447700900049");
    assert_eq!(told.len(), 1, "{:?}", post.0.lock().unwrap().held);
    assert!(
        told[0].text.contains("asked us not to write") && !told[0].text.contains("Orbit"),
        "{}",
        told[0].text
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_059_follow_ups_approved_together_are_cancelled_by_a_reply() {
    let (w, post) = desk().await;
    let (_, o) = writing(&w, "Neha Das", "+447700900059").await;
    let id = approach(&w, &o, RAVI).await["id"].as_str().unwrap().to_string();
    for step in 1..=3 {
        approve(&w, &id, step).await;
    }
    pass(&w, 11 * MINUTE).await;
    assert_eq!(post.left(RAVI).len(), 1);
    let thread = post.left(RAVI)[0].thread.clone();
    post.receive(&w.k, RAVI, Some(&thread), "Thanks, we will look at it this week.", false);
    pass(&w, HOUR).await;
    for _ in 0..14 {
        pass(&w, DAY).await;
    }
    assert_eq!(post.left(RAVI).len(), 1, "emails 2 and 3 were approved and still never went");
    let s = w.ok("outreach.get", json!({"id": id})).await;
    assert!(s["steps"].as_array().unwrap()[1..].iter().all(|x| x["state"] != "sent"), "{s}");
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_051_two_hard_bounces_stop_sending_for_everybody_until_a_person_says() {
    let (w, post) = desk().await;
    let mut seqs = vec![];
    for (n, (name, phone)) in
        [("Ira Sen", "+447700900151"), ("Jai Bose", "+447700900152"), ("Kiran Pal", "+447700900153")]
            .iter()
            .enumerate()
    {
        let (_, o) = writing(&w, name, phone).await;
        let to = format!("person{n}@orbitlabs.example");
        let id = approach(&w, &o, &to).await["id"].as_str().unwrap().to_string();
        seqs.push((id, to));
    }
    for (id, to) in &seqs[..2] {
        approve(&w, id, 1).await;
        pass(&w, 11 * MINUTE).await;
        assert_eq!(post.left(to).len(), 1);
        post.receive(
            &w.k,
            "MAILER-DAEMON@mx.example",
            None,
            &format!("550 5.1.1 <{to}>: user unknown\nFinal-Recipient: rfc822; {to}"),
            false,
        );
        pass(&w, MINUTE).await;
    }
    let h = w.ok("outreach.health", json!({})).await;
    assert_eq!(h["breaker"]["state"], "open", "{h}");
    let f = w.flags("sending").await;
    assert_eq!(f.len(), 1, "the owner is told once: {f:?}");
    // Somebody else's approved email waits.
    let (id, to) = &seqs[2];
    approve(&w, id, 1).await;
    pass(&w, HOUR).await;
    assert!(post.left(to).is_empty(), "nothing leaves for anybody");
    // An assistant cannot switch it back on; the owner can.
    assert!(w.as_(&w.agent("r"), "outreach.switch_on", json!({})).await.is_err());
    w.ok("outreach.switch_on", json!({})).await;
    pass(&w, HOUR).await;
    assert_eq!(post.left(to).len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_035_a_reply_that_fits_two_candidates_is_given_to_neither() {
    // Under the same subject outreach sees that it may be an answer. Under another one nothing ties
    // it to an email of ours, and it must not lie in the inbox unseen.
    for subject in [Some("Re: Product Manager role"), Some("Thursday?"), None] {
        let (w, post) = desk().await;
        let (a, oa) = writing(&w, "Pooja Nanda", "+447700900135").await;
        let (b, ob) = writing(&w, "Nikhil Rao", "+447700900136").await;
        for (o, to) in [(&oa, RAVI), (&ob, "sunil@orbitlabs.example")] {
            let id = approach(&w, o, to).await["id"].as_str().unwrap().to_string();
            approve(&w, &id, 1).await;
            pass(&w, 11 * MINUTE).await;
            assert_eq!(post.left(to).len(), 1);
        }
        w.o.forget();
        // A colleague answers in a conversation of her own.
        post.receive_about(
            &w.k,
            MEERA,
            None,
            subject,
            "We would like to meet your candidate. Is Thursday fine?",
            false,
        );
        // Somebody at no employer we wrote to raises no question.
        post.receive_about(&w.k, "kim@plain.example", None, Some("Hello"), "Are you free?", false);
        pass(&w, HOUR).await;
        let f = w.flags("reply_match").await;
        assert_eq!(f.len(), 1, "{subject:?}: {f:?}");
        let says = f[0]["summary"].as_str().unwrap();
        assert!(
            says.contains("Pooja Nanda") && says.contains("Nikhil Rao") && says.contains("Orbit Labs"),
            "{says}"
        );
        assert!(f[0]["candidate_id"].is_null(), "on nobody's case");
        for (p, o) in [(&a, &oa), (&b, &ob)] {
            assert_ne!(w.ok("careers.opportunity", json!({"id": o})).await["state"], "replied");
            assert_ne!(w.stage(&p.id).await, "replied");
        }
        assert!(w.todos("reply").await.is_empty(), "nobody is told");
        assert_eq!(w.one::<i64>("SELECT count(*) FROM careers_replies"), 0);
        // A person says whose it is. Only then is it hers, and only hers.
        let all = w.ok("careers.replies_unplaced", json!({})).await;
        assert_eq!(all[0]["maybe"].as_array().unwrap().len(), 2, "{all}");
        assert_eq!(all[0]["said"][0], "We would like to meet your candidate. Is Thursday fine?");
        let is = json!({"message_id": all[0]["message_id"], "opportunity_id": oa});
        w.ok("careers.access_save", json!({"agent_id": "agt_helper", "everyone": true})).await;
        let free = w.at("run_free", chausar_kernel::Autonomy::Autonomous);
        assert_eq!(w.as_(&free, "careers.reply_is", is.clone()).await.unwrap_err().code, Code::Denied);
        w.ok("careers.reply_is", is).await;
        pass(&w, HOUR).await;
        assert!(w.flags("reply_match").await.is_empty());
        assert_eq!(w.ok("careers.opportunity", json!({"id": oa})).await["state"], "replied", "{subject:?}");
        assert_ne!(w.ok("careers.opportunity", json!({"id": ob})).await["state"], "replied");
        assert_eq!(w.todos("reply").await.len(), 1);
        assert_eq!(w.ok("careers.replies_unplaced", json!({})).await, json!([]));
    }
}
