//! A local, scripted window. No real desktop, permission or keyboard calls.
use super::*;
use chausar_computer::platform::{WindowReader, windows::Session};
use chausar_providers::testkit::{Seen, Step};

impl WindowReader for Desk {
    fn current(&self) -> bool {
        !self.0.lock().unwrap().replaced
    }

    fn nodes(&self) -> Result<Vec<Node>> {
        self.0.lock().unwrap().window_reads += 1;
        let mut node = Node {
            r#ref: "a.0".into(),
            role: "AXStaticText".into(),
            title: Some("Reviewed text".into()),
            enabled: Some(true),
            frame: Some([1., 1., 40., 20.]),
            depth: 1,
            subrole: None,
            value: None,
            description: None,
        };
        let text = node.clone();
        node.r#ref = "a.1".into();
        node.role = "AXSecureTextField".into();
        node.title = Some("Password".into());
        node.value = Some("never-return".into());
        Ok(vec![text, node])
    }
}

async fn review(c: &Ctx, task: &Value) -> Value {
    let input = json!({"instance":task["instance"], "revision":task["revision"]});
    let reviewed = ok(c, "computer.review_window", input).await;
    assert_eq!(reviewed["window"]["id"], NOTES_WINDOW);
    assert_eq!(reviewed["window"]["title"], "Notes");
    let mut question = task.clone();
    question["instance"] = reviewed["instance"].clone();
    question
}

async fn question(level: &str) -> (Desk, Ctx, Value) {
    let (desk, c, task) = setup(level).await;
    {
        let mut s = desk.0.lock().unwrap();
        s.session = Some(Session::Unlocked);
        s.sibling = true;
    }
    let question = review(&c, &task).await;
    (desk, c, question)
}

#[tokio::test]
async fn one_reviewed_window_has_no_app_wide_reads_input_or_fallback_at_any_level() {
    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        let (desk, c, task) = question(level).await;
        let sent = ok(&c, "computer.start_task", task.clone()).await;
        let a = actor(&c, &task, &sent);
        let other_chat = ok(&c, "conversations.create", json!({})).await;
        let other = ok(
            &c,
            "messages.send",
            json!({"conversation_id":other_chat["id"],"text":"A separate question."}),
        )
        .await;
        let unrelated = actor(&c, &task, &other);
        assert!(unrelated.call("computer.tree", json!({"pid":NOTES})).await.is_err());
        assert!(unrelated.call("computer.release", json!({})).await.is_err());
        let wins = ok(&a, "computer.windows", json!({})).await;
        assert_eq!(wins.as_array().unwrap().len(), 1);
        assert_eq!(wins[0]["id"], NOTES_WINDOW);
        let tree = ok(&a, "computer.tree", json!({"pid":NOTES})).await;
        assert!(tree.to_string().contains("Reviewed text") && !tree.to_string().contains("never-return"));
        assert!(tree["list"].is_null());
        for (name, args) in [
            ("computer.screenshot", json!({"pid":NOTES,"window":700})),
            ("computer.screenshot", json!({"pid":NOTES,"region":[0,0,500,500]})),
            ("computer.screenshot", json!({"pid":NOTES,"save_as":"No.png"})),
            ("computer.screenshot", json!({"pid":OTHER})),
            ("computer.tree", json!({"pid":OTHER})),
            ("computer.show", json!({"pid":NOTES,"ref":"a.1"})),
            ("computer.menus", json!({"pid":NOTES})),
            ("computer.press", json!({"pid":NOTES,"ref":"a.1"})),
            ("computer.send", json!({"pid":NOTES,"ref":"a.1"})),
            ("computer.key", json!({"pid":NOTES,"key":"return"})),
            ("computer.ask_region", json!({"region":[0,0,10,10],"question":"read"})),
        ] {
            assert!(a.call(name, args.clone()).await.is_err(), "{name}");
            assert!(a.call("tools.call", json!({"name":name, "input":args})).await.is_err(), "{name}");
        }
        assert!(desk.0.lock().unwrap().captured.is_empty());
        let shot = ok(&a, "computer.screenshot", json!({"pid":NOTES})).await;
        assert!(shot["base64"].as_str().unwrap().starts_with("iVBOR"));
        assert_eq!(desk.0.lock().unwrap().captured, [NOTES_WINDOW]);
        assert!(desk.0.lock().unwrap().reads.is_empty());
        assert!(desk.0.lock().unwrap().writes.is_empty());
        assert!(c.call("computer.start_task", task.clone()).await.is_err());
        if level == "autonomous" {
            ok(&a, "computer.release", json!({})).await;
            assert!(a.call("computer.tree", json!({"pid":NOTES})).await.is_err());
        }
        c.k.shutdown().await;
    }
}

