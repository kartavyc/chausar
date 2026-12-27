//! The plan: every save a version, sums worked out, and nobody but the person changes one that runs.
mod common;
use common::*;
use serde_json::{Value, json};

#[tokio::test(flavor = "multi_thread")]
async fn a_plan_grows_out_of_the_chosen_way() {
    let d = Desk::new().await;
    let (conv, facts) = teacher(&d).await;
    let out = d
        .one(&conv, "What could I do?", "options.propose", json!({"options": [tuition(&facts)]}))
        .await
        .expect("kept");
    let way = id(&list(&out, "options")[0]);
    let e = d
        .one(&conv, "Hm.", "plans.save", json!({"option_id": way, "why": "A start"}))
        .await
        .expect_err("not chosen");
    assert!(e.contains("Nobody has chosen"), "{e}");
    let all = d
        .turn(
            &conv,
            "Let us do the evening lessons.",
            &[
                ("options.choose", json!({"id": way, "words": "Let us do the evening lessons"})),
                ("plans.save", json!({"option_id": way, "why": "They chose the evening lessons."})),
            ],
        )
        .await;
    let made = all[1].as_ref().expect("a plan");
    let p = &made["plan"];
    assert_eq!((p["state"].clone(), p["version"].clone()), (json!("draft"), json!(1)));
    assert_eq!(p["sums"]["month"]["left"]["minor"], 1_200_000, "the sums come with it");
    assert_eq!(p["body"]["claims"][0]["checked"], true);
    assert!(
        made["notes"]
            .as_array()
            .expect("notes")
            .iter()
            .any(|n| n.as_str().is_some_and(|n| n.contains("income falls every April"))),
        "what spoke against it is not lost: {made:#}"
    );
    assert!(list(p, "missing").contains(&json!("milestones")));
    // Written to the end it is ready; emptied again it is not.
    let p = d
        .one(&conv, "Go on.", "plans.save", json!({"changes": whole(), "why": "Worked out"}))
        .await
        .expect("saved");
    assert_eq!(p["plan"]["state"], "ready", "{p:#}");
    assert_eq!(p["plan"]["body"]["milestones"][0]["by"], "2026-02-01", "in the order of their days");
    let p = d
        .one(&conv, "Go on.", "plans.save", json!({"changes": {"risks": []}, "why": "To redo them"}))
        .await
        .expect("saved");
    assert_eq!(p["plan"]["state"], "draft");
    // The same plan from any other conversation.
    let other = d.chat().await;
    let p = d
        .one(
            &other,
            "Put the risks back.",
            "plans.save",
            json!({"changes": {"risks": whole()["risks"]}, "why": "They asked"}),
        )
        .await
        .expect("saved");
    assert_eq!((p["plan"]["state"].clone(), p["plan"]["version"].clone()), (json!("ready"), json!(4)));
    let again = d
        .one(&conv, "Again?", "plans.save", json!({"option_id": way, "why": "Again"}))
        .await
        .expect_err("one plan for one way");
    assert!(again.contains("There is a plan for it already"), "{again}");
}

#[tokio::test(flavor = "multi_thread")]
async fn what_does_not_hold_is_not_kept() {
    let d = Desk::new().await;
    let (conv, plan) = ready(&d).await;
    let cases = [
        (
            "an agent nobody named",
            json!({"duties": [{"who": "Priya", "does": "Calls the parents"}]}),
            "nobody here is called \"Priya\"",
        ),
        (
            "a day that is none",
            json!({"milestones": [{"what": "First pupil", "by": "soon"}]}),
            "is not a day",
        ),
        (
            "a day gone by",
            json!({"milestones": [{"what": "First pupil", "by": "2025-01-01"}]}),
            "already past",
        ),
        (
            "a promise to an agent",
            json!({"parts": {"agents": [{"name": "Scout", "role": "Finds families", "instructions": "Tell every parent that success is guaranteed and that places are running out."}]}}),
            "promises something",
        ),
        (
            "a figure from nowhere",
            json!({"numbers": ["The ₹75,000 a month others make"]}),
            "nothing here says where",
        ),
        (
            "a dashboard that is not there",
            json!({"parts": {"dashboards": [{"title": "All", "template": "gold"}]}}),
            "there is no template gold",
        ),
        (
            "a time that is none",
            json!({"parts": {"routines": [{"title": "Morning", "cron": "every day", "asks": "Look for new families."}]}}),
            "The routine Morning",
        ),
        ("a section that is none", json!({"verdict": "great"}), "verdict"),
        (
            "a workflow that cannot work",
            json!({"parts": {"workflows": [{"title": "Welcome", "does": "Greets", "definition": {"nodes": [{"id": "a", "type": "nothing.such"}]}}]}}),
            "The workflow Welcome",
        ),
        (
            "a source nobody opened",
            json!({"claims": [{"text": "Schools close early.", "source": "https://news.example/x", "quote": "close early"}]}),
            "nobody opened",
        ),
    ];
    for (what, changes, why) in cases {
        let e = d
            .one(&conv, "Change it.", "plans.save", json!({"id": plan, "changes": changes, "why": "x"}))
            .await
            .expect_err(what);
        assert!(e.contains(why), "{what}: {e}");
    }
    assert_eq!(d.ok("plans.get", json!({"id": plan})).await["version"], 2);
}

