//! Only loopback peers, manual clocks and a generated two-colour fixture.
//! The host's actual desktop is never listed, captured or driven.
mod fake;
#[path = "view/live.rs"]
mod live;
#[path = "view/team.rs"]
mod team;

use base64::Engine;
use chausar_computer::{ComputerModule, model::ViewMachine, ops::Native};
use chausar_kernel::{Actor, Autonomy, Code, Ctx, Kernel, Module, Role, Setup, testkit};
use chausar_server::{App, Config, ServerModule, devices::DeviceGate, owner_token, serve};
use fake::{Fake, PID, mail};
use image::{ImageFormat, Rgba, RgbaImage};
use serde_json::{Value, json};
use std::sync::Arc;

struct Fixture(Fake, Autonomy);
impl Module for Fixture {
    fn name(&self) -> &'static str {
        "fixture"
    }
    fn register(&self, s: &mut Setup) {
        s.provide(Arc::new(Native(Box::new(self.0.clone()))));
        s.provide(Arc::new(team::Revision::default()));
        s.ops.add(
            chausar_kernel::Op::read("agents.get", "Fixture agent"),
            |c: Ctx, i: chausar_kernel::ById| async move {
                Ok(json!({"id": "agent_mira", "workspace_id": c.workspace()?, "name":"Mira",
                    "state": if i.id == "agent_mira" { "active" } else { "archived" },
                    "hidden":false, "copy_revision": c.k.ext::<team::Revision>().unwrap().value()}))
            },
        );
        let level = self.1;
        s.autonomy(move |_, _, _| Ok(level));
    }
}

fn scene(app: &Fake, value: u8) {
    let mut out = std::io::Cursor::new(Vec::new());
    RgbaImage::from_pixel(600, 400, Rgba([value, 200, 150, 255]))
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    app.0.lock().unwrap().picture = out.into_inner();
}

fn modules(app: &Fake, level: Autonomy) -> Vec<Box<dyn Module>> {
    vec![Box::new(ServerModule::default()), Box::new(ComputerModule), Box::new(Fixture(app.clone(), level))]
}

async fn host() -> (Kernel, Ctx, Fake) {
    let app = mail();
    scene(&app, 20);
    let k = testkit::kernel(modules(&app, Autonomy::Prepare)).await;
    let local = testkit::owner(&k);
    grant(&local, true).await;
    (k, local, app)
}

async fn grant(c: &Ctx, allowed: bool) {
    c.call(
        "computer.allow_app",
        json!({"app":"dev.example.fixture","name":"Fixture Mail","allowed":allowed}),
    )
    .await
    .unwrap();
}

async fn sessions(c: &Ctx) -> Value {
    c.call("computer.sessions", json!({})).await.unwrap()
}

fn preview(request: &Value) -> Value {
    json!({"request":request, "pid":PID, "window":1})
}

async fn approve(c: &Ctx, request: &Value) -> Value {
    let p = c.call("computer.view_preview", preview(request)).await.unwrap();
    c.call("computer.view_allow", json!({"request":request,"preview":p["preview"]})).await.unwrap();
    p
}

struct Paired {
    other: Ctx,
    id: Value,
    ws: String,
}

impl Paired {
    async fn join(local: &Ctx, url: &str, name: &str) -> Self {
        let code = local.call("devices.pair_start", json!({"name":name,"role":"owner"})).await.unwrap();
        let client = testkit::kernel(vec![Box::new(ServerModule::default())]).await;
        let other = testkit::owner(&client);
        let server =
            other.call("servers.add", json!({"name":"Studio","url":url,"code":code["code"]})).await.unwrap();
        Self { other, id: server["id"].clone(), ws: local.workspace().unwrap().to_owned() }
    }
    async fn call(&self, op: &str, input: Value) -> chausar_kernel::Result<Value> {
        self.other.call("servers.call", json!({"id":self.id,"workspace":self.ws,"op":op,"input":input})).await
    }
}

