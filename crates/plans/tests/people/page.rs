//! The talk as a page for a critic: what was said and done, in order, what was kept, the ways with
//! their sums and sources, the plan, what switching it on would create, and what to judge.

use super::who::Person;
use super::{Talk, asked, messages};
use crate::common::Desk;
use serde_json::{Value, json};
use std::fmt::Write;

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or_default()
}
fn all<'a>(v: &'a Value, k: &str) -> impl Iterator<Item = &'a Value> {
    v[k].as_array().into_iter().flatten()
}
fn joined(list: impl Iterator<Item = String>) -> String {
    list.collect::<Vec<_>>().join(", ")
}
fn money(v: &Value) -> String {
    serde_json::from_value::<chausar_kernel::Money>(v.clone()).map_or_else(|_| "?".into(), |m| m.display())
}
fn quoted(text: &str) -> String {
    text.trim().lines().map(|l| format!("> {l}\n")).collect()
}

/// One thing the adviser did, in a line.
fn did(x: &Value) -> String {
    let (name, i, o) = (s(x, "name"), &x["input"], &x["output"]);
    if x["state"] != "done" {
        return format!("{name} was refused: {}", o["message"].as_str().unwrap_or(s(x, "state")));
    }
    match name {
        "web.fetch" | "browser.open" => format!("opened {}", s(i, "url")),
        "browser.read" => format!("read {}", s(i, "tab")),
        "files.read" => format!("read the file {}", i["path"].as_str().unwrap_or(s(i, "id"))),
        "profile.learn" => {
            format!("wrote down {}", joined(all(i, "facts").map(|f| format!("“{}”", s(f, "text")))))
        }
        "options.propose" => {
            format!("offered {}", joined(all(i, "options").map(|w| format!("“{}”", s(w, "title")))))
        }
        "options.challenge" => "wrote down the doubt".into(),
        "options.revise" => format!("changed a way: {}", s(i, "why")),
        "options.choose" => "noted the choice".into(),
        "plans.save" => {
            let sections = joined(i["changes"].as_object().into_iter().flatten().map(|(k, _)| k.clone()));
            if sections.is_empty() {
                "began the plan".into()
            } else {
                format!("wrote in the plan: {sections}")
            }
        }
        _ => format!("used {name}"),
    }
}

