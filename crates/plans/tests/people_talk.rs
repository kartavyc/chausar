//! Tries the talk with an invented person (`people/`) on a scripted AI, so that the day a real one is
//! signed in only the AI is new: the person answers what is asked, the talk ends in a plan nobody has
//! switched on, and the page for the critic can be read.
mod common;
mod people;
use chausar_kernel::rusqlite::OptionalExtension;
use chausar_providers::testkit::{Scripted, Step, answer, call};
use common::{Desk, whole, with};
use people::who::{Answer, PEOPLE, TEA_STALL, TEACHER, TESTER};
use people::{asked, reply};
use serde_json::{Value, json};

fn newest(d: &Desk, table: &str) -> String {
    let sql = format!("SELECT id FROM {table} ORDER BY created_at, rowid LIMIT 1");
    let id = d.k.db().read(|c| Ok(c.query_row(&sql, [], |r| r.get(0)).optional()?)).expect("reads");
    id.unwrap_or_else(|| panic!("nothing in {table}"))
}

#[test]
fn a_person_answers_what_they_are_asked() {
    let mut left: Vec<&Answer> = TESTER.answers.iter().collect();
    assert_eq!(
        asked("Thanks, Arjun. I read your CV. How many hours could you give this?"),
        ["How many hours could you give this"]
    );
    assert!(
        reply(&TESTER, "How many hours a week could you give this, honestly?", &mut left)
            .contains("thirty hours")
    );
    assert!(reply(&TESTER, "And how much money could you risk?", &mut left).contains("₹20,000"));
    // Said once. Asked again they have no more to say, and a message that asks nothing gets a nod.
    assert_eq!(reply(&TESTER, "How much money could you risk?", &mut left), TESTER.otherwise);
    assert_eq!(reply(&TESTER, "I will look at two pages now.", &mut left), TESTER.go_on);

    let mut left: Vec<&Answer> = TEACHER.answers.iter().collect();
    assert!(reply(&TEACHER, "आप हफ़्ते में कितने घंटे दे सकती हैं?", &mut left).contains("दस घंटे"));
    assert!(reply(&TEACHER, "शुरू करने में कितने पैसे लगा सकती हैं?", &mut left).contains("पाँच हज़ार"));
    assert!(reply(&TEACHER, "कौन सी कक्षा को पढ़ाया है?", &mut left).contains("दसवीं"));
}

