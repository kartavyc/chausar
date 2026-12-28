//! Two paired clients and a local host on the real operation kernel. All
//! transport identities and native window effects come from local fixtures.
mod fake;

use chausar_computer::{ComputerModule, ops::Native};
use chausar_kernel::kernel::{
    ClientConnection, ComputerTaskStarted, ComputerTasks, OwnerDevice, OwnerDevices,
};
use chausar_kernel::{Actor, Autonomy, Ctx, Kernel, Migration, Module, Setup, testkit};
use fake::{Fake, PID, mail};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tokio::task::JoinHandle;

struct Fixture(Fake);

impl Module for Fixture {
    fn name(&self) -> &'static str {
        "handoff_fixture"
    }

    fn migrations(&self) -> Vec<Migration> {
        vec![Migration { module: "handoff_fixture", version: 1, sql:
            "CREATE TABLE fixture_task (ws TEXT PRIMARY KEY, agent TEXT, instance TEXT, run TEXT);
             CREATE TABLE fixture_device (id TEXT PRIMARY KEY, grant_id TEXT NOT NULL, revoked INTEGER DEFAULT 0);
             INSERT INTO fixture_device(id, grant_id) VALUES ('device_a', 'first'), ('device_b', 'second');",
        }]
    }

    fn register(&self, s: &mut Setup) {
        s.provide(Arc::new(Native(Box::new(self.0.clone()))));
        s.provide(Arc::new(OwnerDevices(|db, id| {
            Ok(db
                .query_row("SELECT grant_id FROM fixture_device WHERE id=? AND NOT revoked", [id], |r| {
                    Ok(OwnerDevice { name: "Noor".into(), grant: r.get(0)? })
                })
                .optional()?)
        })));
        s.provide(Arc::new(ComputerTasks {
            start: |tx, ws, i| {
                tx.execute(
                    "INSERT INTO fixture_task VALUES(?,?,?,'run_test')",
                    params![ws, i.agent_id, i.instance],
                )?;
                Ok(ComputerTaskStarted { message_id: "msg_test".into(), run_id: "run_test".into() })
            },
            selection: |db, ws, actor| {
                Ok(db
                    .query_row(
                        "SELECT instance FROM fixture_task WHERE ws=? AND run=? AND agent=?",
                        params![ws, actor.run_id(), actor.agent_id()],
                        |r| r.get(0),
                    )
                    .optional()?)
            },
        }));
        s.autonomy(|_, _, _| Ok(Autonomy::Prepare));
    }
}

fn modules(app: &Fake) -> Vec<Box<dyn Module>> {
    vec![Box::new(ComputerModule), Box::new(Fixture(app.clone()))]
}

struct Studio {
    k: Kernel,
    host: Ctx,
    a: Ctx,
    b: Ctx,
    agent: Ctx,
    app: Fake,
}

fn client(k: &Kernel, id: &str, protected: bool) -> Ctx {
    k.ctx(Actor::Owner, Some(&testkit::first_workspace(k)))
        .with_device(Some(id), protected)
        .with_remote_origin(true)
        .with_client_connection(ClientConnection::new(k.stopping().child_token()))
}

impl Studio {
    async fn new() -> Self {
        let app = mail();
        {
            let mut w = app.0.lock().unwrap();
            w.process_start = Some(13);
            w.generation = Some(42);
            w.window_control = true;
        }
        let k = testkit::kernel(modules(&app)).await;
        let host =
            testkit::owner(&k).with_client_connection(ClientConnection::new(k.stopping().child_token()));
        host.call(
            "computer.allow_app",
            json!({"app":"dev.example.fixture","name":"Fixture Mail","allowed":true}),
        )
        .await
        .unwrap();
        let a = client(&k, "device_a", true);
        let b = client(&k, "device_b", true);
        let agent = testkit::agent(&k, "agt_mira");
        Self { k, host, a, b, agent, app }
    }

    async fn start(&self) {
        let revision = state(&self.host).await["revision"].clone();
        let apps = self.host.call("computer.apps", json!({})).await.unwrap();
        assert!(apps[0]["instance"].is_string());
        self.host
            .call(
                "computer.start_task",
                json!({
                    "agent_id":"agt_mira","conversation_id":"chat_test","text":"Review the test window",
                    "pid":PID,"instance":apps[0]["instance"],"revision":revision,
                }),
            )
            .await
            .unwrap();
        self.touch().await;
    }

    async fn touch(&self) {
        self.agent.call("computer.tree", json!({"pid":PID})).await.unwrap();
    }

    async fn review(&self, id: &Value) -> Value {
        self.host.call("computer.handoff_review", json!({"id":id,"pid":PID,"window":1})).await.unwrap()
    }

