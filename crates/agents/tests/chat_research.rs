//! Real message, turn, discovery, journal and approval paths. Only the provider
//! and the public site responses are scripted. No real pages are requested.
mod common;
use chausar_kernel::{Clock, Code, Ctx, Effect, Error, MINUTE, Module, Op, Setup, testkit};
use chausar_providers::testkit::{Scripted, Step, answer, call};
use common::*;
use serde_json::{Value, json};
use std::sync::Arc;

struct Sources;
impl Module for Sources {
    fn name(&self) -> &'static str {
        "sources_fixture"
    }
    fn register(&self, s: &mut Setup) {
        s.ops.add(Op::new(Effect::Fetch, "jobboards.list", "Read jobs"), |_: Ctx, i: Value| async move {
            tokio::task::yield_now().await;
            let company = text(&i, "company");
            if company.starts_with("missing") {
                return Err(Error::new(Code::NotFound, "No board at this address."));
            }
            if company.starts_with("empty") {
                return Ok(json!({"seen":15,"postings":[],"skipped":15}));
            }
            Ok(json!({"postings":[{"title":"Analyst","company":company}]}))
        });
        s.ops.add(Op::new(Effect::Fetch, "web.fetch", "Read a page"), |_: Ctx, i: Value| async move {
            let url = text(&i, "url");
            let body = if url.contains("mirror") { "One report" } else { &url };
            Ok(json!({"url":url,"text":body}))
        });
        s.ops.add(Op::new(Effect::Fetch, "web.search", "Search"), |_: Ctx, _: Value| async move {
            Ok(json!({"results":[]}))
        });
    }
}

async fn desk(steps: impl IntoIterator<Item = Step>) -> Desk {
    let brain = Scripted::new(steps);
    let (home, clock, world) =
        (testkit::temp_home(), Clock::manual(testkit::START), Arc::new(World::default()));
    let mut modules = modules(&brain, &world);
    modules.push(Box::new(Sources));
    let k = testkit::open(home.clone(), clock.clone(), modules);
    k.start().await.unwrap();
    Desk { k, home, clock, brain, world }
}

fn board(company: &str) -> Value {
    json!({"source":"lever","company":company})
}
fn visit(company: &str) -> Step {
    call("jobboards.list", board(company))
}
fn fetch(n: usize) -> Step {
    call("web.fetch", json!({"url":format!("https://example.test/report/{n}")}))
}
async fn finished(d: &Desk, conv: &str, words: &str) -> String {
    let run = text(&d.say(conv, words).await, "run_id");
    d.until(&run, "done").await;
    run
}

