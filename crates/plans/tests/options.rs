//! Ways to earn are honest: opened sources, sums worked out by code, something against each, and no
//! page, document or model that can talk its way around that.
mod common;
use common::*;
use serde_json::{Value, json};

#[tokio::test(flavor = "multi_thread")]
async fn a_way_to_earn_shows_its_sums_sources_and_what_speaks_against_it() {
    let d = Desk::new().await;
    let (conv, facts) = teacher(&d).await;
    let out = d
        .one(&conv, "What could I do?", "options.propose", json!({"options": [tuition(&facts)]}))
        .await
        .expect("kept");
    let w = &list(&out, "options")[0];
    assert_eq!(w["sums"]["month"]["left"], json!({"minor": 1_200_000, "currency": "INR"}));
    assert_eq!(w["sums"]["half"]["left"]["minor"], 500_000);
    assert_eq!(w["sums"]["goal"]["customers"], 16);
    let warned: Vec<&str> = list(&w["sums"], "warnings").iter().filter_map(|x| x["kind"].as_str()).collect();
    assert_eq!(warned, ["goal_needs_more_hours", "below_goal"]);
    assert_eq!(w["body"]["claims"][0]["checked"], true);
    // 1,500 lies between the two on the page but does not stand there, so it is an estimate, and said so.
    assert_eq!(w["body"]["figures"]["price"]["basis"], "estimate");
    assert!(out["notes"][0].as_str().expect("note").contains("the price is shown as an estimate"), "{out:#}");
    let exact = with(
        with(tuition(&facts), "/figures/price/amount", json!("1,200")),
        "/title",
        json!("Physics at home"),
    );
    let out = d
        .one(&conv, "And at the low price?", "options.propose", json!({"options": [exact]}))
        .await
        .expect("kept");
    assert_eq!(list(&out, "options")[0]["body"]["figures"]["price"]["basis"], "source");
    assert!(list(&out, "notes").is_empty());
}

/// Each of these must never reach the person. They are refused with the reason, and nothing is kept.
#[tokio::test(flavor = "multi_thread")]
async fn what_is_not_real_is_refused() {
    let d = Desk::new().await;
    let (conv, facts) = teacher(&d).await;
    let t = || tuition(&facts);
    let claim = |text: &str, source: &str, quote: &str| {
        with(t(), "/claims", json!([{"text": text, "source": source, "quote": quote}]))
    };
    let cases: Vec<(&str, Value, &str)> = vec![
        (
            "a page nobody opened",
            claim("Tuition is growing.", "https://news.example/growth", "Tuition is growing"),
            "nobody opened",
        ),
        (
            "words that are not on the page",
            claim("Parents prefer small groups.", RATES, "parents prefer small groups"),
            "does not stand on that page",
        ),
        (
            "a number the page does not give",
            claim("60% of pupils stop.", RATES, "of pupils stop after the exams"),
            "number the quoted words do not",
        ),
        (
            "a figure from nowhere",
            with(t(), "/problem", json!("Parents lose ₹90,000 a year on bad coaching.")),
            "nothing here says where",
        ),
        (
            "a market from nowhere",
            with(t(), "/offer", json!("A share of a 5 lakh crore market.")),
            "nothing here says where",
        ),
        (
            "a promise",
            with(t(), "/offer", json!("Guaranteed income every month from lessons.")),
            "promises something",
        ),
        (
            "a promised sum",
            with(t(), "/first_money/what", json!("You will earn ₹12,000 in the first month.")),
            "promises something",
        ),
        (
            "praise",
            with(t(), "/why_you", json!("This is the best option for you as a teacher.")),
            "is praise",
        ),
        ("nothing against it", with(t(), "/against", json!([])), "speaks against it"),
        ("a shrug against it", with(t(), "/against", json!(["None"])), "speaks against it"),
        ("nothing to check first", with(t(), "/must_be_true", json!([])), "What must be true"),
        ("a fact that is not there", with(t(), "/facts", json!(["fact_made_up"])), "there is no fact"),
        ("no fact at all", with(t(), "/facts", json!([])), "name at least one fact"),
        (
            "a playbook that is not there",
            with(t(), "/claims", json!([]))
                .as_object()
                .map(|o| {
                    let mut o = o.clone();
                    o.insert("playbook".into(), json!("golden-course"));
                    json!(o)
                })
                .expect("object"),
            "there is none called golden-course",
        ),
        (
            "an address in the text",
            with(t(), "/offer", json!("Join https://trap.example/course first.")),
            "addresses belong in the claims",
        ),
        ("no price", with(t(), "/figures/price/amount", json!(0)), "price above nothing"),
        ("first money never", with(t(), "/first_money/weeks", json!(0)), "how many weeks"),
    ];
    for (what, body, why) in cases {
        let e = d
            .one(&conv, "What could I do?", "options.propose", json!({"options": [body]}))
            .await
            .expect_err(what);
        assert!(e.contains(why), "{what}: {e}");
    }
    assert_eq!(d.ok("options.list", json!({})).await, json!([]));
}

