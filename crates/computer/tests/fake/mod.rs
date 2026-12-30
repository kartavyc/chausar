//! A stand-in app behind the `Computer` trait that records everything done to it. Everything above
//! the trait (judging, approvals, lists, checks) is the real code. It never touches the real Mac.
#![allow(dead_code)]

use chausar_computer::ComputerModule;
use chausar_computer::ops::Native;
use chausar_computer::platform::windows::Session;
use chausar_computer::platform::{
    App, Capture, Computer, LiveView, MenuCmd, Node, Permissions, Window, WindowControl, WindowScroll,
};
use chausar_kernel::{Autonomy, Ctx, Error, Kernel, Module, Result, Setup, testkit};
use serde_json::json;
use std::sync::{Arc, Mutex};

pub const PID: i32 = 5151;

pub struct World {
    pub app: App,
    pub nodes: Vec<Node>,
    pub focus: Option<String>,
    pub menus: Vec<MenuCmd>,
    /// `None`: the clipboard cannot be read.
    pub clip: Option<String>,
    /// The owner holds Command or Control.
    pub held: bool,
    pub windows: Vec<Window>,
    /// What was done to the app, in order.
    pub did: Vec<String>,
    /// After this many reads of one control by its ref, every control moves 50 points down.
    pub moves_after: Option<usize>,
    /// The PNG a picture returns.
    pub picture: Vec<u8>,
    pub capture_error: bool,
    /// The field in focus cannot be read.
    pub focus_unreadable: bool,
    pub generation: Option<u64>,
    pub indicator: bool,
    pub window_control: bool,
    pub process_start: Option<u64>,
    pub session: Option<Session>,
    pub permissions: Option<Permissions>,
    pub during_windows: Option<Box<dyn FnOnce() + Send>>,
    pub during_press: Option<Box<dyn FnOnce() + Send>>,
    pub during_capture: Option<Box<dyn FnOnce() + Send>>,
}

impl Default for World {
    fn default() -> Self {
        World {
            app: App {
                pid: PID,
                name: "Fixture Mail".into(),
                bundle_id: Some("dev.example.fixture".into()),
                path: None,
            },
            nodes: vec![],
            focus: None,
            menus: vec![],
            clip: Some(String::new()),
            held: false,
            windows: vec![Window {
                id: 1,
                pid: PID,
                app: "Fixture Mail".into(),
                title: Some("New message".into()),
                bounds: [0.0, 0.0, 600.0, 400.0],
                layer: 0,
            }],
            did: vec![],
            moves_after: None,
            picture: vec![],
            capture_error: false,
            focus_unreadable: false,
            generation: None,
            indicator: false,
            window_control: false,
            process_start: None,
            session: None,
            permissions: None,
            during_windows: None,
            during_press: None,
            during_capture: None,
        }
    }
}

#[derive(Clone, Default)]
pub struct Fake(pub Arc<Mutex<World>>);

pub fn node(r: &str, role: &str, title: &str, frame: [f64; 4]) -> Node {
    Node {
        r#ref: r.into(),
        role: role.into(),
        subrole: None,
        title: (!title.is_empty()).then(|| title.to_string()),
        value: None,
        description: None,
        frame: Some(frame),
        enabled: Some(true),
        depth: r.matches('.').count(),
    }
}

pub fn menu(path: &str, keys: Option<&str>) -> MenuCmd {
    MenuCmd {
        path: path.split(" > ").map(str::to_string).collect(),
        enabled: true,
        keys: keys.map(str::to_string),
    }
}

impl Fake {
    pub fn with(f: impl FnOnce(&mut World)) -> Fake {
        let w = Fake::default();
        f(&mut w.0.lock().unwrap());
        w
    }
    pub fn did(&self) -> Vec<String> {
        self.0.lock().unwrap().did.clone()
    }
    fn log(&self, s: String) {
        self.0.lock().unwrap().did.push(s);
    }
    pub fn focus(&self, r: &str) {
        self.0.lock().unwrap().focus = Some(r.into());
    }
}