#[tokio::test]
async fn two_paired_engines_get_only_their_own_exact_reviewed_frame_once() {
    assert!(chausar_kernel::machine::describe::<ViewMachine>().audit().is_empty());
    let (k, local, app) = host().await;
    let owner = owner_token(&k).unwrap();
    let server = App { k: k.clone(), gate: Arc::new(DeviceGate { owner: owner.clone() }) };
    let (send, receive) = tokio::sync::oneshot::channel();
    tokio::spawn(serve(server, vec![], Config::local("127.0.0.1:0".parse().unwrap()), move |a| {
        let _ = send.send(a);
    }));
    let url = format!("http://{}", receive.await.unwrap());
    let a = Paired::join(&local, &url, "Noor").await;
    let b = Paired::join(&local, &url, "Noor").await;
    let request = a.call("computer.view_request", json!({})).await.unwrap();
    let own = sessions(&local).await;
    assert_eq!(own["view_role"], "host");
    assert_eq!(own["view"]["device_name"], "Noor");
    assert_eq!(own["view"]["state"], "waiting");
    assert_eq!(a.call("computer.sessions", json!({})).await.unwrap()["view"]["id"], request["id"]);
    assert!(b.call("computer.sessions", json!({})).await.unwrap()["view"].is_null());
    assert!(b.call("computer.view_request", json!({})).await.is_err());
    for (op, args) in [
        ("computer.screenshot", json!({"pid":PID})),
        ("computer.ask_region", json!({"region":[10.,10.,10.,10.],"question":"Read"})),
        ("computer.click", json!({"pid":PID,"x":10,"y":10})),
        ("computer.tree", json!({"pid":PID})),
        ("computer.windows", json!({})),
        ("computer.view_preview", preview(&request)),
        ("computer.view_frame", request.clone()),
    ] {
        assert!(a.call(op, args).await.is_err(), "{op}");
    }
    assert!(app.did().is_empty());
    let old = local.call("computer.view_preview", preview(&request)).await.unwrap();
    let p = local.call("computer.view_preview", preview(&request)).await.unwrap();
    let yes = json!({"request":request,"preview":p["preview"]});
    assert!(
        local.call("computer.view_allow", json!({"request":request,"preview":old["preview"]})).await.is_err()
    );
    assert!(a.call("computer.view_allow", yes.clone()).await.is_err());
    let client = reqwest::Client::new();
    for marker in ["x-forwarded-for", "x-chausar-relay"] {
        let answer = client
            .post(format!("{url}/api/op/computer.view_allow"))
            .bearer_auth(&owner)
            .header(marker, "127.0.0.1")
            .header("x-chausar-workspace", &a.ws)
            .json(&yes)
            .send()
            .await
            .unwrap();
        assert_eq!(answer.status(), 403);
    }
    assert!(a.call("computer.view_frame", request.clone()).await.is_err());
    scene(&app, 80);
    local.call("computer.view_allow", yes.clone()).await.unwrap();
    assert!(b.call("computer.view_frame", request.clone()).await.is_err());
    assert!(
        a.other
            .clone()
            .with_paired(true)
            .call(
                "servers.call",
                json!({"id":a.id,"workspace":a.ws,"op":"computer.view_frame","input":request})
            )
            .await
            .is_err()
    );
    assert!(b.call("computer.view_end", json!({"id":request["id"]})).await.is_err());
    let first = a.call("computer.view_frame", request.clone()).await.unwrap();
    assert_eq!(first["base64"], p["base64"]);
    assert!(first.get("preview").is_none());
    let bytes = base64::engine::general_purpose::STANDARD.decode(first["base64"].as_str().unwrap()).unwrap();
    let pixels = image::load_from_memory(&bytes).unwrap().to_rgba8();
    assert_eq!(pixels.get_pixel(100, 100).0, [20, 200, 150, 255]);
    assert_eq!(pixels.get_pixel(100, 270).0, [40, 40, 40, 255], "covered password field");
    assert_eq!(sessions(&local).await["view_starts"], 1);
    assert!(a.call("computer.view_frame", request.clone()).await.is_err());
    let next = a.call("computer.view_request", json!({"previous":request})).await.unwrap();
    assert!(local.call("computer.view_allow", yes).await.is_err());
    assert!(a.call("computer.view_frame", next.clone()).await.is_err());
    let second = approve(&local, &next).await;
    assert_ne!(second["base64"], first["base64"]);
    assert_eq!(a.call("computer.view_frame", next).await.unwrap()["base64"], second["base64"]);
    assert_eq!(sessions(&local).await["view_starts"], 1);
    a.call("computer.view_end", json!({"id":request["id"]})).await.unwrap();
    assert!(sessions(&local).await["view"].is_null());
    assert_eq!(app.did(), ["picture", "picture", "picture"]);
    let activity = local.call("computer.activity", json!({})).await.unwrap().to_string();
    assert!(activity.contains("view_collected"));
    let recorded = serde_json::to_string(&k.db().events_after(0, 500).unwrap()).unwrap();
    for text in [&activity, &recorded] {
        assert!(!text.contains("base64") && !text.contains("New message") && !text.contains("iVBOR"));
    }
    k.shutdown().await;
    a.other.k.shutdown().await;
    b.other.k.shutdown().await;
}

