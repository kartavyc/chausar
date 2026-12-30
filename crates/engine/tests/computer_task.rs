//! Real chat, session and approval operations. Worker tests use a scripted
//! provider. Only the two fictional apps can receive reads or input.
use chausar_agents::run::{NewRun, RunKind, flow};
use chausar_computer::ComputerModule;
use chausar_computer::ops::Native;
use chausar_computer::platform::{App, Capture, Computer, Node, Permissions, Window};
use chausar_kernel::{Actor, Clock, Code, Ctx, Error, Home, Kernel, Module, Result, Setup, testkit};
use chausar_providers::testkit::{Scripted, answer, call};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

#[path = "computer_task/window.rs"]
mod window;

const NOTES: i32 = 42;
const OTHER: i32 = 88;
const NOTES_WINDOW: u32 = 501;

#[derive(Default)]
struct State {
    birth: u64,
    closed: bool,
    reads: Vec<i32>,
    writes: Vec<i32>,
    screen_blocked: bool,
    accessibility_blocked: bool,
    capture_failed: bool,
    session: Option<chausar_computer::platform::windows::Session>,
    duplicate: bool,
    switched: bool,
    retitled: bool,
    window_reads: usize,
    replaced: bool,
    during_capture: Option<fn(&mut State)>,
    captured: Vec<u32>,
    sibling: bool,
    sibling_first: bool,
}

#[derive(Clone, Default)]
struct Desk(Arc<Mutex<State>>);

impl Module for Desk {
    fn name(&self) -> &'static str {
        "fictional_apps"
    }
    fn register(&self, s: &mut Setup) {
        s.provide(Arc::new(Native(Box::new(self.clone()))));
    }
}

impl Computer for Desk {
    fn mac_session(&self) -> Option<chausar_computer::platform::windows::Session> {
        self.0.lock().unwrap().session
    }
    fn window_reader(&self, window: &Window) -> Option<Arc<dyn chausar_computer::platform::WindowReader>> {
        (window.pid == NOTES && window.id == NOTES_WINDOW).then(|| Arc::new(self.clone()) as _)
    }
    fn permissions(&self) -> Permissions {
        let state = self.0.lock().unwrap();
        Permissions {
            platform: "macos".into(),
            verified: false,
            control: !state.accessibility_blocked,
            screen: !state.screen_blocked,
            guidance: vec![],
        }
    }
    fn process_start(&self, pid: i32) -> Option<u64> {
        Some(if pid == NOTES { self.0.lock().unwrap().birth + 1 } else { 100 })
    }
    fn apps(&self) -> Result<Vec<App>> {
        let closed = self.0.lock().unwrap().closed;
        Ok([(NOTES, "Notes"), (OTHER, "Canvas")]
            .into_iter()
            .filter(|(pid, _)| !closed || *pid != NOTES)
            .map(|(pid, name)| App {
                pid,
                name: name.into(),
                bundle_id: Some(format!("fixture.{pid}")),
                path: None,
            })
            .collect())
    }
    fn windows(&self) -> Result<Vec<Window>> {
        let mut windows: Vec<Window> = self
            .apps()?
            .into_iter()
            .map(|a| Window {
                id: if a.pid == NOTES { NOTES_WINDOW } else { a.pid as u32 },
                pid: a.pid,
                app: a.name.clone(),
                title: Some(a.name),
                bounds: [0., 0., 200., 200.],
                layer: 0,
            })
            .collect();
        let state = self.0.lock().unwrap();
        if state.retitled {
            windows[0].title = Some("A different document".into());
        }
        if state.duplicate || state.sibling {
            let mut sibling = windows[0].clone();
            sibling.id = 700;
            if !state.duplicate {
                sibling.title = Some("Private sibling".into());
            }
            if state.sibling_first {
                windows.insert(0, sibling);
            } else {
                windows.push(sibling);
            }
        }
        Ok(windows)
    }
    fn tree(&self, pid: i32, _: usize) -> Result<Vec<Node>> {
        self.0.lock().unwrap().reads.push(pid);
        Ok(vec![Node {
            r#ref: "a.1".into(),
            role: "AXRow".into(),
            title: Some("First".into()),
            enabled: Some(true),
            frame: Some([1., 1., 40., 20.]),
            depth: 1,
            subrole: None,
            value: None,
            description: None,
        }])
    }
    fn press(&self, pid: i32, _: &str) -> Result<()> {
        self.0.lock().unwrap().writes.push(pid);
        Ok(())
    }
    fn launch(&self, _: &str) -> Result<Option<i32>> {
        self.press(0, "")?;
        Ok(None)
    }
    fn focus(&self, pid: i32) -> Result<()> {
        self.press(pid, "")
    }
    fn frontmost(&self) -> Result<Option<i32>> {
        Ok(Some(if self.0.lock().unwrap().switched { NOTES } else { OTHER }))
    }
    fn set_value(&self, pid: i32, _: &str, _: &str) -> Result<()> {
        self.press(pid, "")
    }
    fn click(&self, _: f64, _: f64, _: bool, _: u32) -> Result<()> {
        self.press(OTHER, "")
    }
    fn type_text(&self, pid: i32, _: &str) -> Result<()> {
        self.press(pid, "")
    }
    fn key(&self, pid: i32, _: &str) -> Result<()> {
        self.press(pid, "")
    }
    fn scroll(&self, _: f64, _: f64, _: f64, _: f64) -> Result<()> {
        self.press(OTHER, "")
    }
    fn screenshot(&self, source: Capture<'_>) -> Result<Vec<u8>> {
        let Capture::Window(_, window) = source;
        {
            let mut state = self.0.lock().unwrap();
            if state.sibling {
                state.captured.push(window.id);
                if let Some(action) = state.during_capture.take() {
                    action(&mut state);
                }
                return Ok(include_bytes!("../../../apps/desktop/src-tauri/icons/32x32.png").to_vec());
            }
        }
        self.press(0, "")?;
        if self.0.lock().unwrap().capture_failed {
            return Err(Error::unavailable("Capture failed for private fixture window: Draft invoice"));
        }
        Ok(vec![])
    }
    fn focused(&self, _: i32) -> Result<Option<Node>> {
        Ok(None)
    }
    fn owner_at(&self, _: f64, _: f64) -> Result<Option<i32>> {
        Ok(Some(OTHER))
    }
}