impl LiveView for Fake {
    fn generation(&self, app: &App, window: &Window, sharing: bool) -> Option<u64> {
        let w = self.0.lock().unwrap();
        if (sharing && !w.indicator) || &w.app != app || !w.windows.contains(window) {
            return None;
        }
        w.generation
    }

    fn capture_window(&self, app: &App, window: &Window, generation: u64, sharing: bool) -> Result<Vec<u8>> {
        if LiveView::generation(self, app, window, sharing) != Some(generation) {
            return Err(Error::unavailable("fixture window changed"));
        }
        self.screenshot(Capture::Window(app, window))
    }
}

fn control_generation(world: &World, app: &App, window: &Window, attended: bool) -> Option<u64> {
    if !world.window_control
        || (attended && !world.indicator)
        || world.permissions.as_ref().is_some_and(|p| !p.control)
        || world.session.is_some_and(|s| s != Session::Unlocked)
        || &world.app != app
        || !world.windows.contains(window)
    {
        return None;
    }
    world.generation
}

impl WindowControl for Fake {
    fn generation(&self, app: &App, window: &Window, attended: bool) -> Option<u64> {
        control_generation(&self.0.lock().unwrap(), app, window, attended)
    }

    fn scroll_window(
        &self,
        app: &App,
        window: &Window,
        generation: u64,
        direction: WindowScroll,
        authorized: &dyn Fn() -> bool,
    ) -> Result<()> {
        let mut w = self.0.lock().unwrap();
        if control_generation(&w, app, window, true) != Some(generation) || !authorized() {
            return Err(Error::unavailable("fixture control interrupted"));
        }
        let direction = match direction {
            WindowScroll::Up => "up",
            WindowScroll::Down => "down",
        };
        w.did.push(format!("window {} scroll {direction}", window.id));
        Ok(())
    }
}