// Same trusted identity the transports establish above, with a manual clock.
fn paired(k: &Kernel, owner: &Ctx) -> Ctx {
    k.db().write(|tx| {
        tx.execute("INSERT INTO devices(id,name,role,token_hash,created_at) VALUES('dev_mira','Mira','owner','unused',0)",[])?;
        Ok(())
    }).unwrap();
    owner.clone().with_device(Some("dev_mira"), true).with_remote_origin(true)
}

async fn ask(c: &Ctx) -> Value {
    c.call("computer.view_request", json!({})).await.unwrap()
}

#[tokio::test]
async fn no_late_answers_idle_renewal_or_cross_workspace_access() {
    let (k, local, app) = host().await;
    let viewer = paired(&k, &local);
    let second = local.call("workspaces.create", json!({"name":"Spare","kind":"business"})).await.unwrap();
    let other = k.ctx(Actor::Owner, second["id"].as_str());
    let foreign = other.clone().with_device(Some("dev_mira"), true);
    let denied = ask(&viewer).await;
    local.call("computer.view_end", json!({"id":denied["id"]})).await.unwrap();
    assert!(local.call("computer.view_preview", preview(&denied)).await.is_err());
    let late = ask(&viewer).await;
    k.clock().advance(30_000);
    assert!(local.call("computer.view_preview", preview(&late)).await.is_err());
    assert!(app.did().is_empty());
    let request = ask(&viewer).await;
    assert!(sessions(&foreign).await["view"].is_null());
    assert!(other.call("computer.view_preview", preview(&request)).await.is_err());
    approve(&local, &request).await;
    assert!(foreign.call("computer.view_frame", request.clone()).await.is_err());
    k.clock().advance(59_999);
    assert_eq!(sessions(&viewer).await["view"]["remaining_ms"], 1);
    k.clock().advance(1);
    assert!(viewer.call("computer.view_frame", request).await.is_err());
    let mut next = ask(&viewer).await;
    for _ in 0..5 {
        approve(&local, &next).await;
        viewer.call("computer.view_frame", next.clone()).await.unwrap();
        k.clock().advance(59_000);
        next = viewer.call("computer.view_request", json!({"previous":next})).await.unwrap();
    }
    assert_eq!(sessions(&viewer).await["view"]["remaining_ms"], 5_000);
    let p = local.call("computer.view_preview", preview(&next)).await.unwrap();
    k.clock().advance(5_000);
    assert!(local.call("computer.view_allow", json!({"request":next,"preview":p["preview"]})).await.is_err());
    assert!(sessions(&viewer).await["view"].is_null());
    k.shutdown().await;
}