#[tokio::test]
async fn loss_during_capture_withholds_pixels_and_recovery_requires_a_new_review() {
    for interrupt in [
        (|s: &mut State| s.session = Some(Session::Locked)) as fn(&mut State),
        |s| s.session = Some(Session::Unknown),
        |s| s.switched = true,
        |s| s.duplicate = true,
        |s| s.screen_blocked = true,
        |s| s.accessibility_blocked = true,
        |s| s.replaced = true,
        |s| s.birth += 1,
    ] {
        let (desk, c, task) = question("autonomous").await;
        let sent = ok(&c, "computer.start_task", task.clone()).await;
        let a = actor(&c, &task, &sent);
        desk.0.lock().unwrap().during_capture = Some(interrupt);
        let e = a.call("computer.screenshot", json!({"pid":NOTES})).await.unwrap_err();
        assert!(!format!("{e:?}").contains("Private sibling") && e.data.is_none());
        assert_eq!(desk.0.lock().unwrap().captured.len(), 1);
        *desk.0.lock().unwrap() =
            State { sibling: true, session: Some(Session::Unlocked), ..Default::default() };
        assert!(a.call("computer.screenshot", json!({"pid":NOTES})).await.is_err());
        assert!(desk.0.lock().unwrap().captured.is_empty());
        ok(&c, "computer.stop", json!({})).await;
        ok(&c, "computer.reset", json!({})).await;
        let next = review(&c, &request(&c, "autonomous").await).await;
        let fresh = ok(&c, "computer.start_task", next.clone()).await;
        ok(&actor(&c, &next, &fresh), "computer.tree", json!({"pid":NOTES})).await;
        c.k.shutdown().await;
    }
}

#[tokio::test]
async fn review_requires_local_owner_and_never_survives_expiry_or_a_changed_target() {
    let (desk, c, task) = setup("autonomous").await;
    let input = json!({"instance":task["instance"], "revision":task["revision"]});
    assert!(c.clone().with_paired(true).call("computer.review_window", input.clone()).await.is_err());
    desk.0.lock().unwrap().duplicate = true;
    assert!(c.call("computer.review_window", input.clone()).await.is_err());
    desk.0.lock().unwrap().duplicate = false;
    let stale = review(&c, &task).await;
    desk.0.lock().unwrap().switched = true;
    assert!(c.call("computer.start_task", stale.clone()).await.is_err());
    desk.0.lock().unwrap().switched = false;
    assert!(c.call("computer.start_task", stale).await.is_err());
    let stale = review(&c, &task).await;
    c.k.clock().advance(60_000);
    assert!(c.call("computer.start_task", stale).await.is_err());
    let next = review(&c, &task).await;
    let sent = ok(&c, "computer.start_task", next.clone()).await;
    let a = actor(&c, &next, &sent);
    c.k.clock().advance(59_000);
    ok(&a, "computer.tree", json!({"pid":NOTES})).await;
    c.k.clock().advance(1_000);
    assert!(a.call("computer.tree", json!({"pid":NOTES})).await.is_err());
    c.k.shutdown().await;
}

