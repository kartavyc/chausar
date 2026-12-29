//! A local, scripted window. No real desktop, permission or keyboard calls.
use super::*;
use chausar_computer::platform::{WindowReader, windows::Session};

impl WindowReader for Desk {
    fn current(&self) -> bool {
        !self.0.lock().unwrap().replaced
    }

    fn nodes(&self) -> Result<Vec<Node>> {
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
        assert_eq!(wins[0]["id"], NOTES);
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
        assert_eq!(desk.0.lock().unwrap().captured, [NOTES as u32]);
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

#[tokio::test]
async fn a_scripted_window_question_uses_only_the_selected_tree_then_releases_automatically() {
    let desk = Desk::default();
    desk.0.lock().unwrap().sibling = true;
    let brain = Scripted::new([
        call("computer.windows", json!({})),
        call("computer.tree", json!({"pid":NOTES})),
        answer("I read the reviewed text."),
    ]);
    let k = open_with(testkit::temp_home(), &desk, brain.clone());
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    allow(&c, NOTES, true).await;
    allow(&c, OTHER, true).await;
    let task = review(&c, &request(&c, "prepare").await).await;
    ok(&c, "computer.start_task", task).await;
    testkit::eventually("window question", || brain.last().is_some_and(|turn| turn.results.len() == 2)).await;
    let results = brain.last().unwrap().results;
    let windows = results[0].as_ref().unwrap().as_str().unwrap();
    let controls = results[1].as_ref().unwrap().as_str().unwrap();
    assert!(!windows.contains("Private sibling") && !windows.contains("Canvas"));
    assert!(controls.contains("Reviewed text") && !controls.contains("never-return"));
    assert!(desk.0.lock().unwrap().reads.is_empty());
    assert!(desk.0.lock().unwrap().writes.is_empty());
    tokio::time::timeout(std::time::Duration::from_secs(8), async {
        while ok(&c, "computer.status", json!({})).await["state"] != "idle" {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
    })
    .await
    .unwrap();
    k.shutdown().await;
}