#[tokio::test]
async fn stop_revoke_role_change_and_new_readers_win_even_after_approval() {
    let (k, local, _) = host().await;
    let viewer = paired(&k, &local);
    for op in [
        "computer.stop",
        "computer.stop_all",
        "computer.allow_app",
        "devices.set_role",
        "devices.pair_start",
        "devices.revoke",
    ] {
        let request = ask(&viewer).await;
        approve(&local, &request).await;
        match op {
            "computer.allow_app" => {
                grant(&local, false).await;
                grant(&local, true).await;
            }
            "devices.set_role" => {
                local.call(op, json!({"id":"dev_mira","role":"member","every":true})).await.unwrap();
                local.call(op, json!({"id":"dev_mira","role":"owner"})).await.unwrap();
            }
            "devices.pair_start" => {
                let p = local.call(op, json!({"role":"viewer"})).await.unwrap();
                assert!(viewer.call("computer.view_frame", request.clone()).await.is_err());
                local.call("devices.pair_cancel", json!({"id":p["id"]})).await.unwrap();
            }
            "devices.revoke" => {
                local.call(op, json!({"id":"dev_mira"})).await.unwrap();
            }
            _ => {
                local.call(op, json!({})).await.unwrap();
                assert!(viewer.call("computer.view_request", json!({})).await.is_err());
                // Resetting ordinary computer control never revives approval.
                viewer.call("computer.reset", json!({})).await.unwrap();
            }
        }
        assert!(viewer.call("computer.view_frame", request).await.is_err(), "{op}");
        assert!(sessions(&local).await["view"].is_null());
    }
    assert!(viewer.call("computer.view_request", json!({})).await.is_err());
    k.shutdown().await;
}

#[tokio::test]
async fn local_control_shortcut_and_sleep_each_prevent_collection() {
    use chausar_kernel::hold::{self, Why};
    let (k, local, _) = host().await;
    let viewer = paired(&k, &local);
    let ws = local.workspace().unwrap();
    let task = ask(&viewer).await;
    approve(&local, &task).await;
    local.call("computer.tree", json!({"pid":PID})).await.unwrap();
    assert!(viewer.call("computer.view_request", json!({})).await.is_err());
    local.call("computer.release", json!({})).await.unwrap();
    assert!(viewer.call("computer.view_frame", task).await.is_err());
    let stopped = ask(&viewer).await;
    approve(&local, &stopped).await;
    chausar_computer::owner_said(&k, chausar_computer::watch::Says::Stop);
    local.call("computer.reset", json!({})).await.unwrap();
    assert!(viewer.call("computer.view_frame", stopped).await.is_err());
    let sleeping = ask(&viewer).await;
    approve(&local, &sleeping).await;
    k.db().write(|tx| hold::put(tx, ws, Why::Leaving)).unwrap();
    assert!(viewer.call("computer.view_frame", sleeping).await.is_err());
    assert!(viewer.call("computer.view_request", json!({})).await.is_err());
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn racing_collectors_never_receive_two_copies() {
    let (k, local, app) = host().await;
    let viewer = paired(&k, &local);
    let request = ask(&viewer).await;
    let p = approve(&local, &request).await;
    let barrier = Arc::new(tokio::sync::Barrier::new(2));
    let collect = || {
        let (viewer, request, barrier) = (viewer.clone(), request.clone(), barrier.clone());
        tokio::spawn(async move {
            barrier.wait().await;
            viewer.call("computer.view_frame", request).await
        })
    };
    let (a, b) = tokio::try_join!(collect(), collect()).unwrap();
    assert_ne!(a.is_ok(), b.is_ok());
    assert_eq!(a.or(b).unwrap()["base64"], p["base64"]);
    assert_eq!(app.did(), ["picture"]);
    k.shutdown().await;
}

#[tokio::test]
async fn a_restart_cannot_reopen_a_reviewed_picture() {
    let (k, local, app) = host().await;
    let viewer = paired(&k, &local);
    let request = ask(&viewer).await;
    approve(&local, &request).await;
    let home = testkit::power_cut(&k).home(&k).await;
    let restarted = testkit::open(home, k.clock().clone(), modules(&app, Autonomy::Prepare));
    restarted.start().await.unwrap();
    let owner = testkit::owner(&restarted);
    assert!(sessions(&owner).await["view"].is_null());
    let viewer = owner.with_device(Some("dev_mira"), true);
    assert!(viewer.call("computer.view_frame", request).await.is_err());
    restarted.shutdown().await;
}

#[tokio::test]
async fn unapproved_sensitive_and_unreadable_windows_never_leave_the_host() {
    let (k, local, app) = host().await;
    let viewer = paired(&k, &local);
    grant(&local, false).await;
    let request = ask(&viewer).await;
    assert!(local.call("computer.view_preview", preview(&request)).await.is_err());
    grant(&local, true).await;
    app.0.lock().unwrap().app.name = "Passwords".into();
    assert!(local.call("computer.view_preview", preview(&request)).await.is_err());
    app.0.lock().unwrap().app.name = "Fixture Mail".into();
    app.0.lock().unwrap().focus_unreadable = true;
    assert!(local.call("computer.view_preview", preview(&request)).await.is_err());
    assert!(viewer.call("computer.view_frame", request).await.is_err());
    assert!(app.did().is_empty());
    k.shutdown().await;
}

#[tokio::test]
async fn no_agent_workflow_teammate_or_unprotected_connection_can_share_at_any_level() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let app = mail();
        let k = testkit::kernel(modules(&app, level)).await;
        let owner = testkit::owner(&k);
        let viewer = paired(&k, &owner);
        let r = ask(&viewer).await;
        let ws = owner.workspace().unwrap();
        for actor in [
            Actor::Agent { agent_id: "helper".into(), run_id: "job".into() },
            Actor::Workflow { workflow_id: "flow".into(), run_id: "job".into(), step: None, reach: None },
            Actor::Person { device_id: "dev_mira".into(), role: Role::Member },
            Actor::Person { device_id: "dev_mira".into(), role: Role::Viewer },
            Actor::System { name: "test".into() },
            Actor::Owner,
        ] {
            let c = k.ctx(actor, Some(ws)).with_device(Some("dev_mira"), false).with_remote_origin(true);
            for (op, args) in [
                ("computer.view_request", json!({})),
                ("computer.view_request", json!({"live":true})),
                ("computer.view_update", json!({"request":r,"preview":"unknown","live":true})),
                ("computer.view_preview", preview(&r)),
                ("computer.view_allow", json!({"request":r,"preview":"unknown"})),
                ("computer.view_frame", r.clone()),
                ("computer.view_end", json!({"id":r["id"]})),
            ] {
                let error = c.call(op, args).await.unwrap_err();
                assert_eq!(error.code, Code::Denied, "{op} {error:?}");
            }
        }
        assert!(app.did().is_empty());
        k.shutdown().await;
    }
}