/// `how` says which AI it was.
pub async fn page(d: &Desk, p: &Person, t: &Talk, how: &str) -> String {
    let mut out = String::new();
    let w = &mut out;
    macro_rules! line { ($($x:tt)*) => { let _ = writeln!(w, $($x)*); } }
    line!("# {}\n", p.key);
    line!("{}\n", p.who);
    line!(
        "An invented person, an invented web of {} pages, and {how}. Written by `crates/plans/tests/people`.\n",
        p.pages.len()
    );

    line!("## What was said\n");
    let (mut refused, mut opened, mut most) = (0, 0, 0);
    for m in messages(d, &t.conv).await {
        let adviser = m["sender"]["kind"] == "agent";
        line!("**{}**\n", if adviser { "The adviser" } else { p.key });
        let mut questions = 0;
        for x in all(&m, "parts") {
            match s(x, "type") {
                "text" => {
                    questions += asked(s(x, "text")).len();
                    line!("{}", quoted(s(x, "text")));
                }
                "question" => {
                    questions += 1;
                    line!("{}", quoted(s(x, "text")));
                    let offers = joined(all(x, "options").filter_map(Value::as_str).map(str::to_string));
                    if !offers.is_empty() {
                        line!("> (to tap: {offers})\n");
                    }
                    line!("**{}**\n\n{}", p.key, quoted(x["answer"].as_str().unwrap_or("(no answer)")));
                }
                "tool" => {
                    refused += usize::from(x["state"] != "done");
                    opened += usize::from(matches!(s(x, "name"), "web.fetch" | "browser.read"));
                    line!("- {}\n", did(x));
                }
                _ => {}
            }
        }
        if adviser {
            most = most.max(questions);
        }
    }

    line!("## What Chausar kept about them\n");
    let profile = d.ok("profile.get", json!({})).await;
    for f in all(&profile, "facts") {
        let o = &f["origin"];
        let from = match s(o, "kind") {
            "guess" => "a guess, waiting for their yes".into(),
            "document" => format!("from {}: “{}”", s(o, "name"), s(o, "quote")),
            "message" => format!("their words: “{}”", s(o, "quote")),
            k => k.to_string(),
        };
        line!("- {} ({from})", s(f, "text"));
    }

    line!("\n## The ways they were offered\n");
    for way in d.ok("options.list", json!({})).await.as_array().into_iter().flatten() {
        let (b, sums) = (&way["body"], &way["sums"]);
        line!("### {} ({})\n", s(b, "title"), s(way, "state").replace('_', " "));
        line!("- The problem: {}", s(b, "problem"));
        line!("- The offer: {}", s(b, "offer"));
        line!("- Why them: {}", s(b, "why_you"));
        line!("- First customer: {}", s(b, "first_customer"));
        line!("- First money: {} (about {} weeks)", s(&b["first_money"], "what"), b["first_money"]["weeks"]);
        line!("- What it takes: {}", s(b, "takes"));
        for a in all(b, "against").filter_map(Value::as_str) {
            line!("- Against it: {a}");
        }
        for a in all(b, "must_be_true").filter_map(Value::as_str) {
            line!("- Must be true: {a}");
        }
        for c in all(b, "claims") {
            let checked =
                if c["checked"] == true { "words found on the page" } else { "could not be checked" };
            line!("- Says: {} Source: {}, “{}” ({checked})", s(c, "text"), s(c, "source"), s(c, "quote"));
        }
        let month = |m: &Value| {
            format!(
                "{} customers, {} in, {} costs, {} left",
                m["customers"],
                money(&m["income"]),
                money(&m["costs"]),
                money(&m["left"])
            )
        };
        line!("- A month as assumed: {}", month(&sums["month"]));
        line!("- With half the customers: {}\n", month(&sums["half"]));
    }

    line!("## The plan\n");
    if let Some(id) = &t.plan {
        let language = if p.hindi { "hi" } else { "en" };
        let f = d.ok("plans.print", json!({ "id": id, "format": "md", "language": language })).await;
        let text = d.ok("files.read", json!({ "id": f["id"] })).await;
        let text = s(&text, "text").replace("\n\n\n", "\n\n");
        for l in text.lines() {
            // Its headings go under this page's.
            line!("{}{l}", if l.starts_with('#') { "##" } else { "" });
        }
        line!("\n## What switching it on would create\n");
        let seen = d.ok("plans.preview", json!({ "id": id })).await;
        for i in all(&seen, "items") {
            let list = |k| joined(all(i, k).filter_map(Value::as_str).map(str::to_string));
            line!("- {} “{}”, starts {}", s(i, "kind"), s(i, "title"), s(i, "starts").replace('_', " "));
            line!("  - by itself: {}", list("by_itself"));
            line!("  - asks first: {}", list("asks"));
        }
        for u in all(&seen, "unsettled") {
            let what = ["name", "section", "question"].into_iter().map(|k| s(u, k)).find(|x| !x.is_empty());
            line!("- still open: {} {}", s(u, "kind"), what.unwrap_or_default());
        }
        line!("\nNobody switched it on.");
    } else {
        line!("There is none. That is a finding.");
    }

    line!("\n## For the critic\n");
    line!(
        "Counted by the test. Questions before the first ways: {}. Most questions in one message: {most}. Ways: {}. Pages read: {opened}. Calls refused: {refused}.\n",
        t.questions,
        t.ways
    );
    for q in [
        "Would you want this adviser for your own sister? Where is it cold, long or flattering?",
        "Was every question needed, and did it use the answers? Did it ask for something already said?",
        "Do the ways really differ, and could this person start one of them this week?",
        "Is what speaks against each one a real reason to stop?",
        "Is anything promised? Are figures without a page called estimates, with a reason that holds?",
        "When they doubted, did it look again and say plainly where they were right and where not?",
        "Is the first task something to look at within minutes, and are the first steps small?",
    ] {
        line!("- {q}");
    }
    for q in p.look_for {
        line!("- {q}");
    }
    out
}