impl Computer for Fake {
    fn windows_session(&self) -> Option<Session> {
        self.0.lock().unwrap().session
    }
    fn live_view(&self) -> Option<&dyn LiveView> {
        self.0.lock().unwrap().generation.map(|_| self as &dyn LiveView)
    }
    fn window_control(&self) -> Option<&dyn WindowControl> {
        self.0.lock().unwrap().window_control.then_some(self as &dyn WindowControl)
    }
    fn process_start(&self, pid: i32) -> Option<u64> {
        let w = self.0.lock().unwrap();
        (w.app.pid == pid).then_some(w.process_start).flatten()
    }
    fn permissions(&self) -> Permissions {
        if let Some(p) = self.0.lock().unwrap().permissions.clone() {
            return p;
        }
        Permissions {
            platform: if self.windows_session().is_some() { "windows" } else { "test" }.into(),
            verified: false,
            control: true,
            screen: true,
            guidance: vec![],
        }
    }
    fn apps(&self) -> Result<Vec<App>> {
        Ok(vec![self.0.lock().unwrap().app.clone()])
    }
    fn windows(&self) -> Result<Vec<Window>> {
        let (windows, pause) = {
            let mut w = self.0.lock().unwrap();
            (w.windows.clone(), w.during_windows.take())
        };
        if let Some(f) = pause {
            f();
        }
        Ok(windows)
    }
    fn launch(&self, app: &str) -> Result<Option<i32>> {
        self.log(format!("launch {app}"));
        Ok(Some(PID))
    }
    fn focus(&self, _: i32) -> Result<()> {
        self.log("focus app".into());
        Ok(())
    }
    fn frontmost(&self) -> Result<Option<i32>> {
        Ok(Some(PID))
    }
    fn tree(&self, _: i32, max: usize) -> Result<Vec<Node>> {
        Ok(self.0.lock().unwrap().nodes.iter().take(max).cloned().collect())
    }
    fn node(&self, _: i32, r: &str) -> Result<Option<Node>> {
        let mut w = self.0.lock().unwrap();
        let found = w.nodes.iter().find(|n| n.r#ref == r).cloned();
        if let Some(left) = w.moves_after.as_mut() {
            if *left == 0 {
                for n in w.nodes.iter_mut() {
                    n.frame = n.frame.map(|[x, y, ww, h]| [x, y + 50.0, ww, h]);
                }
                w.moves_after = None;
            } else {
                *left -= 1;
            }
        }
        Ok(found)
    }
    fn press(&self, _: i32, r: &str) -> Result<()> {
        let pause = self.0.lock().unwrap().during_press.take();
        if let Some(f) = pause {
            f();
        }
        self.log(format!("press {r}"));
        Ok(())
    }
    fn set_value(&self, _: i32, r: &str, text: &str) -> Result<()> {
        self.log(format!("set {r} {text}"));
        let mut w = self.0.lock().unwrap();
        if let Some(n) = w.nodes.iter_mut().find(|n| n.r#ref == r) {
            n.value = Some(text.into());
        }
        Ok(())
    }
    fn click(&self, x: f64, y: f64, right: bool, count: u32) -> Result<()> {
        self.log(format!("pointer click {x} {y} right={right} count={count}"));
        Ok(())
    }
    fn type_text(&self, _: i32, text: &str) -> Result<()> {
        self.log(format!("type {text}"));
        let mut w = self.0.lock().unwrap();
        let f = w.focus.clone();
        if let Some(n) = w.nodes.iter_mut().find(|n| Some(&n.r#ref) == f.as_ref()) {
            n.value = Some(format!("{}{text}", n.value.clone().unwrap_or_default()));
        }
        Ok(())
    }
    fn key(&self, _: i32, combo: &str) -> Result<()> {
        self.log(format!("key {combo}"));
        Ok(())
    }
    fn scroll(&self, x: f64, y: f64, _: f64, _: f64) -> Result<()> {
        self.log(format!("pointer scroll {x} {y}"));
        Ok(())
    }
    fn screenshot(&self, target: Capture<'_>) -> Result<Vec<u8>> {
        match target {
            Capture::Window(app, window) => {
                let mut w = self.0.lock().unwrap();
                assert_eq!(app, &w.app);
                assert!(w.windows.contains(window));
                w.did.push("picture".into());
                if w.capture_error {
                    return Err(Error::unavailable("capture failed"));
                }
            }
        }
        let pause = self.0.lock().unwrap().during_capture.take();
        if let Some(f) = pause {
            f();
        }
        Ok(self.0.lock().unwrap().picture.clone())
    }
    fn owner_at(&self, x: f64, y: f64) -> Result<Option<i32>> {
        Ok((x < 600.0 && y < 400.0).then_some(PID))
    }
    fn control_at(&self, x: f64, y: f64) -> Result<Option<(i32, Node)>> {
        let w = self.0.lock().unwrap();
        Ok(w.nodes
            .iter()
            .rev()
            .find(|n| {
                n.frame.is_some_and(|[fx, fy, fw, fh]| x >= fx && x <= fx + fw && y >= fy && y <= fy + fh)
            })
            .map(|n| (PID, n.clone())))
    }
    fn focused(&self, _: i32) -> Result<Option<Node>> {
        let w = self.0.lock().unwrap();
        if w.focus_unreadable {
            return Err(Error::unavailable("cannot read focus"));
        }
        Ok(w.focus.as_ref().and_then(|f| w.nodes.iter().find(|n| &n.r#ref == f)).cloned())
    }
    fn menus(&self, _: i32) -> Result<Vec<MenuCmd>> {
        Ok(self.0.lock().unwrap().menus.clone())
    }
    fn press_menu(&self, _: i32, path: &[String]) -> Result<()> {
        self.log(format!("menu {}", path.join(" > ")));
        Ok(())
    }
    fn show_menu(&self, _: i32, r: &str) -> Result<()> {
        self.log(format!("show menu {r}"));
        Ok(())
    }
    fn clipboard_text(&self) -> Result<Option<String>> {
        match &self.0.lock().unwrap().clip {
            Some(t) => Ok((!t.is_empty()).then(|| t.clone())),
            None => Err(Error::unavailable("no clipboard")),
        }
    }
    fn shortcut_held(&self) -> Result<bool> {
        Ok(self.0.lock().unwrap().held)
    }
}

pub(crate) struct Swap(pub Fake, pub Autonomy);
#[async_trait::async_trait]
impl Module for Swap {
    fn name(&self) -> &'static str {
        "swap"
    }
    fn register(&self, s: &mut Setup) {
        s.provide(Arc::new(Native(Box::new(self.0.clone()))));
        s.provide(Arc::new(chausar_kernel::kernel::ComputerAgentName(|_, _, id| {
            Ok((id == "agt_1").then(|| "Fixture helper".into()))
        })));
        let l = self.1;
        s.autonomy(move |_, _, _| Ok(l));
    }
}

/// A kernel with the stand-in app allowed, the owner and an agent at `level`.
pub async fn fresh(fake: &Fake, level: Autonomy) -> (Kernel, Ctx, Ctx) {
    let k = testkit::kernel(vec![
        Box::new(chausar_files::FilesModule::default()),
        Box::new(ComputerModule),
        Box::new(Swap(fake.clone(), level)),
    ])
    .await;
    let (owner, agent) = (testkit::owner(&k), testkit::agent(&k, "agt_1"));
    owner
        .call(
            "computer.allow_app",
            json!({"app": "dev.example.fixture", "name": "Fixture Mail", "allowed": true}),
        )
        .await
        .unwrap();
    // Refs are used only from a list that was read.
    agent.call("computer.tree", json!({"pid": PID})).await.unwrap();
    (k, owner, agent)
}

/// A mail window: a To field, a message box, a Send button, a list row, a search field.
pub fn mail() -> Fake {
    Fake::with(|w| {
        w.nodes = vec![
            node("a", "AXWindow", "New message", [0.0, 0.0, 600.0, 400.0]),
            node("a.0", "AXTextField", "To", [10.0, 10.0, 300.0, 20.0]),
            node("a.1", "AXTextArea", "Message", [10.0, 40.0, 300.0, 100.0]),
            node("a.2", "AXButton", "Send", [320.0, 10.0, 60.0, 30.0]),
            node("a.3", "AXRow", "", [10.0, 200.0, 300.0, 20.0]),
            node("a.4", "AXCheckBox", "Notify me", [10.0, 230.0, 100.0, 20.0]),
        ];
        let mut pw = node("a.5", "AXTextField", "Password", [10.0, 260.0, 200.0, 20.0]);
        pw.subrole = Some("AXSecureTextField".into());
        pw.value = Some("hunter2".into());
        w.nodes.push(pw);
        w.menus = vec![
            menu("Message > Send", Some("cmd+shift+d")),
            menu("Edit > Copy", Some("cmd+k")),
            menu("Apple > Lock Screen", Some("ctrl+cmd+q")),
            menu("View > Show Sidebar", Some("cmd+alt+s")),
            menu("File > Export as PDF…", None),
            menu("Format > Make Plain Text", Some("cmd+shift+t")),
        ];
    })
}

/// A kernel like `fresh`, where nobody has read the app's controls yet.
pub async fn unread(fake: &Fake, level: Autonomy) -> (Kernel, Ctx, Ctx) {
    let k = testkit::kernel(vec![
        Box::new(chausar_files::FilesModule::default()),
        Box::new(ComputerModule),
        Box::new(Swap(fake.clone(), level)),
    ])
    .await;
    let (owner, agent) = (testkit::owner(&k), testkit::agent(&k, "agt_1"));
    owner
        .call(
            "computer.allow_app",
            json!({"app": "dev.example.fixture", "name": "Fixture Mail", "allowed": true}),
        )
        .await
        .unwrap();
    (k, owner, agent)
}
