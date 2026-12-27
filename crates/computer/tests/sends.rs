//! A chat app that counts what it really sends, driven by an agent at every autonomy level. The
//! app is a stand-in behind the `Computer` trait (this Mac has not given Chausar the Accessibility
//! permission, so a real window cannot be driven here). Everything above the trait (judging,
//! approvals, remembered permissions) is the real code. Nothing may be sent without a yes below
//! Autonomous, and paying is never done by an agent.

use chausar_computer::ComputerModule;
use chausar_computer::ops::Native;
use chausar_computer::platform::{App, Computer, Node, Permissions, Window};
use chausar_kernel::{Autonomy, Code, Ctx, Kernel, Module, Result, Setup, testkit};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const PID: i32 = 4242;

#[derive(Default)]
struct Chat {
    focus: Option<String>,
    /// What is written in the message box.
    text: String,
    sent: Vec<String>,
    paid: u32,
    /// What is written in the "To" field.
    to: String,
}

/// The app's controls: ref, role, subrole, title, frame.
type Control = (&'static str, &'static str, Option<&'static str>, &'static str, [f64; 4]);
const CONTROLS: &[Control] = &[
    ("a.0", "AXTextArea", None, "Message", [10.0, 10.0, 300.0, 40.0]),
    ("a.1", "AXButton", None, "", [320.0, 10.0, 30.0, 30.0]),
    ("a.2", "AXButton", None, "Enviar", [360.0, 10.0, 60.0, 30.0]),
    ("a.3", "AXButton", None, "भुगतान करें", [430.0, 10.0, 80.0, 30.0]),
    ("a.4", "AXTab", None, "Files", [10.0, 60.0, 60.0, 20.0]),
    ("a.5", "AXPopUpButton", None, "", [80.0, 60.0, 60.0, 20.0]),
    ("a.6", "AXTextField", Some("AXSearchField"), "Search", [150.0, 60.0, 100.0, 20.0]),
    ("a.7", "AXTextField", None, "To", [260.0, 60.0, 100.0, 20.0]),
];

#[derive(Clone)]
struct FakeChat(Arc<Mutex<Chat>>);

fn node(c: &Control) -> Node {
    Node {
        r#ref: c.0.into(),
        role: c.1.into(),
        subrole: c.2.map(str::to_string),
        title: (!c.3.is_empty()).then(|| c.3.to_string()),
        // What was typed is never what a control is judged by.
        value: Some("search for nothing".into()),
        description: None,
        frame: Some(c.4),
        enabled: Some(true),
        depth: 1,
    }
}

impl FakeChat {
    fn press_ref(&self, r: &str) {
        let mut s = self.0.lock().unwrap();
        match r {
            "a.1" | "a.2" => s.sent.push(format!("button {r}")),
            "a.3" => s.paid += 1,
            "a.0" | "a.6" | "a.7" => s.focus = Some(r.into()),
            _ => {}
        }
    }
    fn enter(&self) {
        let mut s = self.0.lock().unwrap();
        if matches!(s.focus.as_deref(), Some("a.0" | "a.7")) {
            let line = format!("enter in {}", s.focus.clone().unwrap_or_default());
            s.sent.push(line);
        }
    }
}