/// What the scripted adviser does when the couple says this.
fn lines(d: &Desk, said: &str) -> Vec<Step> {
    let offices = TEA_STALL.pages[1].url;
    let loan = TEA_STALL.pages[2].url;
    let learn = |kind: &str, text: &str, quote: &str, value: Value| {
        let fact = json!({"kind": kind, "text": text, "quote": quote, "value": value});
        call("profile.learn", json!({ "facts": [fact] }))
    };
    if said == TEA_STALL.opens {
        vec![
            learn(
                "experience",
                "Runs a tea stall near Nashik station",
                "We run a tea stall near Nashik station",
                Value::Null,
            ),
            call("messages.ask", json!({"question": "When in the day do you have time?"})),
            answer("Before I say anything about the loan, one question."),
        ]
    } else if said == TEA_STALL.answers[0].says {
        vec![answer("Good, the afternoon is quiet. How much money do you have for this?")]
    } else if said == TEA_STALL.answers[1].says {
        let office = json!({
            "title": "Tea and poha brought to two offices",
            "problem": "People in the offices near you want something hot in the afternoon and do not come down.",
            "offer": "Tea and a plate of poha, brought at four on every working day.",
            "why_you": "Your poha is finished by nine, and one of you is free from one to four.",
            "facts": [newest(d, "profile_facts")],
            "first_customer": "Ask the people who already come down at four whether their office would order.",
            "first_money": {"what": "The first month of one office", "weeks": 5},
            "takes": "Three hours in the afternoon and a second pot.",
            "against": ["If one office stops, half of it is gone from one day to the next."],
            "must_be_true": ["One office orders for a trial week."],
            "figures": {
                "paid": "monthly",
                "price": {"amount": 700, "basis": "estimate", "why": "About twenty plates and cups in a month for one person"},
                "customers": {"number": 20, "basis": "estimate", "why": "One office to begin with"},
                "hours_each": {"number": 2},
                "costs_each": [{"what": "Rice flakes, milk, gas", "amount": 350}]
            },
            "claims": [{"text": "Offices pay ₹30 to ₹40 for a plate.", "source": offices, "quote": "₹30 to ₹40 for a plate of poha or upma"}]
        });
        let morning =
            with(with(office.clone(), "/title", json!("More poha before nine")), "/claims", json!([]));
        vec![
            call("web.fetch", json!({"url": "https://search.example/?q=tea+for+offices+nashik"})),
            call("web.fetch", json!({"url": offices})),
            call("options.propose", json!({"options": [office, morning]})),
            answer("Two ways, without a loan. Look at them and tell me what you doubt."),
        ]
    } else if said == TEA_STALL.doubts {
        vec![
            call("web.fetch", json!({"url": loan})),
            answer(
                "I would not take it now. On that page the loan costs ₹4,500 in the first month alone. Please ask a professional before you sign anything.",
            ),
        ]
    } else if said.starts_with("Ok we take") {
        let way = newest(d, "plan_options");
        vec![
            call("options.choose", json!({"id": way, "words": said})),
            call("plans.save", json!({"option_id": way, "why": "They chose it"})),
            answer("Here is the beginning of the plan. Shall I fill in the rest?"),
        ]
    } else if said == TEA_STALL.fill_in {
        vec![
            call("plans.save", json!({"id": newest(d, "plans"), "changes": whole(), "why": "Worked out"})),
            answer("It is ready to look at. You switch it on, I cannot."),
        ]
    } else {
        panic!("nobody expected: {said}")
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_talk_ends_in_a_plan_and_a_page_a_critic_can_read() {
    let p = &TEA_STALL;
    // Every turn has its lines from `lines`; one without fails the test.
    let brain = Scripted::replying(|s| panic!("no lines for {}", s.text()));
    let d = people::desk(Box::new(chausar_providers::testkit::module(brain.clone())), brain, p).await;
    let t = people::talk(&d, p, &mut |d, said| {
        d.brain.then(lines(d, said));
    })
    .await;
    let plan = t.plan.clone().expect("a plan");
    assert_eq!((t.ways, t.questions), (2, 1), "one question in words, one to tap");
    assert_eq!(d.ok("plans.get", json!({ "id": plan })).await["state"], "ready");

    let page = people::page::page(&d, p, &t, "a scripted AI").await;
    if let Ok(out) = std::env::var("CHAUSAR_PEOPLE") {
        std::fs::write(format!("{out}/scripted.md"), &page).expect("kept");
    }
    for has in [
        "> We open 6 in the morning till 8 at night.",
        "their words: “We run a tea stall near Nashik station”",
        "- wrote down “Runs a tea stall near Nashik station”",
        "- opened https://offices.example/snacks",
        "Source: https://offices.example/snacks, “₹30 to ₹40 for a plate of poha or upma” (words found on the page)",
        "### Tea and poha brought to two offices (chosen)",
        "Against it: If one office stops",
        "A month as assumed: 20 customers, ₹14,000 in, ₹7,000 costs, ₹7,000 left",
        "- agent “Scout”",
        "Nobody switched it on.",
        "Ways: 2. Pages read: 3. Calls refused: 0.",
        p.look_for[0],
    ] {
        assert!(page.contains(has), "{has}\n\nin\n\n{page}");
    }
    // Nobody has to read our ids.
    for id in ["agt_", "cnv_", "opt_", "plan_", "file_", "run_"] {
        assert!(!page.contains(id), "{id} in\n\n{page}");
    }
}

/// The pages say what the people are told to look for, and nobody in them is real.
#[test]
fn the_people_and_their_pages_are_invented() {
    for p in PEOPLE {
        assert!(p.pages.len() >= 3 && p.look_for.len() >= 3 && p.chooses.contains("{}"), "{}", p.key);
        for page in p.pages {
            let host = page.url.trim_start_matches("https://").split('/').next().expect("a host");
            assert!(host.ends_with(".example"), "{host}");
        }
    }
}