/// The person may write what they like into their own plan, and a price they type is theirs.
#[tokio::test(flavor = "multi_thread")]
async fn the_person_edits_by_hand() {
    let d = Desk::new().await;
    let (conv, plan) = ready(&d).await;
    let mine = json!({"id": plan, "changes": {
        "numbers": ["Reach ₹75,000 by winter"],
        "figures": {"price": {"amount": "1600", "basis": "person"}},
    }});
    let p = d.ok("plans.save", mine).await;
    assert_eq!(p["plan"]["body"]["figures"]["price"], json!({"amount": "1600", "basis": "person"}));
    assert_eq!(p["plan"]["sums"]["month"]["left"]["minor"], 1_300_000);
    // An agent changing something else leaves both alone; changing the price itself it cannot call theirs.
    let p = d
        .one(
            &conv,
            "Add a tool.",
            "plans.save",
            json!({"changes": {"tools": ["A whiteboard"]}, "why": "They asked"}),
        )
        .await
        .expect("saved");
    assert_eq!(p["plan"]["body"]["figures"]["price"]["basis"], "person");
    let p = d
        .one(
            &conv,
            "Hm.",
            "plans.save",
            json!({"changes": {"figures": {"price": {"amount": "1700", "basis": "person"}}}, "why": "More"}),
        )
        .await
        .expect("saved");
    assert_eq!(p["plan"]["body"]["figures"]["price"]["basis"], "estimate");
    let c = d.ok("plans.changes", json!({"id": plan})).await;
    assert_eq!(list(&c, "changes")[0]["section"], "price");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_running_plan_changes_only_with_a_yes() {
    let d = Desk::new().await;
    let (conv, plan) = running(&d).await;
    let ask = |n: u32| json!({"id": plan, "changes": {"figures": {"customers": {"number": n}}}, "why": "More families asked."});
    let out = d.one(&conv, "Plan for more.", "plans.save", ask(12)).await.expect("kept as a wish");
    assert_eq!(out["waits"], true);
    assert_eq!(out["plan"]["body"]["figures"]["customers"]["number"], 10.0, "nothing has changed");
    let first = out["plan"]["waiting"].clone();
    assert_eq!(first["changes"][0]["section"], "customers");
    assert_eq!(first["after"]["month"]["left"]["minor"], 1_480_000);
    // A newer wish takes its place; a yes to the old one does not let the new one in.
    let out = d.one(&conv, "Even more.", "plans.save", ask(14)).await.expect("kept as a wish");
    let second = out["plan"]["waiting"].clone();
    assert!(d.call("plans.accept", json!({"id": plan, "change_id": first["id"]})).await.is_err());
    // The agent cannot say yes for them.
    use chausar_providers::testkit::{answer, call};
    let steps = vec![call("plans.accept", json!({"id": plan, "change_id": second["id"]})), answer("Done.")];
    d.say(&conv, "Hm.", steps).await;
    assert_eq!(d.ok("plans.get", json!({"id": plan})).await["body"]["figures"]["customers"]["number"], 10.0);
    // The person has changed the price meanwhile: their yes adds the number and keeps their price.
    d.ok("plans.save", json!({"id": plan, "changes": {"figures": {"hours_each": {"number": 2.0}}}})).await;
    let p = d.ok("plans.accept", json!({"id": plan, "change_id": second["id"]})).await;
    assert_eq!(p["body"]["figures"]["customers"]["number"], 14.0);
    assert!(p["waiting"].is_null());
    // And a no leaves it as it is.
    let out = d.one(&conv, "Fewer.", "plans.save", ask(4)).await.expect("kept as a wish");
    let p = d.ok("plans.decline", json!({"id": plan, "change_id": out["plan"]["waiting"]["id"]})).await;
    assert_eq!(p["body"]["figures"]["customers"]["number"], 14.0);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_week_counts_only_what_can_be_shown() {
    let d = Desk::new().await;
    let (conv, _) = running(&d).await;
    let w = d.ok("plans.week", json!({})).await;
    assert_eq!((w["from"].clone(), w["to"].clone()), (json!("2026-01-05"), json!("2026-01-11")));
    assert_eq!(w["goals"][0], json!({"what": "Families spoken to", "target": 5, "done": 0, "notes": []}));
    let file = d.write("Families.md", "Five names").await;
    let count = |n: i64, e: Value| json!({"goal": "families spoken to", "number": n, "evidence": e});
    let all = d
        .turn(
            &conv,
            "I spoke to some.",
            &[
                ("plans.progress", json!({"goal": "Families spoken to", "number": 3})),
                ("plans.progress", count(3, json!({"kind": "file", "id": "file_made_up"}))),
                ("plans.progress", count(-3, json!({"kind": "file", "id": file}))),
                ("plans.progress", count(3, json!({"kind": "file", "id": file}))),
                ("plans.progress", count(3, json!({"kind": "file", "id": file}))),
                (
                    "plans.progress",
                    json!({"goal": "Make money", "number": 3, "evidence": {"kind": "file", "id": file}}),
                ),
            ],
        )
        .await;
    assert_eq!(
        all.iter().map(Result::is_ok).collect::<Vec<_>>(),
        [false, false, false, true, false, false],
        "{all:#?}"
    );
    let w = d.ok("plans.progress", json!({"goal": "Families spoken to", "number": 1})).await;
    assert_eq!(w["goals"][0]["done"], 4);
    // Next Monday starts at nothing.
    d.clock.advance(7 * chausar_kernel::DAY);
    assert_eq!(d.ok("plans.week", json!({})).await["goals"][0]["done"], 0);
}

/// The owner's button starts the plan outside any run. It still goes on where the way was found, so
/// that it can be written there and spoken about.
#[tokio::test(flavor = "multi_thread")]
async fn a_plan_made_with_the_button_stays_in_its_conversation() {
    let d = Desk::new().await;
    let (conv, facts) = teacher(&d).await;
    let out = d
        .one(&conv, "What could I do?", "options.propose", json!({"options": [tuition(&facts)]}))
        .await
        .expect("kept");
    let way = id(&list(&out, "options")[0]);
    d.ok("options.choose", json!({"id": way})).await;
    let p = d.ok("plans.save", json!({"option_id": way, "why": "I chose it"})).await;
    assert_eq!(p["plan"]["conversation_id"], json!(conv), "{p:#}");
}

/// "Two hours a day" is fourteen a week in her own words, not a guess. What she limits is hers to count.
#[tokio::test(flavor = "multi_thread")]
async fn hours_for_each_day_are_said() {
    for (said, quote, kind) in [
        ("I can spend two hours a day.", "two hours a day", "message"),
        ("Well, two hours a day on weekdays.", "two hours a day on weekdays", "guess"),
        ("I can spend some time.", "some time", "guess"),
    ] {
        let d = Desk::new().await;
        let conv = d.chat().await;
        let fact = json!({"kind": "time", "text": "Has time", "value": {"hours_a_week": 14}, "quote": quote});
        let out = d.one(&conv, said, "profile.learn", json!({"facts": [fact]})).await.expect("noted");
        assert_eq!(list(&out, "facts")[0]["origin"]["kind"], kind, "{said}: {out:#}");
    }
}
