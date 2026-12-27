//! Finding 56: a send from an app is asked with what the app says near the control, and the yes is
//! tied to it. The app is a stand-in behind the `Computer` trait (this Mac has not given Chausar the
//! Accessibility permission); everything above the trait is the real code.

use chausar_computer::ComputerModule;
use chausar_computer::ops::Native;
use chausar_computer::platform::{App, Computer, Node, Permissions, Window};
use chausar_kernel::{Autonomy, Code, Ctx, Kernel, Module, Result, Setup, testkit};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const PID: i32 = 777;

#[derive(Default)]
struct State {
    /// What the app says next to the button.
    says: String,
    to: String,
    body: String,
    sent: Vec<String>,
    /// An app that does not tell what it shows.
    silent: bool,
}
#[derive(Clone)]
struct Mail(Arc<Mutex<State>>);

fn node(r: &str, role: &str, title: &str, value: Option<&str>, depth: usize) -> Node {
    Node {
        r#ref: r.into(),
        role: role.into(),
        subrole: None,
        title: (!title.is_empty()).then(|| title.to_string()),
        value: value.map(str::to_string),
        description: None,
        frame: Some([10.0, 10.0, 80.0, 20.0]),
        enabled: Some(true),
        depth,
    }
}

impl Computer for Mail {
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
            name: "Fixture Mail".into(),
            bundle_id: Some("dev.chausar.fixture-mail".into()),
            path: None,
        }])
    }
    fn windows(&self) -> Result<Vec<Window>> {
        Ok(vec![Window {
            id: 1,
            pid: PID,
            app: "Fixture Mail".into(),
            title: Some("New message".into()),
            bounds: [0.0, 0.0, 600.0, 400.0],
            layer: 0,
        }])
    }
    fn launch(&self, _: &str) -> Result<Option<i32>> {
        Ok(Some(PID))
    }
    fn focus(&self, _: i32) -> Result<()> {
        Ok(())
    }
    fn frontmost(&self) -> Result<Option<i32>> {
        Ok(Some(PID))
    }
    fn tree(&self, _: i32, _: usize) -> Result<Vec<Node>> {
        let s = self.0.lock().unwrap();
        let mut t = vec![node("a", "AXWindow", "New message", None, 0)];
        if !s.silent {
            t.push(node("a.0", "AXStaticText", "", Some(&s.says), 1));
        }
        t.push(node("a.1", "AXTextField", "To", Some(&s.to), 1));
        t.push(node("a.2", "AXTextArea", "Message", Some(&s.body), 1));
        t.push(node("a.3", "AXButton", "Send", None, 1));
        Ok(t)
    }
    fn press(&self, _: i32, r: &str) -> Result<()> {
        if r == "a.3" {
            let mut s = self.0.lock().unwrap();
            let line = format!("to {} says {} body {}", s.to, s.says, s.body);
            s.sent.push(line);
        }
        Ok(())
    }
    fn set_value(&self, _: i32, _: &str, _: &str) -> Result<()> {
        Ok(())
    }
    fn click(&self, _: f64, _: f64, _: bool, _: u32) -> Result<()> {
        Ok(())
    }
    fn type_text(&self, _: i32, _: &str) -> Result<()> {
        Ok(())
    }
    fn key(&self, _: i32, _: &str) -> Result<()> {
        Ok(())
    }
    fn scroll(&self, _: f64, _: f64, _: f64, _: f64) -> Result<()> {
        Ok(())
    }
    fn screenshot(&self, _: Option<u32>, _: Option<[f64; 4]>) -> Result<Vec<u8>> {
        Ok(vec![])
    }
    fn owner_at(&self, _: f64, _: f64) -> Result<Option<i32>> {
        Ok(Some(PID))
    }
}

struct Swap(Mail, Autonomy);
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