#[tokio::test]
async fn failed_or_replaced_window_never_substitutes_a_region_or_another_window() {
    let (k, local, app) = host().await;
    let viewer = paired(&k, &local);
    let request = ask(&viewer).await;
    let take = || local.call("computer.view_preview", preview(&request));
    {
        let mut w = app.0.lock().unwrap();
        let mut other = w.windows[0].clone();
        other.id = 2;
        w.windows.insert(0, other);
        w.capture_error = true;
    }
    assert!(take().await.is_err());
    assert_eq!(app.did(), ["picture"]);
    assert!(viewer.call("computer.view_frame", request.clone()).await.is_err());

    let changed = app.clone();
    {
        let mut w = app.0.lock().unwrap();
        w.capture_error = false;
        w.during_capture = Some(Box::new(move || {
            changed.0.lock().unwrap().windows[1].title = Some("Replacement".into());
        }));
    }
    assert!(take().await.is_err());
    assert_eq!(app.did(), ["picture", "picture"]);
    assert!(viewer.call("computer.view_frame", request.clone()).await.is_err());

    for cause in ["absent", "zero", "duplicate", "owner", "empty", "layer"] {
        let mut input = preview(&request);
        {
            let mut w = app.0.lock().unwrap();
            w.windows.truncate(1);
            let mut window = w.windows[0].clone();
            window.id = 1;
            match cause {
                "absent" => input["window"] = json!(9),
                "zero" => {
                    window.id = 0;
                    input["window"] = json!(0);
                }
                "duplicate" => w.windows.push(window.clone()),
                "owner" => window.app = "Other".into(),
                "empty" => window.bounds[2] = 0.,
                _ => window.layer = 1,
            }
            w.windows.push(window);
        }
        assert!(local.call("computer.view_preview", input).await.is_err(), "{cause}");
    }
    assert_eq!(app.did(), ["picture", "picture"]);
    assert!(viewer.call("computer.view_frame", request).await.is_err());
    k.shutdown().await;
}