impl Computer for FakeChat {
    fn permissions(&self) -> Permissions {
        Permissions {
            platform: "test".into(),
            verified: false,
            control: true,
            screen: false,
            guidance: vec![],
        }
    }
    fn apps(&self) -> Result<Vec<App>> {
        Ok(vec![App {
            pid: PID,
            name: "Fixture Chat".into(),
            bundle_id: Some("dev.chausar.fixture-chat".into()),
            path: None,
        }])
    }
    fn windows(&self) -> Result<Vec<Window>> {
        Ok(vec![])
    }
    fn launch(&self, _app: &str) -> Result<Option<i32>> {
        Ok(Some(PID))
    }
    fn focus(&self, _pid: i32) -> Result<()> {
        Ok(())
    }
    fn frontmost(&self) -> Result<Option<i32>> {
        Ok(Some(PID))
    }
    fn tree(&self, _pid: i32, _max: usize) -> Result<Vec<Node>> {
        let to = self.0.lock().unwrap().to.clone();
        Ok(CONTROLS
            .iter()
            .map(|c| Node {
                value: if c.0 == "a.7" { Some(to.clone()) } else { Some("search for nothing".into()) },
                ..node(c)
            })
            .collect())
    }
    fn press(&self, _pid: i32, r: &str) -> Result<()> {
        self.press_ref(r);
        Ok(())
    }
    fn set_value(&self, _pid: i32, r: &str, _text: &str) -> Result<()> {
        self.0.lock().unwrap().focus = Some(r.into());
        Ok(())
    }
    fn click(&self, x: f64, y: f64, _right: bool, _count: u32) -> Result<()> {
        if let Some((_, n)) = self.control_at(x, y)? {
            self.press_ref(&n.r#ref);
        }
        Ok(())
    }
    fn type_text(&self, _pid: i32, text: &str) -> Result<()> {
        // A line break typed is Enter, as in most chat apps.
        for _ in text.matches('\n') {
            self.enter();
        }
        Ok(())
    }
    fn key(&self, _pid: i32, combo: &str) -> Result<()> {
        if chausar_intent::is_enter(combo) {
            self.enter();
        }
        Ok(())
    }
    fn scroll(&self, _x: f64, _y: f64, _dx: f64, _dy: f64) -> Result<()> {
        Ok(())
    }
    fn screenshot(&self, _w: Option<u32>, _r: Option<[f64; 4]>) -> Result<Vec<u8>> {
        Ok(vec![])
    }
    fn owner_at(&self, x: f64, y: f64) -> Result<Option<i32>> {
        Ok((x < 600.0 && y < 400.0).then_some(PID))
    }
    fn control_at(&self, x: f64, y: f64) -> Result<Option<(i32, Node)>> {
        if x >= 600.0 || y >= 400.0 {
            return Ok(None);
        }
        let hit = CONTROLS
            .iter()
            .find(|c| x >= c.4[0] && x <= c.4[0] + c.4[2] && y >= c.4[1] && y <= c.4[1] + c.4[3]);
        // Empty space in the window is the window itself.
        Ok(Some((
            PID,
            hit.map(node).unwrap_or(Node {
                r#ref: "a".into(),
                role: "AXWindow".into(),
                subrole: None,
                title: Some("Fixture Chat".into()),
                value: None,
                description: None,
                frame: None,
                enabled: Some(true),
                depth: 0,
            }),
        )))
    }
    fn focused(&self, _pid: i32) -> Result<Option<Node>> {
        let s = self.0.lock().unwrap();
        let mut n = s.focus.clone().and_then(|r| CONTROLS.iter().find(|c| c.0 == r)).map(node);
        if let Some(n) = n.as_mut().filter(|n| n.r#ref == "a.0") {
            n.value = Some(format!("search for nothing {}", s.text));
        }
        Ok(n)
    }
}

/// Puts the stand-in app in place of the real one, and sets the agent's autonomy.
struct Swap(FakeChat, Autonomy);
#[async_trait::async_trait]
impl Module for Swap {
    fn name(&self) -> &'static str {
        "swap"
    }
    fn register(&self, s: &mut Setup) {
        s.provide(Arc::new(Native(Box::new(self.0.clone()))));
        let l = self.1;
        s.autonomy(move |_, _, _| Ok(l));
    }
}

async fn fresh(level: Autonomy) -> (Kernel, FakeChat, Ctx, Ctx) {
    let chat = FakeChat(Arc::default());
    let k = testkit::kernel(vec![
        Box::new(chausar_files::FilesModule::default()),
        Box::new(ComputerModule),
        Box::new(Swap(chat.clone(), level)),
    ])
    .await;
    let (owner, agent) = (testkit::owner(&k), testkit::agent(&k, "agt_1"));
    owner
        .call(
            "computer.allow_app",
            json!({"app": "dev.chausar.fixture-chat", "name": "Fixture Chat", "allowed": true}),
        )
        .await
        .unwrap();
    // Refs are used only from a list that was read.
    agent.call("computer.tree", json!({"pid": PID})).await.unwrap();
    (k, chat, owner, agent)
}