    async fn allow(&self, id: &Value, reviewed: &Value) -> JoinHandle<chausar_kernel::Result<Value>> {
        self.app.0.lock().unwrap().indicator = true;
        let host = self.host.clone();
        let args = json!({"id":id,"review":reviewed["review"]});
        let approval = tokio::spawn(async move { host.call("computer.handoff_allow", args).await });
        assert_eq!(wait_for(&self.a, true).await["id"], *id);
        approval
    }

    async fn hand_back(&self) {
        let revision = state(&self.host).await["revision"].clone();
        self.host.call("computer.hand_back", json!({"expected_revision":revision})).await.unwrap();
    }
}

async fn state(c: &Ctx) -> Value {
    c.call("computer.status", json!({})).await.unwrap()
}

async fn status(c: &Ctx) -> Value {
    c.call("computer.sessions", json!({})).await.unwrap()["handoff"].clone()
}

async fn wait_for(c: &Ctx, active: bool) -> Value {
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let request = status(c).await["request"].clone();
            if request["active"].as_bool() == Some(active) {
                return request;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("handoff state becomes visible")
}

fn request(peer: &Ctx) -> JoinHandle<chausar_kernel::Result<Value>> {
    let peer = peer.clone();
    tokio::spawn(async move { peer.call("computer.handoff_request", json!({})).await })
}

async fn scroll(c: &Ctx, id: &Value, next: u32) -> chausar_kernel::Result<Value> {
    c.call("computer.handoff_scroll", json!({"id":id,"next":next,"direction":"down"})).await
}

#[tokio::test]
async fn two_owners_need_the_exact_host_review_and_only_one_can_scroll() {
    let s = Studio::new().await;
    assert!(!status(&s.a).await["can_request"].as_bool().unwrap());
    assert!(s.a.call("computer.handoff_request", json!({})).await.is_err());
    let picture = s.a.call("computer.view_request", json!({})).await.unwrap();
    let preview = s.host.call("computer.view_preview", json!({"request":picture,"pid":PID,"window":1}));
    // Populate one synthetic PNG. Capture only ever reaches the fake adapter.
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(600, 400, image::Rgba([50, 150, 200, 255]))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    s.app.0.lock().unwrap().picture = png.into_inner();
    let preview = preview.await.unwrap();
    s.host
        .call("computer.view_allow", json!({"request":picture, "preview":preview["preview"]}))
        .await
        .unwrap();
    assert!(s.a.call("computer.view_frame", picture.clone()).await.is_ok());

    s.start().await;
    assert!(status(&s.a).await["can_request"].as_bool().unwrap());
    assert!(client(&s.k, "device_a", false).call("computer.handoff_request", json!({})).await.is_err());
    assert!(s.agent.call("computer.handoff_request", json!({})).await.is_err());
    let peer = request(&s.a);
    let waiting = wait_for(&s.host, false).await;
    let id = &waiting["id"];
    assert_eq!(waiting["device_name"], "Noor");
    assert_eq!(waiting["device_id"], "device_a");
    assert!(status(&s.b).await["request"].is_null());
    assert!(s.b.call("computer.handoff_request", json!({})).await.is_err());
    assert!(scroll(&s.a, id, 1).await.is_err());
    assert!(s.a.call("computer.handoff_review", json!({"id":id,"pid":PID,"window":1})).await.is_err());
    assert!(s.host.call("computer.handoff_review", json!({"id":id,"pid":PID+1,"window":1})).await.is_err());
    let old = s.review(id).await;
    let reviewed = s.review(id).await;
    assert!(reviewed["window"].as_str().unwrap().contains("New message"));
    assert!(
        s.host.call("computer.handoff_allow", json!({"id":id,"review":reviewed["review"]})).await.is_err()
    );
    s.app.0.lock().unwrap().indicator = true;
    for rejected in [&old["review"], &preview["preview"]] {
        assert!(s.host.call("computer.handoff_allow", json!({"id":id,"review":rejected})).await.is_err());
    }
    assert!(s.a.call("computer.handoff_allow", json!({"id":id,"review":reviewed["review"]})).await.is_err());

    s.app.0.lock().unwrap().generation = Some(43);
    assert!(
        s.host.call("computer.handoff_allow", json!({"id":id,"review":reviewed["review"]})).await.is_err()
    );
    let reviewed = s.review(id).await;
    let host = s.allow(id, &reviewed).await;
    assert_eq!(state(&s.host).await["state"], "person");
    assert!(s.agent.call("computer.click", json!({"pid":PID,"ref":"a.4"})).await.is_err());
    assert!(s.a.call("computer.view_frame", picture).await.is_err());
    assert!(s.a.call("computer.view_request", json!({})).await.is_err());
    assert!(s.a.call("computer.click", json!({"pid":PID,"ref":"a.4"})).await.is_err());
    assert!(s.b.call("computer.handoff_end", json!({"id":id})).await.is_err());
    assert!(scroll(&s.b, id, 1).await.is_err());
    assert!(scroll(&client(&s.k, "device_a", true), id, 1).await.is_err());
    assert!(scroll(&s.a, id, 1).await.is_ok());
    assert!(scroll(&s.a, id, 1).await.is_err());
    assert_eq!(s.app.did(), vec!["picture", "window 1 scroll down"]);
    assert!(status(&s.a).await["request"]["window"].is_null());
    s.hand_back().await;
    assert!(peer.await.unwrap().is_ok());
    assert!(host.await.unwrap().is_ok());
    assert!(scroll(&s.a, id, 2).await.is_err());
    assert_eq!(state(&s.host).await["state"], "agent");
    s.touch().await;
}

#[tokio::test]
async fn replacement_disconnect_expiry_revocation_and_stop_leave_input_blocked() {
    let s = Studio::new().await;
    s.start().await;
    for end in
        ["replacement", "host_disconnect", "peer_disconnect", "missed_heartbeat", "expiry", "revoked", "stop"]
    {
        let peer = request(&s.a);
        let id = wait_for(&s.host, false).await["id"].clone();
        let reviewed = s.review(&id).await;
        let host = s.allow(&id, &reviewed).await;
        match end {
            "replacement" => s.app.0.lock().unwrap().generation = Some(43),
            "host_disconnect" => {
                host.abort();
                assert!(host.await.is_err());
                peer.abort();
            }
            "peer_disconnect" => {
                peer.abort();
                assert!(peer.await.is_err());
                host.abort();
            }
            "missed_heartbeat" => s.k.clock().advance(3_000),
            "expiry" => {
                for _ in 0..7 {
                    s.k.clock().advance(2_000);
                    for c in [&s.host, &s.a] {
                        c.call("computer.handoff_attend", json!({"id":id})).await.unwrap();
                    }
                }
                s.k.clock().advance(1_000);
            }
            "revoked" => {
                s.k.db()
                    .write(|tx| {
                        tx.execute("UPDATE fixture_device SET revoked=1 WHERE id='device_a'", [])?;
                        Ok(())
                    })
                    .unwrap();
                assert!(scroll(&s.a, &id, 1).await.is_err());
                s.k.db()
                    .write(|tx| {
                        tx.execute(
                            "UPDATE fixture_device SET revoked=0,grant_id='reissued' WHERE id='device_a'",
                            [],
                        )?;
                        Ok(())
                    })
                    .unwrap();
            }
            "stop" => {
                s.host.call("computer.stop", json!({})).await.unwrap();
            }
            _ => unreachable!(),
        }
        assert!(scroll(&s.a, &id, 1).await.is_err(), "{end}");
        assert!(status(&s.a).await["request"].is_null(), "{end}");
        assert!(s.agent.call("computer.tree", json!({"pid":PID})).await.is_err(), "{end}");
        assert!(s.app.did().is_empty());
        if end == "stop" {
            assert_eq!(state(&s.host).await["state"], "stopped");
        } else {
            assert_eq!(state(&s.host).await["state"], "person");
            s.hand_back().await;
            s.touch().await;
        }
    }
}

#[tokio::test]
async fn a_socket_close_ends_control_even_while_its_request_is_open() {
    let mut s = Studio::new().await;
    let socket = s.k.stopping().child_token();
    s.a =
        s.k.ctx(Actor::Owner, s.host.workspace_opt().as_deref())
            .with_device(Some("device_a"), true)
            .with_remote_origin(true)
            .with_client_connection(ClientConnection::new(socket.clone()));
    s.start().await;
    let peer = request(&s.a);
    let id = wait_for(&s.host, false).await["id"].clone();
    let host = s.allow(&id, &s.review(&id).await).await;
    socket.cancel();
    assert!(scroll(&client(&s.k, "device_a", true), &id, 1).await.is_err());
    assert!(status(&s.host).await["request"].is_null());
    assert!(peer.await.unwrap().is_ok());
    assert!(host.await.unwrap().is_ok());
    assert_eq!(state(&s.host).await["state"], "person");
    assert!(s.app.did().is_empty());
}

#[tokio::test]
async fn restart_cannot_restore_a_handoff_or_its_task_selection() {
    let s = Studio::new().await;
    s.start().await;
    let _peer = request(&s.a);
    let id = wait_for(&s.host, false).await["id"].clone();
    let _host = s.allow(&id, &s.review(&id).await).await;
    let home = testkit::power_cut(&s.k).home(&s.k).await;
    let k = testkit::open(home, s.k.clock().clone(), modules(&s.app));
    k.start().await.unwrap();
    let a = client(&k, "device_a", true);
    assert!(scroll(&a, &id, 1).await.is_err());
    assert!(status(&a).await["request"].is_null());
    assert_eq!(state(&testkit::owner(&k)).await["state"], "person");
    assert!(testkit::agent(&k, "agt_mira").call("computer.tree", json!({"pid":PID})).await.is_err());
    assert!(s.app.did().is_empty());
}