fn open(home: Home, desk: &Desk) -> Kernel {
    open_with(home, desk, Scripted::echo())
}

fn open_with(home: Home, desk: &Desk, brain: Arc<Scripted>) -> Kernel {
    testkit::open(
        home,
        Clock::manual(testkit::START),
        vec![
            Box::new(chausar_providers::testkit::module(brain)),
            Box::new(chausar_agents::Agents),
            Box::new(ComputerModule),
            Box::new(desk.clone()),
        ],
    )
}

async fn ok(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}
async fn allow(c: &Ctx, pid: i32, allowed: bool) {
    ok(c, "computer.allow_app", json!({"app":format!("fixture.{pid}"),"name":"Fixture","allowed":allowed}))
        .await;
}
async fn request(c: &Ctx, level: &str) -> Value {
    let chat = ok(c, "conversations.create", json!({})).await;
    let id = &chat["agent_ids"][0];
    ok(c, "agents.update", json!({"id":id,"autonomy":level})).await;
    let status = ok(c, "computer.status", json!({})).await;
    let apps = ok(c, "computer.apps", json!({})).await;
    assert_eq!(apps[0]["allowed"], true);
    assert_eq!(apps[1]["allowed"], true);
    json!({"conversation_id":chat["id"],"agent_id":id,"text":"Check the first row.",
        "instance":apps[0]["instance"],"pid":NOTES,"revision":status["revision"]})
}
async fn setup(level: &str) -> (Desk, Ctx, Value) {
    let desk = Desk::default();
    let c = testkit::owner(&open(testkit::temp_home(), &desk));
    allow(&c, NOTES, true).await;
    allow(&c, OTHER, true).await;
    let task = request(&c, level).await;
    (desk, c, task)
}
fn actor(c: &Ctx, task: &Value, run: &Value) -> Ctx {
    c.k.ctx(
        Actor::Agent {
            agent_id: task["agent_id"].as_str().unwrap().into(),
            run_id: run["run_id"].as_str().unwrap().into(),
        },
        c.workspace().ok(),
    )
}