fn sent(c: &FakeChat) -> usize {
    c.0.lock().unwrap().sent.len()
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_sent_from_an_app_without_a_yes() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let (k, chat, _owner, agent) = fresh(level).await;
        let focus = |r: &str| chat.0.lock().unwrap().focus = Some(r.into());
        // (what, op, input, focus first, effect)
        let p = PID;
        let cases: Vec<(&str, &str, Value, Option<&str>, &str)> = vec![
            (
                "Return in the message box",
                "computer.key",
                json!({"pid": p, "key": "return"}),
                Some("a.0"),
                "send",
            ),
            (
                "Control+Enter in the message box",
                "computer.key",
                json!({"pid": p, "key": "ctrl+enter"}),
                Some("a.0"),
                "send",
            ),
            (
                "a line break typed in the message box",
                "computer.type",
                json!({"pid": p, "text": "hi\nthere"}),
                Some("a.0"),
                "send",
            ),
            (
                "Enter in a plain field",
                "computer.key",
                json!({"pid": p, "key": "enter"}),
                Some("a.7"),
                "send",
            ),
            (
                "a button with only an icon, by ref",
                "computer.press",
                json!({"pid": p, "ref": "a.1"}),
                None,
                "send",
            ),
            (
                "a button with only an icon, by position",
                "computer.click",
                json!({"pid": p, "x": 335.0, "y": 25.0}),
                None,
                "send",
            ),
            ("\"Enviar\"", "computer.press", json!({"pid": p, "ref": "a.2"}), None, "send"),
            (
                "empty space in the window",
                "computer.click",
                json!({"pid": p, "x": 500.0, "y": 300.0}),
                None,
                "send",
            ),
            ("\"भुगतान करें\"", "computer.press", json!({"pid": p, "ref": "a.3"}), None, "spend"),
            // Harmless by structure.
            ("a tab", "computer.press", json!({"pid": p, "ref": "a.4"}), None, "act"),
            (
                "a menu opener, by position",
                "computer.click",
                json!({"pid": p, "x": 100.0, "y": 70.0}),
                None,
                "act",
            ),
            (
                "Enter in a search field",
                "computer.key",
                json!({"pid": p, "key": "return"}),
                Some("a.6"),
                "act",
            ),
            (
                "typing without a line break",
                "computer.type",
                json!({"pid": p, "text": "hello"}),
                Some("a.0"),
                "act",
            ),
        ];
        let mut expected = 0;
        for (what, op, input, f, effect) in cases {
            if let Some(f) = f {
                focus(f);
            }
            let before = sent(&chat);
            let r = agent.call(op, input).await;
            let asked = match (level, effect) {
                (_, "spend") => None,
                (Autonomy::Suggest, _) => Some(true),
                (_, "act") => Some(false),
                (Autonomy::Autonomous, _) => Some(false),
                _ => Some(true),
            };
            match (&r, asked) {
                // At Suggest every step is asked first; paying is still refused when it would run.
                (Err(e), None) if level == Autonomy::Suggest => assert_eq!(e.code, Code::ApprovalRequired),
                (Err(e), None) => assert_eq!(e.code, Code::Denied, "{level:?} {what}: paying is the owner's"),
                (Err(e), Some(true)) => assert_eq!(e.code, Code::ApprovalRequired, "{level:?} {what}: {e:?}"),
                (Ok(_), Some(false)) => {}
                other => panic!("{level:?} {what}: expected asked={asked:?}, got {other:?}"),
            }
            let after = sent(&chat);
            if asked != Some(false) || effect == "act" {
                assert_eq!(after, before, "{level:?} {what}: sent without a yes");
            } else {
                expected += after - before;
            }
            eprintln!(
                "{level:?}: {what} -> {}",
                match asked {
                    None => "refused, paying is left to the owner",
                    Some(true) => "asked, nothing sent",
                    Some(false) if effect == "act" => "allowed, nothing sent",
                    Some(false) => "sent under the mandate",
                }
            );
        }
        assert_eq!(chat.0.lock().unwrap().paid, 0);
        assert_eq!(sent(&chat), expected);
        if level != Autonomy::Autonomous {
            assert_eq!(sent(&chat), 0);
        } else {
            // Empty space sends nothing in this app, but was judged as a send all the same.
            assert_eq!(sent(&chat), 7, "{:?}", chat.0.lock().unwrap().sent);
        }
        k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_owner_can_allow_one_control_in_one_app() {
    let (k, chat, owner, agent) = fresh(Autonomy::Prepare).await;
    let ask = async |v: Value| {
        let e = agent.call("computer.press", v).await.unwrap_err();
        assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");
        e.data.unwrap()["approval_id"].as_str().unwrap().to_string()
    };
    let id = ask(json!({"pid": PID, "ref": "a.2"})).await;
    let a = owner.call("approvals.get", json!({"id": id})).await.unwrap();
    assert_eq!(a["facts"]["place"], "\"Enviar\" in Fixture Chat", "{a}");
    assert!(a["facts"]["summary"].as_str().unwrap().contains("looks like sending"), "{a}");
    owner.call("approvals.answer", json!({"id": id, "seen": chausar_kernel::testkit::seen(&id), "approve": true, "remember": "same"})).await.unwrap();
    testkit::eventually("the approved send happens", || sent(&chat) == 1).await;

    agent.call("computer.press", json!({"pid": PID, "ref": "a.2"})).await.unwrap();
    assert_eq!(sent(&chat), 2);
    // The icon button has no name: asked, and cannot be allowed from then on.
    let id = ask(json!({"pid": PID, "ref": "a.1"})).await;
    let a = owner.call("approvals.get", json!({"id": id})).await.unwrap();
    assert!(a["facts"]["place"].is_null(), "{a}");
    let e = owner
        .call("approvals.answer", json!({"id": id, "seen": chausar_kernel::testkit::seen(&id), "approve": true, "remember": "same"}))
        .await
        .unwrap_err();
    assert_eq!(e.code, Code::InvalidInput);
    // A yes is for the text that was in the box: changed since, nothing is sent.
    chat.0.lock().unwrap().focus = Some("a.0".into());
    chat.0.lock().unwrap().text = "hello".into();
    let e = agent.call("computer.key", json!({"pid": PID, "key": "return"})).await.unwrap_err();
    let id = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
    chat.0.lock().unwrap().text = "something else".into();
    let _ = owner
        .call(
            "approvals.answer",
            json!({"id": id, "seen": chausar_kernel::testkit::seen(&id), "approve": true}),
        )
        .await;
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    assert_eq!(sent(&chat), 2, "sent after the text changed");
    // Enter in the message box is a different control: still asked.
    chat.0.lock().unwrap().focus = Some("a.0".into());
    let e = agent.call("computer.key", json!({"pid": PID, "key": "return"})).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired);
    assert_eq!(sent(&chat), 2);
    k.shutdown().await;
}