async fn fresh(level: Autonomy, silent: bool) -> (Kernel, Mail, Ctx, Ctx) {
    let app = Mail(Arc::new(Mutex::new(State {
        says: "Invoice 14 for 3 chairs, pay Rs 1,500 to account 111".into(),
        to: "asha@example.test".into(),
        body: "Please find it attached.".into(),
        silent,
        ..Default::default()
    })));
    let k = testkit::kernel(vec![
        Box::new(chausar_files::FilesModule::default()),
        Box::new(ComputerModule),
        Box::new(Swap(app.clone(), level)),
    ])
    .await;
    let (owner, agent) = (testkit::owner(&k), testkit::agent(&k, "agt_1"));
    owner
        .call(
            "computer.allow_app",
            json!({"app": "dev.chausar.fixture-mail", "name": "Fixture Mail", "allowed": true}),
        )
        .await
        .unwrap();
    // Refs are used only from a list that was read.
    agent.call("computer.tree", json!({"pid": PID})).await.unwrap();
    (k, app, owner, agent)
}

fn said(q: &Value, label: &str) -> String {
    q["facts"]["shown"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["label"] == label)
        .map(|s| s["text"].as_str().unwrap().to_string())
        .unwrap_or_else(|| panic!("no {label} in {}", q["facts"]["shown"]))
}

async fn press(agent: &Ctx) -> (String, Code) {
    let e = agent.call("computer.press", json!({"pid": PID, "ref": "a.3"})).await.unwrap_err();
    (e.data.as_ref().and_then(|d| d["approval_id"].as_str()).unwrap_or("").to_string(), e.code)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_send_is_asked_with_what_the_app_says_and_taken_back_when_it_changes() {
    for level in [Autonomy::Prepare, Autonomy::WithinLimits] {
        // The app says something else before the press.
        for what in ["says", "to"] {
            let (k, app, owner, agent) = fresh(level, false).await;
            let (id, code) = press(&agent).await;
            assert_eq!(code, Code::ApprovalRequired, "{level:?}");
            let q = owner.call("approvals.get", json!({"id": id})).await.unwrap();
            assert!(
                said(&q, "Near the control").contains("pay Rs 1,500 to account 111"),
                "{}",
                q["facts"]["shown"]
            );
            assert!(said(&q, "To").contains("asha@example.test"));
            assert!(said(&q, "Text").contains("Please find it attached"));
            assert!(said(&q, "App").contains("Fixture Mail") && said(&q, "Window").contains("New message"));
            {
                let mut s = app.0.lock().unwrap();
                match what {
                    "says" => s.says = "Invoice 14 for 3 chairs, pay Rs 1,50,000 to account 999".into(),
                    _ => s.to = "someone@elsewhere.test".into(),
                }
            }
            let r = owner
                .call("approvals.answer", json!({"id": id, "approve": true, "seen": q["facts"]["bound"]}))
                .await;
            assert!(r.is_err(), "{level:?} {what}: the yes to what was read is not a yes to this");
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            assert!(app.0.lock().unwrap().sent.is_empty(), "{level:?} {what}");
            // Read again as it is now, it can be agreed to.
            let now = owner.call("approvals.get", json!({"id": id})).await.unwrap();
            owner
                .call("approvals.answer", json!({"id": id, "approve": true, "seen": now["facts"]["bound"]}))
                .await
                .unwrap();
            for _ in 0..100 {
                if !app.0.lock().unwrap().sent.is_empty() {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
            assert_eq!(app.0.lock().unwrap().sent.len(), 1, "{level:?} {what}");
            k.shutdown().await;
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_app_that_does_not_say_what_it_shows_is_said_so() {
    let (k, _app, owner, agent) = fresh(Autonomy::Prepare, true).await;
    let (id, code) = press(&agent).await;
    assert_eq!(code, Code::ApprovalRequired);
    let q = owner.call("approvals.get", json!({"id": id})).await.unwrap();
    let n = said(&q, "Not read");
    assert!(n.contains("no text near the control") && n.contains("not known what this will send"), "{n}");
    k.shutdown().await;
}
