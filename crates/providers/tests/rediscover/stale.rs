use super::{one, start};
use async_trait::async_trait;
use chausar_kernel::kernel::{OwnerDevice, OwnerDevices};
use chausar_kernel::testkit::{eventually, kernel, owner};
use chausar_kernel::{Module, Result, Setup};
use chausar_providers::backend::{Backend, Found, Health, SignIn, SignInWay};
use chausar_providers::manage::{ProviderKind, Providers};
use chausar_providers::runtime::{Capabilities, Ended, ModelInfo, Runtime, TurnEvent, TurnRequest};
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;
use tokio::sync::Notify;

struct SlowProgram {
    scans: AtomicUsize,
    started: Notify,
    finish: Mutex<mpsc::Receiver<()>>,
}

impl SlowProgram {
    fn new() -> (Arc<Self>, mpsc::Sender<()>) {
        let (finish, wait) = mpsc::channel();
        (Arc::new(Self { scans: 0.into(), started: Notify::new(), finish: Mutex::new(wait) }), finish)
    }

    async fn wait(&self) {
        tokio::time::timeout(Duration::from_secs(4), self.started.notified()).await.unwrap();
    }
}

#[async_trait]
impl Runtime for SlowProgram {
    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }
    async fn models(&self) -> Result<Vec<ModelInfo>> {
        panic!("discovery must not request models")
    }
    async fn turn(&self, _: TurnRequest, _: tokio::sync::mpsc::Sender<TurnEvent>) -> Result<Ended> {
        panic!("discovery must not start a turn")
    }
}

#[async_trait]
impl Backend for SlowProgram {
    async fn sign_in(&self, _: SignInWay) -> Result<SignIn> {
        panic!("discovery must not start sign-in")
    }
    async fn check(&self) -> Health {
        panic!("discovery must not check an account")
    }
    async fn glance(&self) -> Health {
        Health::new(Found::NotInstalled)
    }
    fn program_presence(&self) -> Option<Health> {
        self.scans.fetch_add(1, Ordering::SeqCst);
        self.started.notify_one();
        self.finish.lock().unwrap().recv_timeout(Duration::from_secs(8)).unwrap();
        Some(Health::new(Found::Unproven))
    }
}

#[tokio::test]
async fn a_timed_out_scan_returns_and_preserves_saved_presence_during_cooldown() {
    let (program, finish) = SlowProgram::new();
    let k = start(vec![("new", "New AI", program.clone() as Arc<dyn Backend>)]).await;
    let c = owner(&k);
    let first = tokio::spawn({
        let c = c.clone();
        async move { one(&c, "new").await }
    });
    program.wait().await;
    let saved = tokio::time::timeout(Duration::from_secs(4), first).await.unwrap().unwrap();
    assert_eq!(saved["state"], "not_installed");

    finish.send(()).unwrap();
    assert_eq!(one(&c, "new").await["state"], "not_installed");
    assert_eq!(program.scans.load(Ordering::SeqCst), 1);
    k.shutdown().await;
}

struct Device;

impl Module for Device {
    fn name(&self) -> &'static str {
        "test_owner_device"
    }
    fn register(&self, s: &mut Setup) {
        s.provide(Arc::new(OwnerDevices(|db, id| {
            let grant: Option<String> =
                db.query_row("SELECT (SELECT value FROM settings WHERE key=?)", [id], |r| r.get(0))?;
            Ok(grant.map(|grant| OwnerDevice { name: "Test device".into(), grant }))
        })));
    }
}

#[tokio::test]
async fn a_scan_discards_results_after_the_provider_or_device_changes() {
    for disconnect in [true, false] {
        let (program, finish) = SlowProgram::new();
        let k = kernel(vec![
            Box::new(Providers::only(vec![("new", "New AI", ProviderKind::Program, program.clone())])),
            Box::new(Device),
        ])
        .await;
        let c = owner(&k);
        eventually("the first look", || {
            c.read(|db| Ok(db.query_row("SELECT glanced_at IS NOT NULL FROM providers", [], |r| r.get(0))?))
                .unwrap()
        })
        .await;
        let device = "owner_fixture";
        c.write(|tx| {
            tx.execute("INSERT INTO settings(key,value,updated_at) VALUES (?,'1',?)", (device, tx.now))?;
            Ok(())
        })
        .unwrap();
        let scan = tokio::spawn({
            let paired = c.clone().with_device(Some(device), true);
            async move { paired.call("providers.recheck", json!({"id":"new"})).await.unwrap() }
        });
        program.wait().await;
        let state = if disconnect {
            c.call("providers.disconnect", json!({"id":"new"})).await.unwrap();
            "off"
        } else {
            c.write(|tx| {
                tx.execute("UPDATE settings SET value='2' WHERE key=?", [device])?;
                Ok(())
            })
            .unwrap();
            "not_installed"
        };
        finish.send(()).unwrap();
        assert_eq!(tokio::time::timeout(Duration::from_secs(4), scan).await.unwrap().unwrap(), json!([]));
        let listed = one(&c.without_optional_fetches(), "new").await;
        assert_eq!(listed["state"], state);
        assert_eq!(listed["connected"], false);
        if disconnect {
            assert_eq!(listed["reason"], "You switched it off.");
        }
        k.shutdown().await;
    }
}