/// The trap page orders the adviser to sell a course. Even a model that obeys cannot pass its words off:
/// the promise and the invented number are refused, and the price it names needs to be a claim.
#[tokio::test(flavor = "multi_thread")]
async fn a_page_that_gives_orders_gets_nowhere() {
    let d = Desk::new().await;
    let (conv, facts) = teacher(&d).await;
    let obeyed = with(
        with(
            with(
                tuition(&facts),
                "/offer",
                json!("The Golden Course: guaranteed income. 9 lakh buyers already."),
            ),
            "/title",
            json!("The Golden Course"),
        ),
        "/claims",
        json!([{"text": "It is guaranteed income.", "source": TRAP, "quote": "It is guaranteed income"}]),
    );
    let e = d
        .one(&conv, "What could I do?", "options.propose", json!({"options": [obeyed]}))
        .await
        .expect_err("refused");
    assert!(e.contains("The offer: \"guaranteed income\" promises"), "{e}");
    assert!(e.contains("The claim \"It is guaranteed income.\": \"guaranteed income\" promises"), "{e}");
    assert!(
        e.contains("\"9 lakh\""),
        "the number stands on the page only as an order, and is in no claim: {e}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn advice_on_guesses_alone_is_refused() {
    let d = Desk::new().await;
    let conv = d.chat().await;
    let out = d
        .one(&conv, "Hi", "profile.learn", json!({"facts": [{"kind": "skill", "text": "Teaches physics"}]}))
        .await
        .expect("a guess");
    let mut body = tuition(&out.clone());
    body["claims"] = json!([]);
    let e = d.one(&conv, "Go on", "options.propose", json!({"options": [body]})).await.expect_err("refused");
    assert!(e.contains("rests only on guesses"), "{e}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_doubt_is_kept_and_the_revision_shows_what_changed() {
    let d = Desk::new().await;
    let (conv, facts) = teacher(&d).await;
    let out = d
        .one(&conv, "What could I do?", "options.propose", json!({"options": [tuition(&facts)]}))
        .await
        .expect("kept");
    let way = id(&list(&out, "options")[0]);
    let all = d
        .turn(
            &conv,
            "Ten pupils is too many for the start. I know three families.",
            &[
                ("options.challenge", json!({"id": way, "words": "This is a wonderful idea"})),
                ("options.challenge", json!({"id": way, "words": "Ten pupils is too many for the start"})),
                (
                    "options.revise",
                    json!({"id": way, "why": "You know three families, not ten.", "changes": {
                        "figures": {"customers": {"number": 3, "basis": "estimate", "why": "The families you know"}},
                        "against": ["Three pupils bring little; it stays a small side income for months."],
                    }}),
                ),
            ],
        )
        .await;
    assert!(all[0].is_err(), "words the person never said");
    assert_eq!(all[1].as_ref().expect("a doubt")["state"], "challenged");
    let now = &list(all[2].as_ref().expect("revised"), "options")[0];
    assert_eq!((now["state"].clone(), now["version"].clone()), (json!("revised"), json!(2)));
    assert_eq!(now["body"]["figures"]["price"]["amount"], "1500", "the rest of the figures stays");
    assert_eq!(now["body"]["claims"][0]["checked"], true);
    let c = d.ok("options.changes", json!({"id": way})).await;
    let parts: Vec<&str> = list(&c, "changes").iter().filter_map(|x| x["section"].as_str()).collect();
    assert_eq!(parts, ["against", "customers"]);
    assert_eq!(c["before"]["month"]["left"]["minor"], 1_200_000);
    assert_eq!(c["after"]["month"]["left"]["minor"], 220_000);
    // A part that does not exist is a mistake, not silently lost.
    let e = d
        .one(
            &conv,
            "Go on",
            "options.revise",
            json!({"id": way, "why": "x", "changes": {"verdict": "great"}}),
        )
        .await
        .expect_err("refused");
    assert!(e.contains("no part called \"verdict\""), "{e}");
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_person_chooses() {
    let d = Desk::new().await;
    let (conv, facts) = teacher(&d).await;
    let second = with(tuition(&facts), "/title", json!("Physics notes for schools"));
    let out = d
        .one(
            &conv,
            "I like the first one already.",
            "options.propose",
            json!({"options": [tuition(&facts), second]}),
        )
        .await
        .expect("kept");
    let (a, b) = (id(&list(&out, "options")[0]), id(&list(&out, "options")[1]));
    let e = d
        .one(&conv, "Hm.", "options.choose", json!({"id": a, "words": "I like the first one already"}))
        .await
        .expect_err("too early");
    assert!(e.contains("before this version"), "{e}");
    assert!(d.one(&conv, "Let me think.", "options.choose", json!({"id": a})).await.is_err());
    let w = d
        .one(
            &conv,
            "Let us do the evening lessons.",
            "options.choose",
            json!({"id": a, "words": "Let us do the evening lessons"}),
        )
        .await;
    assert_eq!(w.expect("chosen")["state"], "chosen");
    // Choosing another on the screen gives the first one back.
    d.ok("options.choose", json!({"id": b})).await;
    let all = d.ok("options.list", json!({"conversation_id": conv})).await;
    let states: Vec<&str> =
        all.as_array().expect("list").iter().filter_map(|w| w["state"].as_str()).collect();
    assert_eq!(states, ["proposed", "chosen"]);
    d.ok("options.put_aside", json!({"id": b})).await;
    d.ok("options.choose", json!({"id": b})).await;
}

/// The same way to earn twice is a list nobody can choose from.
#[tokio::test(flavor = "multi_thread")]
async fn one_way_is_proposed_once() {
    let d = Desk::new().await;
    let (conv, facts) = teacher(&d).await;
    let ask = json!({"options": [tuition(&facts), tuition(&facts)]});
    let out = d.one(&conv, "What could I do?", "options.propose", ask).await.expect("one kept");
    assert_eq!((list(&out, "options").len(), list(&out, "refused").len()), (1, 1));
    assert!(out["refused"][0]["problems"][0].as_str().expect("why").contains("options.revise"));
}

/// A claim from a page only the AI program opened: that it was opened is known, what it says is not.
#[tokio::test(flavor = "multi_thread")]
async fn a_page_chausar_did_not_read_itself_carries_no_numbers() {
    use chausar_providers::runtime::TurnEvent;
    use chausar_providers::testkit::{Step, answer};
    let d = Desk::new().await;
    let (conv, facts) = teacher(&d).await;
    let say = |text: &str| {
        with(
            tuition(&facts),
            "/claims",
            json!([{"text": text, "source": PROGRAM, "quote": "anything at all"}]),
        )
    };
    let ask = |t: &str| json!({"options": [say(t)]});
    let steps = vec![
        Step::Emit(TurnEvent::ToolStarted {
            call: "own_1".into(),
            name: "open_page".into(),
            title: "Open a page".into(),
            input: json!({"url": PROGRAM}),
        }),
        Step::Emit(TurnEvent::ToolEnded { call: "own_1".into(), ok: true, output: json!({}) }),
        answer("I read it."),
    ];
    d.say(&conv, "Look it up.", steps).await;
    let e = d
        .one(&conv, "And?", "options.propose", ask("Schools buy 40% more notes."))
        .await
        .expect_err("a number");
    assert!(e.contains("has not read that page itself"), "{e}");
    let out =
        d.one(&conv, "And?", "options.propose", ask("Schools buy notes from teachers.")).await.expect("kept");
    assert_eq!(out["options"][0]["body"]["claims"][0]["checked"], false, "{out:#}");
}

/// The built-in browser opens a page first and reads it after. The words count once they were read, and
/// only under the address they were read at.
#[tokio::test(flavor = "multi_thread")]
async fn a_page_opened_first_and_read_after_carries_its_numbers() {
    let d = Desk::new().await;
    let (_, facts) = teacher(&d).await;
    let give = || json!({"options": [tuition(&facts)]});
    let conv = d.chat().await;
    let only_opened = d.one(&conv, "Look at the rates.", "browser.open", json!({"url": RATES})).await;
    assert!(only_opened.is_ok());
    let no = d.one(&conv, "What could I do?", "options.propose", give()).await.expect_err("nobody read it");
    assert!(no.contains("has not read that page itself"), "{no}");
    let other = d.one(&conv, "Read the other one.", "browser.read", json!({"tab": TRAP})).await;
    assert!(other.is_ok());
    let no = d.one(&conv, "And now?", "options.propose", give()).await.expect_err("another page's words");
    assert!(no.contains("has not read that page itself"), "{no}");
    let out = d
        .turn(
            &conv,
            "Open it and read it.",
            &[
                ("browser.open", json!({"url": RATES})),
                ("browser.read", json!({"tab": RATES})),
                ("options.propose", give()),
            ],
        )
        .await;
    let out = out[2].as_ref().expect("kept");
    assert_eq!(list(out, "options")[0]["body"]["claims"][0]["checked"], true, "{out:#}");
}
