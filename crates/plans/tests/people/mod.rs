//! A whole talk with one invented person, from their first words to a plan, and a page about it that
//! somebody who did not build this can judge. The person answers what they are really asked. The AI is
//! scripted in `people_talk.rs`, to try this driver, and a real one in `people_live.rs`.
#![allow(dead_code)]
pub mod page;
pub mod who;

use crate::common::{Boards, BoardsModule, Desk};
use chausar_kernel::testkit::{self, START};
use chausar_kernel::{Clock, Ctx, Module, Op, Setup};
use chausar_providers::testkit::Scripted;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{Duration, Instant};
use who::{Page, Person};

/// The whole of the web for this person. Any other address gives the list of what there is, the way a
/// search would, so that the adviser can look things up and nothing leaves this computer.
struct SmallWeb(&'static [Page]);
impl SmallWeb {
    fn get(pages: &'static [Page], url: &str) -> (String, String) {
        match pages.iter().find(|p| p.url == url.trim_end_matches('/')) {
            Some(p) => (p.title.into(), p.text.into()),
            None => {
                let all: Vec<String> = pages.iter().map(|p| format!("{}\n{}", p.title, p.url)).collect();
                ("Search results".into(), format!("Pages found:\n\n{}", all.join("\n\n")))
            }
        }
    }
}
impl Module for SmallWeb {
    fn name(&self) -> &'static str {
        "pages"
    }
    fn register(&self, s: &mut Setup) {
        let pages = self.0;
        let url = |i: &Value, k: &str| i[k].as_str().unwrap_or_default().to_string();
        s.ops.add(
            Op::read("browser.open", "Open a page").describe(
                "Open an address: {\"url\": \"https://...\"}. An address of a search page works too.",
            ),
            move |_: Ctx, i: Value| async move {
                let (title, _) = SmallWeb::get(pages, &url(&i, "url"));
                Ok(json!({ "id": i["url"], "url": i["url"], "title": title, "state": "agent" }))
            },
        );
        s.ops.add(
            Op::read("browser.read", "Read the page's text")
                .describe("The words of an open page: {\"tab\": \"<the id browser.open gave>\"}."),
            move |_: Ctx, i: Value| async move {
                let (_, text) = SmallWeb::get(pages, &url(&i, "tab"));
                Ok(json!({ "untrusted": true, "source": i["tab"], "text": text }))
            },
        );
        s.ops.add(
            Op::read("web.fetch", "Read a web page").describe("The words of a page: {\"url\": \"https://...\"}. An address of a search page works too."),
            move |_: Ctx, i: Value| async move {
                let (title, text) = SmallWeb::get(pages, &url(&i, "url"));
                Ok(json!({ "untrusted": true, "url": i["url"], "final_url": i["url"], "title": title, "text": text }))
            },
        );
    }
}

/// An engine with this person's small web. `providers` brings the AI.
pub async fn desk(providers: Box<dyn Module>, brain: Arc<Scripted>, p: &Person) -> Desk {
    let (home, clock, boards) = (testkit::temp_home(), Clock::manual(START), Arc::new(Boards::default()));
    let all: Vec<Box<dyn Module>> = vec![
        providers,
        Box::new(SmallWeb(p.pages)),
        Box::new(BoardsModule(boards.clone())),
        Box::new(chausar_files::FilesModule::default()),
        Box::new(chausar_agents::Agents),
        Box::new(chausar_business::Business),
        Box::new(chausar_workflows::Workflows),
        Box::new(chausar_plans::Plans),
    ];
    let k = testkit::open(home.clone(), clock.clone(), all);
    k.start().await.expect("starts");
    Desk { k, home, clock, brain, boards }
}

/// What came out of it.
pub struct Talk {
    pub conv: String,
    pub plan: Option<String>,
    pub ways: usize,
    /// Questions they were asked before the first ways were on the table.
    pub questions: usize,
}

/// Turns before the ways, and turns for the plan. A person gives up sooner than that.
const LISTENING: usize = 8;
const PLANNING: usize = 5;