#[tokio::test]
async fn only_the_selected_process_is_seen_or_touched_at_every_level() {
    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        let (desk, c, task) = setup(level).await;
        let sent = ok(&c, "computer.start_task", task.clone()).await;
        let a = actor(&c, &task, &sent);
        let apps = ok(&a, "computer.apps", json!({})).await;
        assert_eq!(apps.as_array().unwrap().len(), 1);
        assert_eq!(apps[0]["pid"], NOTES);
        assert!(apps[0].get("instance").is_none());
        let wins = ok(&a, "computer.windows", json!({})).await;
        assert_eq!(wins.as_array().unwrap().len(), 1);
        assert_eq!(wins[0]["pid"], NOTES);
        for (name, input) in [
            ("computer.tree", json!({"pid":OTHER})),
            ("computer.menus", json!({"pid":OTHER})),
            ("computer.show", json!({"pid":OTHER,"ref":"a.1"})),
            ("computer.press", json!({"pid":OTHER,"ref":"a.1"})),
            ("computer.send", json!({"pid":OTHER,"ref":"a.1"})),
            ("computer.delete", json!({"pid":OTHER,"ref":"a.1"})),
            ("computer.screenshot", json!({"pid":OTHER})),
            ("computer.launch", json!({"app":"fixture.88"})),
            ("computer.launch", json!({"app":"fixture.42"})),
            ("computer.history", json!({})),
            ("computer.click", json!({"pid":NOTES,"x":1,"y":1})),
        ] {
            for (op, args) in [(name, input.clone()), ("tools.call", json!({"name":name,"input":input}))] {
                let e = a.call(op, args).await.unwrap_err();
                assert_eq!(e.code, Code::Denied, "{level} {name} via {op}: {e:?}");
            }
        }
        assert!(desk.0.lock().unwrap().reads.is_empty());
        assert!(desk.0.lock().unwrap().writes.is_empty());
        ok(&a, "tools.call", json!({"name":"computer.tree","input":{"pid":NOTES}})).await;
        if level == "autonomous" {
            ok(&a, "computer.press", json!({"pid":NOTES,"ref":"a.1"})).await;
            assert_eq!(desk.0.lock().unwrap().writes, [NOTES]);
        }
        assert!(desk.0.lock().unwrap().reads.iter().all(|p| *p == NOTES));
        assert_eq!(ok(&c, "computer.status", json!({})).await["allowed_apps"].as_object().unwrap().len(), 2);
        c.k.shutdown().await;
    }
}

#[tokio::test]
async fn only_the_host_can_start_a_fresh_run_and_no_helper_inherits_workspace_access() {
    let (_, c, task) = setup("autonomous").await;
    let remote = c.clone().with_paired(true);
    assert!(remote.call("computer.start_task", task.clone()).await.is_err());
    let mut forged = task.clone();
    forged["pid"] = json!(OTHER);
    assert!(c.call("computer.start_task", forged).await.is_err());
    let sent = ok(&c, "computer.start_task", task.clone()).await;
    let a = actor(&c, &task, &sent);
    let chat = ok(&c, "conversations.get", json!({"id":task["conversation_id"]})).await;
    assert_eq!(chat["title"], task["text"]);
    assert_eq!(chat["active"][0]["id"], sent["run_id"]);
    let message = ok(&c, "messages.get", json!({"id":sent["message_id"]})).await;
    assert_eq!(message["parts"][0]["text"], task["text"]);
    assert!(!message.to_string().contains(task["instance"].as_str().unwrap()));
    assert!(c.call("computer.start_task", task.clone()).await.is_err());
    assert!(a.call("computer.start_task", task.clone()).await.is_err());
    assert!(
        c.call("messages.edit", json!({"id":sent["message_id"],"text":"Try again","rerun":true}))
            .await
            .is_err()
    );
    let child = c
        .write(|tx| {
            let n = NewRun::new(
                task["conversation_id"].as_str().unwrap(),
                task["agent_id"].as_str().unwrap(),
                RunKind::Chat,
                "Help",
                &a.actor,
            );
            flow::start(tx, c.workspace()?, n)
        })
        .unwrap();
    let helper = actor(&c, &task, &json!({"run_id":child}));
    assert!(helper.call("computer.tree", json!({"pid":OTHER})).await.is_err());
    let chat = ok(&c, "conversations.create", json!({})).await;
    let other = ok(&c, "messages.send", json!({"conversation_id":chat["id"],"text":"Ordinary chat"})).await;
    let unrelated = actor(&c, &task, &other);
    assert_eq!(ok(&unrelated, "computer.apps", json!({})).await.as_array().unwrap().len(), 2);
    assert!(a.call("computer.tree", json!({"pid":OTHER})).await.is_err());
    c.k.shutdown().await;
}

#[tokio::test]
async fn close_reuse_and_host_restart_each_require_a_fresh_selection() {
    let (desk, c, task) = setup("autonomous").await;
    let sent = ok(&c, "computer.start_task", task.clone()).await;
    let a = actor(&c, &task, &sent);
    desk.0.lock().unwrap().closed = true;
    assert!(a.call("computer.tree", json!({"pid":NOTES})).await.is_err());
    desk.0.lock().unwrap().closed = false;
    let new = request(&c, "autonomous").await;
    assert_ne!(new["instance"], task["instance"]);
    assert!(a.call("computer.tree", json!({"pid":NOTES})).await.is_err());
    let next = ok(&c, "computer.start_task", new.clone()).await;
    let b = actor(&c, &new, &next);
    // The app quit between observations. Name, path, bundle and PID all match.
    desk.0.lock().unwrap().birth += 1;
    assert!(b.call("computer.tree", json!({"pid":NOTES})).await.is_err());
    let latest = request(&c, "autonomous").await;
    let sent = ok(&c, "computer.start_task", latest.clone()).await;
    let home = Home::new(c.k.home().root());
    c.k.shutdown().await;
    let owner = testkit::owner(&open(home, &desk));
    let resumed = actor(&owner, &latest, &sent);
    assert_ne!(ok(&owner, "computer.apps", json!({})).await[0]["instance"], latest["instance"]);
    for pid in [NOTES, OTHER] {
        assert!(resumed.call("computer.tree", json!({"pid":pid})).await.is_err());
    }
    assert!(desk.0.lock().unwrap().reads.is_empty());
    owner.k.shutdown().await;
}