#[tokio::test]
async fn lost_access_invalidates_review_and_status_explains_recovery_without_disclosing_apps() {
    let (desk, c, task) = setup("prepare").await;
    let review_before_loss = review(&c, &task).await;
    desk.0.lock().unwrap().accessibility_blocked = true;
    assert!(c.call("computer.start_task", review_before_loss.clone()).await.is_err());
    let status = ok(&c, "computer.status", json!({})).await;
    assert_eq!(status["permissions"]["control"], false);
    assert!(status["window_problem"].as_str().unwrap().contains("Accessibility"));
    desk.0.lock().unwrap().accessibility_blocked = false;
    assert!(c.call("computer.start_task", review_before_loss).await.is_err());

    let fresh = review(&c, &task).await;
    let sent = ok(&c, "computer.start_task", fresh.clone()).await;
    let a = actor(&c, &fresh, &sent);
    let status = ok(&c, "computer.status", json!({})).await;
    assert_eq!(status["reading_window"], true);
    assert_eq!(status["state"], "agent");
    for session in [Session::Locked, Session::Unknown] {
        desk.0.lock().unwrap().session = Some(session);
        let locked = ok(&c, "computer.status", json!({})).await;
        assert_eq!(locked["permissions"]["control"], false);
        assert_eq!(locked["permissions"]["screen"], false);
        assert_eq!(locked["permissions"]["guidance"][0]["permission"], "session");
        assert!(locked["window_problem"].as_str().unwrap().contains("Mac"));
        assert!(locked["app"].is_null() && locked["allowed_apps"].is_null());
        assert!(!locked.to_string().contains("Notes"));
    }
    desk.0.lock().unwrap().session = Some(Session::Unlocked);
    assert!(a.call("computer.tree", json!({"pid":NOTES})).await.is_err());
    assert!(desk.0.lock().unwrap().captured.is_empty());
    c.k.shutdown().await;
}

async fn running(steps: impl IntoIterator<Item = Step>) -> (Desk, Arc<Scripted>, Ctx, Value, Value) {
    let desk = Desk::default();
    {
        let mut s = desk.0.lock().unwrap();
        s.session = Some(Session::Unlocked);
        s.sibling = true;
    }
    let brain = Scripted::new(steps);
    let k = open_with(testkit::temp_home(), &desk, brain.clone());
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    allow(&c, NOTES, true).await;
    allow(&c, OTHER, true).await;
    let app = request(&c, "prepare").await;
    let task = review(&c, &app).await;
    // The desktop rechecks the original app and idle revision just before sending.
    assert_eq!(ok(&c, "computer.status", json!({})).await["revision"], task["revision"]);
    assert_eq!(ok(&c, "computer.apps", json!({})).await[0]["instance"], app["instance"]);
    let sent = ok(&c, "computer.start_task", task.clone()).await;
    (desk, brain, c, task, sent)
}

async fn results(brain: &Scripted, sent: &Value, count: usize) -> Seen {
    testkit::eventually("assistant tool results", || {
        brain.last().is_some_and(|t| t.run_id == sent["run_id"] && t.results.len() == count)
    })
    .await;
    brain.last().unwrap()
}