/// The person talks until there is a plan to switch on. `before` is told what they are about to say;
/// the scripted AI gets its lines there.
pub async fn talk(d: &Desk, p: &Person, before: &mut dyn FnMut(&Desk, &str)) -> Talk {
    let conv = d.chat().await;
    if let Some((path, text)) = p.brings {
        d.write(path, text).await;
    }
    let mut answers: Vec<&who::Answer> = p.answers.iter().collect();
    let (mut says, mut questions) = (p.opens.to_string(), 0);
    let mut ways = vec![];
    for _ in 0..LISTENING {
        let heard = say(d, p, &conv, &says, &mut answers, before).await;
        ways = d.ok("options.list", json!({})).await.as_array().cloned().unwrap_or_default();
        if !ways.is_empty() {
            break;
        }
        questions += asked(&heard).len();
        says = reply(p, &heard, &mut answers);
    }
    let mut out = Talk { conv: conv.clone(), plan: None, ways: ways.len(), questions };
    if ways.is_empty() {
        return out;
    }
    say(d, p, &conv, p.doubts, &mut answers, before).await;
    // They take the first one that still stands.
    let ways = d.ok("options.list", json!({})).await;
    let first = ways.as_array().and_then(|a| {
        a.iter().find(|w| matches!(w["state"].as_str(), Some("proposed" | "challenged" | "revised"))).cloned()
    });
    let Some(first) = first else { return out };
    let mut says = p.chooses.replace("{}", first["body"]["title"].as_str().unwrap_or_default());
    for _ in 0..PLANNING {
        say(d, p, &conv, &says, &mut answers, before).await;
        let plans = d.ok("plans.list", json!({})).await;
        out.plan =
            plans.as_array().and_then(|a| a.first()).and_then(|x| x["id"].as_str()).map(str::to_string);
        if let Some(id) = &out.plan
            && d.ok("plans.get", json!({ "id": id })).await["state"] == "ready"
        {
            break;
        }
        says = p.fill_in.into();
    }
    out
}

/// The sentences of a message that ask something.
pub fn asked(text: &str) -> Vec<String> {
    let mut out = vec![];
    let mut one = String::new();
    for c in text.chars() {
        match c {
            '?' => out.push(std::mem::take(&mut one).trim().to_string()),
            '.' | '।' | '!' | '\n' => one.clear(),
            c => one.push(c),
        }
    }
    out.retain(|q| !q.is_empty());
    out
}
/// What this person says to it: the answer that fits best, once; or that they do not know.
pub fn reply(p: &Person, heard: &str, left: &mut Vec<&who::Answer>) -> String {
    let questions = asked(heard).join(" ").to_lowercase();
    if questions.is_empty() {
        return p.go_on.into();
    }
    let words: Vec<&str> = questions.split(|c: char| c.is_whitespace() || ",;:()\"'“”".contains(c)).collect();
    // Short English words only as whole words: "by" is in "maybe".
    let has =
        |w: &str| if w.contains(' ') || w.len() > 4 { questions.contains(w) } else { words.contains(&w) };
    let hits = |a: &who::Answer| a.about.iter().filter(|w| has(w)).count();
    let best =
        (0..left.len()).max_by_key(|&i| (hits(left[i]), usize::MAX - i)).filter(|&i| hits(left[i]) > 0);
    match best {
        Some(i) => left.remove(i).says.into(),
        None => p.otherwise.into(),
    }
}

/// They write `text`, and answer what is asked with buttons on the way. The last words of the adviser.
async fn say<'a>(
    d: &Desk,
    p: &Person,
    conv: &str,
    text: &str,
    left: &mut Vec<&'a who::Answer>,
    before: &mut dyn FnMut(&Desk, &str),
) -> String {
    before(d, text);
    d.clock.advance(60_000);
    let sent = d.ok("messages.send", json!({ "conversation_id": conv, "text": text })).await;
    let run = sent["run_id"].as_str().expect("a run").to_string();
    let start = Instant::now();
    loop {
        let r = d.ok("runs.get", json!({ "id": run })).await;
        match r["state"].as_str() {
            Some("done" | "blocked") => break,
            Some("failed" | "stopped" | "over_budget") => panic!("the turn ended badly: {r:#}"),
            Some("waiting") => {
                if let Some((id, question)) = open_question(d, conv).await {
                    let says = reply(p, &format!("{question}?"), left);
                    before(d, &says);
                    d.ok("messages.answer", json!({ "id": id, "answer": says })).await;
                }
            }
            _ => {}
        }
        assert!(start.elapsed() < Duration::from_secs(600), "the turn did not end: {r:#}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let all = messages(d, conv).await;
    let last = all.iter().rev().find(|m| m["sender"]["kind"] == "agent");
    let parts = last.and_then(|m| m["parts"].as_array()).into_iter().flatten();
    let words: Vec<&str> = parts
        .filter(|x| x["type"] == "text" || x["type"] == "question")
        .filter_map(|x| x["text"].as_str())
        .collect();
    words.join("\n")
}
async fn open_question(d: &Desk, conv: &str) -> Option<(String, String)> {
    let all = messages(d, conv).await;
    let parts = all.iter().rev().filter_map(|m| m["parts"].as_array()).flatten();
    let q = parts
        .into_iter()
        .find(|x| x["type"] == "question" && x["answer"].is_null() && x["gone"].is_null())?;
    Some((q["id"].as_str()?.into(), q["text"].as_str()?.into()))
}
/// The conversation, oldest first.
pub async fn messages(d: &Desk, conv: &str) -> Vec<Value> {
    let page = d.ok("messages.list", json!({ "conversation_id": conv, "limit": 200 })).await;
    page.as_array().into_iter().flatten().rev().cloned().collect()
}