#[tokio::test]
async fn revoke_and_stop_cannot_be_undone_for_an_existing_run() {
    for stop in [false, true] {
        let (desk, c, task) = setup("autonomous").await;
        let sent = ok(&c, "computer.start_task", task.clone()).await;
        let a = actor(&c, &task, &sent);
        if stop {
            ok(&c, "computer.stop", json!({})).await;
            ok(&c, "computer.reset", json!({})).await;
        } else {
            allow(&c, NOTES, false).await;
            allow(&c, NOTES, true).await;
        }
        let fresh = request(&c, "autonomous").await;
        assert_ne!(fresh["instance"], task["instance"]);
        assert!(a.call("computer.tree", json!({"pid":NOTES})).await.is_err());
        assert!(desk.0.lock().unwrap().reads.is_empty());
        c.k.shutdown().await;
    }
}

#[tokio::test]
async fn an_approval_edit_and_a_reopened_process_cannot_redirect_the_press() {
    let (desk, c, task) = setup("suggest").await;
    let sent = ok(&c, "computer.start_task", task.clone()).await;
    let a = actor(&c, &task, &sent);
    ok(&a, "computer.tree", json!({"pid":NOTES})).await;
    let asked = a.call("computer.press", json!({"pid":NOTES,"ref":"a.1"})).await.unwrap_err();
    assert_eq!(asked.code, Code::ApprovalRequired, "{asked:?}");
    let id = asked.data.unwrap()["approval_id"].clone();
    let seen = testkit::seen(&id);
    let reads = desk.0.lock().unwrap().reads.len();
    let edited = json!({"id":id,"input":{"pid":OTHER,"ref":"a.1"}});
    assert!(c.call("approvals.preview", edited).await.is_err());
    desk.0.lock().unwrap().birth += 1;
    assert!(c.call("approvals.answer", json!({"id":id,"approve":true,"seen":seen})).await.is_err());
    assert_eq!(desk.0.lock().unwrap().reads.len(), reads);
    assert!(desk.0.lock().unwrap().writes.is_empty());
    c.k.shutdown().await;
}

#[tokio::test]
async fn a_scripted_agent_receives_host_guidance_and_no_private_capture_errors() {
    for screen_blocked in [true, false] {
        let desk = Desk::default();
        {
            let mut state = desk.0.lock().unwrap();
            state.screen_blocked = screen_blocked;
            state.capture_failed = true;
        }
        let brain = Scripted::new([
            call("computer.status", json!({})),
            call("computer.screenshot", json!({"pid":NOTES})),
            call("computer.tree", json!({"pid":NOTES})),
            answer("I checked what is available."),
        ]);
        let k = open_with(testkit::temp_home(), &desk, brain.clone());
        k.start().await.unwrap();
        let owner = testkit::owner(&k);
        allow(&owner, NOTES, true).await;
        let chat = ok(&owner, "conversations.create", json!({})).await;
        ok(
            &owner,
            "messages.send",
            json!({"conversation_id":chat["id"],"text":"Read the selected test app."}),
        )
        .await;
        testkit::eventually("scripted computer tool results", || {
            brain.last().is_some_and(|turn| turn.results.len() == 3)
        })
        .await;
        let results = brain.last().unwrap().results;
        let status = results[0].as_ref().unwrap().as_str().unwrap();
        let error = results[1].as_ref().unwrap_err();
        if screen_blocked {
            assert_eq!(error.code, Code::Missing);
            assert!(error.message.contains("Mac running Chausar"));
            assert!(error.message.contains("Screen & System Audio Recording"));
            assert!(status.contains(&error.message));
            assert!(desk.0.lock().unwrap().writes.is_empty());
        } else {
            assert_eq!(error.code, Code::Unavailable);
            assert!(error.recovery.as_deref().unwrap().contains("display is awake"));
            assert_eq!(desk.0.lock().unwrap().writes, [0]);
        }
        assert!(!format!("{error:?}").contains("Draft invoice"));
        assert!(error.detail.is_none());
        assert!(!status.contains("allowed_apps") && !status.contains("Canvas"));
        let tree = results[2].as_ref().unwrap().as_str().unwrap();
        assert!(tree.contains("First"), "{tree}");
        k.shutdown().await;
    }
}