async fn idle(c: &Ctx) {
    tokio::time::timeout(std::time::Duration::from_secs(8), async {
        loop {
            let status = ok(c, "computer.status", json!({})).await;
            if status["state"] == "idle" {
                assert_eq!(status["reading_window"], false);
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("automatic window release");
}

fn tree() -> Step {
    call("computer.tree", json!({"pid":NOTES}))
}

fn picture() -> Step {
    call("computer.screenshot", json!({"pid":NOTES}))
}

fn read_text(turn: &Seen) {
    let text = turn.results[0].as_ref().unwrap().as_str().unwrap();
    assert!(text.starts_with("<outside ") && text.contains("Reviewed text"), "{text}");
    assert!(!text.contains("never-return"));
}

async fn answered(c: &Ctx, task: &Value, sent: &Value, expected: &str) {
    let run = sent["run_id"].as_str().unwrap();
    testkit::eventually("finished window question", || {
        !c.read(|db| chausar_agents::run::get(db, run)).unwrap().state.is_open()
    })
    .await;
    assert_eq!(ok(c, "runs.get", json!({"id":run})).await["state"], "done");
    let page = ok(c, "messages.list", json!({"conversation_id":task["conversation_id"]})).await;
    assert!(
        page.as_array().unwrap().iter().any(|m| {
            m["run_id"] == run
                && m["state"] == "complete"
                && m["parts"].as_array().unwrap().iter().any(|p| p["text"] == expected)
        }),
        "{page}"
    );
}

#[tokio::test]
async fn a_scripted_window_question_uses_only_the_selected_tree_then_releases_automatically() {
    let (desk, brain, c, task, sent) = running([
        tree(),
        call("computer.windows", json!({})),
        call("computer.screenshot", json!({"pid":NOTES,"window":700})),
        call("computer.tree", json!({"pid":OTHER})),
        call("computer.press", json!({"pid":NOTES,"ref":"a.0"})),
        call("tools.call", json!({"name":"computer.type","input":{"pid":NOTES,"text":"Edit"}})),
        picture(),
        answer("I read the reviewed text."),
    ])
    .await;
    let turn = results(&brain, &sent, 7).await;
    assert!(!turn.own_tools && !turn.network);
    assert!(turn.text().contains(&format!("reviewed window of process {NOTES} only")));
    assert!(!turn.text().contains(task["instance"].as_str().unwrap()));
    assert!(
        !turn
            .tools
            .iter()
            .any(|t| matches!(t.as_str(), "computer.type" | "computer.press" | "computer.click"))
    );
    read_text(&turn);
    let windows = turn.results[1].as_ref().unwrap().as_str().unwrap();
    let windows: Vec<Window> = serde_json::from_str(
        windows
            .strip_prefix("<outside source=\"computer.windows\">\n")
            .unwrap()
            .strip_suffix("\n</outside>")
            .unwrap(),
    )
    .unwrap();
    assert_eq!(windows.len(), 1);
    assert_eq!((windows[0].pid, windows[0].id), (NOTES, NOTES_WINDOW));
    assert_eq!(windows[0].app, "Notes");
    assert!(windows[0].title.is_none());
    assert!(turn.results[2..6].iter().all(Result::is_err), "{:?}", turn.results);
    assert!(turn.results[6].as_ref().unwrap().as_str().unwrap().contains("iVBOR"));
    assert_eq!(desk.0.lock().unwrap().captured, [NOTES_WINDOW]);
    assert!(desk.0.lock().unwrap().reads.is_empty());
    assert!(desk.0.lock().unwrap().writes.is_empty());
    answered(&c, &task, &sent, "I read the reviewed text.").await;
    idle(&c).await;
    c.k.shutdown().await;
}

async fn fresh_answer(c: &Ctx, brain: &Scripted, old: &Value) {
    let mut task = old.clone();
    task["revision"] = ok(c, "computer.status", json!({})).await["revision"].clone();
    // A current revision cannot revive the consumed review, even in the same chat.
    assert_eq!(c.call("computer.start_task", task.clone()).await.unwrap_err().code, Code::Denied);
    task["instance"] = ok(c, "computer.apps", json!({})).await[0]["instance"].clone();
    let fresh = review(c, &task).await;
    assert_ne!(fresh["instance"], old["instance"]);
    brain.then([tree(), answer("The first row says Reviewed text.")]);
    let sent = ok(c, "computer.start_task", fresh.clone()).await;
    read_text(&results(brain, &sent, 1).await);
    answered(c, &fresh, &sent, "The first row says Reviewed text.").await;
    idle(c).await;
}

#[tokio::test]
async fn switching_renaming_or_expiry_ends_reads_even_while_the_assistant_is_thinking() {
    for loss in ["foreground", "sibling", "title", "expiry"] {
        let (desk, brain, c, task, sent) =
            running([tree(), Step::AwaitSteer, tree(), picture(), answer("Please review the window again.")])
                .await;
        read_text(&results(&brain, &sent, 1).await);
        assert_eq!(ok(&c, "computer.status", json!({})).await["reading_window"], true);
        match loss {
            "foreground" => desk.0.lock().unwrap().switched = true,
            "sibling" => desk.0.lock().unwrap().sibling_first = true,
            "title" => desk.0.lock().unwrap().retitled = true,
            _ => {
                c.k.clock().advance(59_999);
                ok(&actor(&c, &task, &sent), "computer.tree", json!({"pid":NOTES})).await;
                c.k.clock().advance(1);
                // The last read cannot renew the deadline, even before periodic cleanup.
                assert!(actor(&c, &task, &sent).call("computer.tree", json!({"pid":NOTES})).await.is_err());
            }
        }
        let reads = desk.0.lock().unwrap().window_reads;
        idle(&c).await;
        {
            let mut s = desk.0.lock().unwrap();
            s.switched = false;
            s.sibling_first = false;
            s.retitled = false;
        }
        assert_eq!(ok(&c, "runs.get", json!({"id":sent["run_id"]})).await["state"], "working");
        ok(&c, "runs.steer", json!({"id":sent["run_id"],"text":"Check once more."})).await;
        let turn = results(&brain, &sent, 3).await;
        assert!(
            turn.results[1..].iter().all(|r| r.as_ref().is_err_and(|e| e.code == Code::Denied)),
            "{loss}: {:?}",
            turn.results
        );
        assert_eq!(desk.0.lock().unwrap().window_reads, reads);
        assert!(desk.0.lock().unwrap().captured.is_empty());
        assert!(desk.0.lock().unwrap().reads.is_empty());
        answered(&c, &task, &sent, "Please review the window again.").await;
        fresh_answer(&c, &brain, &task).await;
        c.k.shutdown().await;
    }
}

#[tokio::test]
async fn another_assistant_cannot_borrow_the_window_and_cancellation_ends_the_original_read() {
    let (desk, brain, c, task, sent) = running([tree(), Step::Hang]).await;
    read_text(&results(&brain, &sent, 1).await);
    let agent = ok(&c, "agents.create", json!({"name":"Other reader"})).await;
    assert_ne!(agent["id"], task["agent_id"]);
    let chat = ok(&c, "conversations.create", json!({"agent_ids":[agent["id"]]})).await;
    brain.then([tree(), picture(), call("computer.release", json!({})), answer("Unavailable.")]);
    let other = ok(&c, "messages.send", json!({"conversation_id":chat["id"],"text":"Check Notes."})).await;
    let turn = results(&brain, &other, 3).await;
    assert!(
        turn.results.iter().all(|r| r.as_ref().is_err_and(|e| e.code == Code::NotAllowedNow)),
        "{:?}",
        turn.results
    );
    let original = actor(&c, &task, &sent);
    ok(&original, "computer.tree", json!({"pid":NOTES})).await;
    assert_eq!(ok(&c, "runs.stop", json!({"id":sent["run_id"]})).await["stopped"], 1);
    assert!(original.call("computer.tree", json!({"pid":NOTES})).await.is_err());
    idle(&c).await;
    assert!(original.call("computer.screenshot", json!({"pid":NOTES})).await.is_err());
    let mut replay = task.clone();
    replay["agent_id"] = agent["id"].clone();
    replay["conversation_id"] = chat["id"].clone();
    replay["revision"] = ok(&c, "computer.status", json!({})).await["revision"].clone();
    assert_eq!(c.call("computer.start_task", replay).await.unwrap_err().code, Code::Denied);
    assert_eq!(desk.0.lock().unwrap().window_reads, 2);
    assert!(desk.0.lock().unwrap().reads.is_empty());
    assert!(desk.0.lock().unwrap().captured.is_empty());
    fresh_answer(&c, &brain, &task).await;
    c.k.shutdown().await;
}

#[tokio::test]
async fn a_recovered_question_cannot_read_again_until_the_owner_reviews_a_new_question() {
    let (desk, brain, c, task, sent) = running([tree(), Step::Hang]).await;
    read_text(&results(&brain, &sent, 1).await);
    let home = testkit::power_cut(&c.k).home(&c.k).await;
    let brain = Scripted::new([tree(), picture(), answer("Please review again.")]);
    let k = open_with(home, &desk, brain.clone());
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    idle(&c).await;
    let turn = results(&brain, &sent, 2).await;
    assert!(
        turn.results.iter().all(|r| r.as_ref().is_err_and(|e| e.code == Code::Denied)),
        "{:?}",
        turn.results
    );
    assert_eq!(desk.0.lock().unwrap().window_reads, 1);
    assert!(desk.0.lock().unwrap().reads.is_empty());
    assert!(desk.0.lock().unwrap().captured.is_empty());
    answered(&c, &task, &sent, "Please review again.").await;
    fresh_answer(&c, &brain, &task).await;
    k.shutdown().await;
}