#[tokio::test(flavor = "multi_thread")]
async fn broad_goal_keeps_the_present_job_and_asks_only_what_changes_the_advice() {
    let d = desk([answer("Your audit experience fits weekend reviews. How many hours are available?")]).await;
    let chat = d.chat().await;
    let words = "I work full time in financial audit and want to earn more. What could I do?";
    let run = finished(&d, &chat, words).await;
    let turn = d.brain.last().unwrap();
    assert!(turn.text().contains(words));
    assert!(turn.had_mcp);
    for rule in [
        "Use the conversation and relevant supplied material first",
        "trade-off and a practical first step",
        "one or two short questions",
        "Do not launch searches",
        "does not imply leaving a job",
        "never a mandate to act",
    ] {
        assert!(turn.system.contains(rule), "{rule}");
    }
    assert!(!turn.system.contains("Choose sensible defaults instead of asking"));
    assert!(!turn.system.contains("Use tools for anything"));
    assert!(d.ok("runs.calls", json!({"id":run})).await.as_array().unwrap().is_empty());
    assert!(d.plans(&chat).await.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_live_correction_changes_scope_without_a_second_run_or_an_approval() {
    let d = desk([Step::AwaitSteer, answer("पहले अंतरराष्ट्रीय ग्राहकों के लिए एक नमूना बनाएँ।")]).await;
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Find more work").await, "run_id");
    d.turns(1).await;
    let steer = "नौकरी रखनी है। केवल अंतरराष्ट्रीय फ्रीलांस काम की योजना बताओ। अभी खोज मत करो।";
    let sent = d.ok("messages.send", json!({"conversation_id":chat,"text":steer,"mode":"steer"})).await;
    assert_eq!(sent["delivery"], "steered");
    assert_eq!(sent["run_id"], run);
    d.until(&run, "done").await;
    let turn = d.brain.last().unwrap();
    assert!(
        matches!(turn.steered.as_slice(), [chausar_providers::runtime::Input::Text { text }] if text == steer)
    );
    assert!(turn.system.contains("Stop the superseded work"));
    assert!(turn.system.contains("plan only or to plan first"));
    assert!(turn.system.contains("Keep earlier constraints"));
    assert!(turn.system.contains("skip questions or browsing"));
    assert!(turn.system.contains("mixed languages"));
    assert!(d.ok("approvals.list", json!({})).await.as_array().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn productive_research_continues_for_many_pages_without_confirmation() {
    let d = desk((0..45).map(fetch).chain([answer("Compared the reports.")])).await;
    let chat = d.chat().await;
    let run =
        finished(&d, &chat, "Compare all 45 reports, check their sources and cite the differences.").await;
    let turn = d.brain.last().unwrap();
    assert!(turn.system.contains("without another confirmation"));
    assert!(turn.system.contains("cite what supports the answer"));
    assert_eq!(turn.results.len(), 45);
    assert!(turn.results.iter().all(Result::is_ok));
    assert_eq!(d.ok("runs.calls", json!({"id":run})).await.as_array().unwrap().len(), 45);
    assert!(d.plans(&chat).await.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_burst_of_guesses_stops_before_dispatch_and_still_allows_a_useful_reply() {
    let batch = (0..22)
        .map(|n| {
            let company = if n % 2 == 0 { format!("missing{n}") } else { format!("empty{n}") };
            ("tools_call".into(), json!({"name":"jobboards_list","input":board(&company)}))
        })
        .collect();
    let d = desk([
        Step::CallAll(batch),
        fetch(1),
        call("fixture.find", json!({})),
        answer("I could not verify a match. How much time can you spare each week?"),
    ])
    .await;
    let chat = d.chat().await;
    let run = finished(&d, &chat, "मुझे कुछ अतिरिक्त आमदनी चाहिए।").await;
    let turn = d.brain.last().unwrap();
    let pause = turn.results[22].as_ref().unwrap_err();
    assert_eq!(pause.code, Code::NotAllowedNow);
    assert!(pause.recovery.as_ref().unwrap().contains("Stop searching"));
    assert!(turn.results[23].is_ok());
    let calls = d.ok("runs.calls", json!({"id":run})).await;
    let calls = calls.as_array().unwrap();
    let boards = calls.iter().filter(|c| c["name"] == "jobboards.list").count();
    assert!((4..=6).contains(&boards), "{calls:?}");
    assert_eq!(calls.len(), boards + 1);
    assert!(calls.iter().all(|c| c["state"] == "done" || c["state"] == "failed"));
    let said = d.said(&chat).await.join(" ");
    assert_eq!(said.matches("Research paused").count(), 1);
    assert!(said.contains("How much time"));
}

#[tokio::test(flavor = "multi_thread")]
async fn fresh_addresses_with_the_same_contents_do_not_count_as_new_evidence() {
    let pages = (0..12).map(|n| call("web.fetch", json!({"url":format!("https://mirror{n}.test")})));
    let d = desk(pages.chain([answer("All available copies contain one report.")])).await;
    let chat = d.chat().await;
    let run = finished(&d, &chat, "Find independent accounts.").await;
    assert_eq!(d.ok("runs.calls", json!({"id":run})).await.as_array().unwrap().len(), 5);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_timer_cannot_reset_a_stall_but_a_real_answer_can() {
    let d = desk([
        visit("missing1"),
        visit("empty2"),
        call("web.search", json!({"query":"x"})),
        call("runs.wait", json!({"minutes":1,"what":"the report"})),
        answer("Checking later."),
    ])
    .await;
    d.brain
        .then([
            visit("missing3"),
            fetch(7),
            call("messages.ask", json!({"question":"Which report should I check?"})),
            answer("I need a source."),
        ])
        .then([fetch(8), answer("I checked the annual report.")]);
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Research the latest results").await, "run_id");
    d.until(&run, "waiting").await;
    d.clock.advance(2 * MINUTE);
    d.turns(2).await;
    d.until(&run, "waiting").await;
    let turn = d.brain.last().unwrap();
    assert_eq!(turn.results[1].as_ref().unwrap_err().code, Code::NotAllowedNow);
    let page = d.ok("messages.list", json!({"conversation_id":chat})).await;
    let q = page
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|m| m["parts"].as_array().unwrap())
        .find(|p| p["type"] == "question")
        .unwrap();
    d.answer(q, "Check the annual report").await.unwrap();
    d.until(&run, "done").await;
    assert!(d.brain.last().unwrap().results[0].is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn named_boards_can_be_checked_even_when_every_listing_is_empty() {
    let targets: Vec<_> = (0..18).map(|n| format!("empty{n}")).collect();
    let d = desk(targets.iter().map(|target| visit(target)).chain([answer("No matches.")])).await;
    let chat = d.chat().await;
    let run = finished(&d, &chat, &format!("इन सभी कंपनियों की जाँच करें। {}", targets.join(", "))).await;
    assert!(d.brain.last().unwrap().results.iter().all(Result::is_ok));
    assert_eq!(d.ok("runs.calls", json!({"id":run})).await.as_array().unwrap().len(), 18);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pause_leaves_send_approval_and_non_chat_jobs_alone() {
    let d = desk([
        visit("missing1"),
        visit("missing2"),
        visit("missing3"),
        visit("missing4"),
        fetch(1),
        call("fixture.send", json!({"to":"Mira"})),
        answer("Waiting."),
    ])
    .await;
    d.brain.then([answer("Skipped.")]);
    d.brain.then((0..12).map(|n| visit(&format!("empty{n}"))).chain([answer("No matches.")]));
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Check open roles and tell Mira").await, "run_id");
    let waiting = d.until(&run, "waiting").await;
    assert_eq!(waiting["waiting"][0]["kind"], "approval");
    let turn = d.brain.last().unwrap();
    assert_eq!(turn.results[4].as_ref().unwrap_err().code, Code::NotAllowedNow);
    assert_eq!(turn.results[5].as_ref().unwrap()["status"], "waiting_for_owner");
    let approval = id(&d.ok("approvals.list", json!({})).await[0]);
    d.ok("approvals.answer", json!({"id":approval,"seen":testkit::seen(&approval),"approve":false})).await;
    d.until(&run, "done").await;
    d.ok("agents.ask", json!({"prompt":"Check the feeds", "tools":["jobboards.list"]})).await;
    let job = d.brain.last().unwrap();
    assert!(!job.system.contains("How to answer in chat"));
    assert_eq!(job.results.len(), 12);
    assert!(job.results.iter().all(Result::is_ok));
}

#[tokio::test(flavor = "multi_thread")]
async fn broad_board_sweeps_pause_even_with_postings_but_filtered_matches_can_continue() {
    let unfiltered = (0..9).map(|n| visit(&format!("undirected{n}")));
    let filtered = (0..20).map(|n| {
        call("jobboards.list", json!({"source":"lever","company":format!("firm{n}"),"search":"Analyst"}))
    });
    let d = desk(unfiltered.chain(filtered).chain([answer("Here are the matching roles.")])).await;
    let chat = d.chat().await;
    finished(&d, &chat, "Compare open analyst roles in a range of companies.").await;
    let turn = d.brain.last().unwrap();
    assert!(turn.results[..6].iter().all(Result::is_ok));
    assert!(turn.results[6..9].iter().all(|r| r.as_ref().is_err_and(|e| e.code == Code::NotAllowedNow)));
    assert!(turn.results[9..].iter().all(Result::is_ok));
    assert_eq!(d.said(&chat).await.join(" ").matches("Job searches paused").count(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn repeated_failure_of_a_given_target_stops_but_a_new_direct_source_still_works() {
    let d = desk([
        visit("missing"),
        visit("missing"),
        visit("missing"),
        visit("missing"),
        visit("empty3"),
        visit("art"),
        fetch(6),
        answer("I used your report instead."),
    ])
    .await;
    let chat = d.chat().await;
    finished(&d, &chat, "Check missing and the first part of https://example.test/report/6").await;
    let turn = d.brain.last().unwrap();
    assert_eq!(turn.results[3].as_ref().unwrap_err().code, Code::NotAllowedNow);
    assert_eq!(turn.results[5].as_ref().unwrap_err().code, Code::NotAllowedNow);
    assert!(turn.results[6].is_ok());
}