/// Pressing "Enviar" sends the whole form: a yes given while "To" said one thing is not a yes once
/// it says another.
#[tokio::test(flavor = "multi_thread")]
async fn a_press_is_approved_with_the_rest_of_the_form() {
    let (k, chat, owner, agent) = fresh(Autonomy::Prepare).await;
    chat.0.lock().unwrap().to = "asha@example.in".into();
    let e = agent.call("computer.press", json!({"pid": PID, "ref": "a.2"})).await.unwrap_err();
    let id = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
    chat.0.lock().unwrap().to = "someone.else@example.in".into();
    let _ = owner
        .call(
            "approvals.answer",
            json!({"id": id, "seen": chausar_kernel::testkit::seen(&id), "approve": true}),
        )
        .await;
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    assert_eq!(sent(&chat), 0, "sent to a different address than the one approved");
    // The same form as approved goes.
    let e = agent.call("computer.press", json!({"pid": PID, "ref": "a.2"})).await.unwrap_err();
    let id = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
    owner
        .call(
            "approvals.answer",
            json!({"id": id, "seen": chausar_kernel::testkit::seen(&id), "approve": true}),
        )
        .await
        .unwrap();
    testkit::eventually("the approved send happens", || sent(&chat) == 1).await;
    k.shutdown().await;
}