#[tokio::test]
async fn windows_loses_reviewed_pixels_even_after_unlock() {
    use chausar_computer::platform::windows::Session::{Locked, Unknown, Unlocked};
    let (k, local, app) = host().await;
    let viewer = paired(&k, &local);
    app.0.lock().unwrap().session = Some(Unlocked);
    let request = ask(&viewer).await;
    let old = local.call("computer.view_preview", preview(&request)).await.unwrap();
    let allow = json!({"request":request,"preview":old["preview"]});
    app.0.lock().unwrap().session = Some(Unknown);
    assert!(local.call("computer.view_allow", allow.clone()).await.is_err());
    app.0.lock().unwrap().session = Some(Unlocked);
    assert!(local.call("computer.view_allow", allow).await.is_err());
    approve(&local, &request).await;
    app.0.lock().unwrap().session = Some(Locked);
    assert!(viewer.call("computer.view_frame", request.clone()).await.is_err());
    app.0.lock().unwrap().session = Some(Unlocked);
    assert!(viewer.call("computer.view_frame", request).await.is_err());
    assert_eq!(sessions(&local).await["view_starts"], 0);
    k.shutdown().await;
}

#[tokio::test]
async fn host_diagnostics_match_paired_request_errors_without_reading_windows() {
    use chausar_computer::platform::{Guide, Permissions, windows::Session};

    let (k, local, app) = host().await;
    let viewer = paired(&k, &local);
    for (platform, control, session, guidance, expected) in [
        ("macos", true, None, vec![], "Screen & System Audio Recording under Privacy & Security"),
        ("macos", false, None, vec![], "Accessibility"),
        ("linux", false, None, vec![], "has no X11 display"),
        (
            "linux",
            false,
            None,
            vec![Guide { permission: "wayland".into(), steps: String::new(), settings_url: None }],
            "uses Wayland",
        ),
        ("windows", true, Some(Session::Locked), vec![], "is locked. Ask the person"),
        ("windows", true, Some(Session::Unknown), vec![], "cannot verify an unlocked Windows desktop"),
        ("windows", true, Some(Session::Unlocked), vec![], "cannot share window pictures"),
    ] {
        {
            let mut w = app.0.lock().unwrap();
            w.permissions = Some(Permissions {
                platform: platform.into(),
                control,
                screen: false,
                verified: false,
                guidance,
            });
            w.session = session;
            w.during_windows = Some(Box::new(|| panic!("diagnostics must not read window data")));
        }
        let here = local.call("computer.status", json!({})).await.unwrap();
        let there = sessions(&viewer).await;
        let e = viewer.call("computer.view_request", json!({})).await.unwrap_err();
        let guidance =
            if platform == "macos" && !control { e.recovery.as_deref().unwrap() } else { &e.message };
        assert!(guidance.contains(expected), "{e:?}");
        assert_eq!(here["window_problem"], guidance);
        assert_eq!(there["window_problem"], guidance);
        assert!(!e.message.contains("Fixture Mail") && !e.message.contains("New message"));
        let denied = viewer.call("computer.status", json!({})).await.unwrap_err();
        assert_eq!(denied.code, Code::Denied);
        assert!(denied.recovery.unwrap().contains("A server connection uses the server’s desktop"));
    }
    {
        let mut w = app.0.lock().unwrap();
        w.session = None;
        w.permissions = None;
    }
    local.call("computer.stop", json!({})).await.unwrap();
    let stopped = viewer.call("computer.view_request", json!({})).await.unwrap_err();
    assert!(stopped.message.contains("choose Allow again"));
    assert_eq!(sessions(&viewer).await["window_problem"], stopped.message);
    let status = local.call("computer.status", json!({})).await.unwrap();
    assert_eq!(status["state"], "stopped");
    assert_eq!(status["window_problem"], stopped.message);
    let agent = testkit::agent(&k, "agent_mira");
    assert_eq!(agent.call("computer.status", json!({})).await.unwrap_err().message, stopped.message);
    assert_eq!(agent.call("computer.tree", json!({"pid":PID})).await.unwrap_err().message, stopped.message);
    assert!(app.did().is_empty());
    k.shutdown().await;
}
