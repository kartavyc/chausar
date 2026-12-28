use super::*;
use chausar_kernel::testkit;
use futures::poll;
use std::pin::pin;
use tokio::sync::{Notify, broadcast};

const PROFILE: &str = "reset_profile";
const OTHER: &str = "other_profile";

#[derive(Default)]
struct SyntheticChrome {
    pause_stop: bool,
    pause_open: bool,
    stops: AtomicUsize,
    creates: AtomicUsize,
    finish_stop: Notify,
    finish_open: Notify,
}

#[async_trait::async_trait]
impl Cdp for SyntheticChrome {
    async fn call(&self, _: Option<&str>, method: &str, params: Value) -> Result<Value> {
        Ok(match method {
            "Browser.close" => {
                self.stops.fetch_add(1, Ordering::SeqCst);
                if self.pause_stop {
                    self.finish_stop.notified().await;
                }
                json!({})
            }
            "Target.createTarget" => {
                self.creates.fetch_add(1, Ordering::SeqCst);
                if self.pause_open {
                    self.finish_open.notified().await;
                }
                json!({"targetId":"parent"})
            }
            "Target.attachToTarget" => json!({"sessionId":params["targetId"]}),
            "Runtime.evaluate" if params["expression"] == "document.readyState" => {
                json!({"result":{"value":"complete"}})
            }
            _ => json!({}),
        })
    }

    fn events(&self) -> broadcast::Receiver<CdpEvent> {
        broadcast::channel(1).1
    }

    fn closed(&self) -> bool {
        // Even a stale event from a connection that still claims to be open must be ignored.
        false
    }
}

fn make_profile(k: &Kernel, ws: &str, profile: &str) -> PathBuf {
    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO browser_profiles(id,workspace_id,name,kind,headless,created_at,updated_at)
                 VALUES(?,?,?,'named',1,0,0)",
                params![profile, ws, profile],
            )?;
            Ok(())
        })
        .unwrap();
    let dir = profile_dir(k, profile).unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("synthetic-data"), "fixture").unwrap();
    dir
}

fn install_chrome(k: &Kernel, h: &Hub, ws: &str, profile: &str, cdp: Arc<dyn Cdp>) {
    h.forbid_launch.store(true, Ordering::SeqCst);
    let r = Running {
        chrome: AsyncMutex::new(None),
        cdp,
        stopping: CancellationToken::new(),
        gate_writes: Mutex::default(),
        headless: true,
        gate: Gate::load(k, ws, profile).unwrap(),
        workers: Mutex::default(),
        from: Mutex::default(),
        last_used: AtomicI64::new(k.now()),
    };
    lock(&h.running).insert(profile.into(), Arc::new(r));
}

fn tab_ids(k: &Kernel, profile: &str) -> Vec<String> {
    k.db()
        .read(|db| {
            let mut q = db.prepare("SELECT id FROM browser_tabs WHERE profile_id=? ORDER BY id")?;
            Ok(q.query_map([profile], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
        })
        .unwrap()
}

#[tokio::test]
async fn reset_blocks_admission_and_rechecks_queued_work_after_cleanup() {
    for (op, count_key) in [("browser.profile_empty", "tabs"), ("browser.profile_forget", "tabs_closed")] {
        let k = testkit::kernel(vec![Box::new(crate::BrowserModule)]).await;
        let owner = testkit::owner(&k);
        let ws = owner.workspace().unwrap();
        let h = Hub::of(&k).unwrap();
        let dir = make_profile(&k, ws, PROFILE);
        let chrome = Arc::new(SyntheticChrome { pause_stop: true, ..Default::default() });
        let cdp: Arc<dyn Cdp> = chrome.clone();
        install_chrome(&k, &h, ws, PROFILE, cdp.clone());
        k.db().write(|tx| {
            tx.execute(
                "INSERT INTO browser_tabs(id,workspace_id,profile_id,url,title,state,reason,created_at,updated_at)
                 VALUES('old',?,?,'about:blank','','person',?,0,0)",
                params![ws, PROFILE, crate::checkout::REASON],
            )?;
            Ok(())
        }).unwrap();
        h.attach(&k, ws, PROFILE, "old", "parent", None, false, cdp.clone()).await.unwrap();
        let workspace =
            owner.call("workspaces.create", json!({"name":"Other","kind":"business"})).await.unwrap();
        let other_ws = workspace["id"].as_str().unwrap();
        let other = k.ctx(Actor::Owner, Some(other_ws));
        let other_dir = make_profile(&k, other_ws, OTHER);
        let other_chrome = Arc::new(SyntheticChrome::default());
        install_chrome(&k, &h, other_ws, OTHER, other_chrome.clone());

        let mut resetting = pin!(owner.call(op, json!({"id":PROFILE})));
        assert!(poll!(&mut resetting).is_pending());
        assert_eq!(chrome.stops.load(Ordering::SeqCst), 1);
        assert!(dir.join("synthetic-data").exists());

        let mut opening = pin!(owner.call("browser.open", json!({"profile":PROFILE,"url":"about:blank"})));
        let mut restoring = pin!(h.ensure(&owner, "old"));
        let mut handing_back =
            pin!(owner.call("browser.hand_back", json!({"tab":"old","clear_checkout":true})));
        let mut downloads = HashMap::new();
        let popup = CdpEvent {
            method: "Target.targetCreated".into(),
            params: json!({"targetInfo":{"type":"page","targetId":"popup","openerId":"parent"}}),
            session: None,
        };
        let mut popping =
            pin!(handle(&k, &h, PROFILE, ws, &cdp, std::path::Path::new("."), &mut downloads, popup));
        assert!(poll!(&mut opening).is_pending());
        assert!(poll!(&mut restoring).is_pending());
        assert!(poll!(&mut handing_back).is_pending());
        assert!(poll!(&mut popping).is_pending());
        assert_eq!(tab_ids(&k, PROFILE), ["old"]);
        assert_eq!(chrome.creates.load(Ordering::SeqCst), 0);

        assert_eq!(other.call(op, json!({"id": PROFILE})).await.unwrap_err().code, Code::NotFound);
        let mut other_opening =
            pin!(other.call("browser.open", json!({"profile":OTHER,"url":"about:blank"})));
        assert!(poll!(&mut other_opening).is_pending());
        assert_eq!(other_chrome.creates.load(Ordering::SeqCst), 1);

        chrome.finish_stop.notify_one();
        assert_eq!(resetting.await.unwrap()[count_key], 1);
        assert!(!dir.exists());
        assert!(other_dir.join("synthetic-data").exists());
        assert!(h.is_running(OTHER));
        other_opening.await.unwrap();
        assert!(!h.is_running(PROFILE));
        assert_eq!(load(&k, ws, "old").unwrap().state, crate::model::TabState::Closed);

        // The queued open owns the next slot. Empty permits a fresh tab, while Forget
        // rejects the old profile ID. The fixture supplies the fresh Chrome for Empty.
        if op == "browser.profile_empty" {
            let replacement = Arc::new(SyntheticChrome::default());
            install_chrome(&k, &h, ws, PROFILE, replacement.clone());
            opening.await.unwrap();
            assert_eq!(replacement.creates.load(Ordering::SeqCst), 1);
        } else {
            assert_eq!(opening.await.unwrap_err().code, Code::NotFound);
        }
        assert_eq!(restoring.await.err().unwrap().code, Code::NotAllowedNow);
        assert!(handing_back.await.is_err());
        popping.await.unwrap();
        assert_eq!(tab_ids(&k, PROFILE).len(), if op == "browser.profile_empty" { 2 } else { 1 });
        assert_eq!(chrome.creates.load(Ordering::SeqCst), 0);
    }
}

#[tokio::test]
async fn an_open_already_admitted_is_closed_by_the_waiting_reset() {
    let k = testkit::kernel(vec![Box::new(crate::BrowserModule)]).await;
    let owner = testkit::owner(&k);
    let ws = owner.workspace().unwrap();
    let h = Hub::of(&k).unwrap();
    let dir = make_profile(&k, ws, PROFILE);
    let chrome = Arc::new(SyntheticChrome { pause_open: true, ..Default::default() });
    install_chrome(&k, &h, ws, PROFILE, chrome.clone());

    let mut opening = pin!(owner.call("browser.open", json!({"profile":PROFILE,"url":"about:blank"})));
    assert!(poll!(&mut opening).is_pending());
    assert_eq!(chrome.creates.load(Ordering::SeqCst), 1);
    let ids = tab_ids(&k, PROFILE);
    assert_eq!(ids.len(), 1);
    let mut resetting = pin!(owner.call("browser.profile_empty", json!({"id":PROFILE})));
    assert!(poll!(&mut resetting).is_pending());
    assert_eq!(chrome.stops.load(Ordering::SeqCst), 0);

    chrome.finish_open.notify_one();
    assert!(poll!(&mut opening).is_pending());
    assert_eq!(resetting.await.unwrap()["tabs"], 1);
    assert_eq!(load(&k, ws, &ids[0]).unwrap().state, crate::model::TabState::Closed);
    assert!(!dir.exists());
    assert!(!h.is_live(&ids[0]));
    let _ = opening.await.unwrap();
}

#[tokio::test]
async fn reset_finishes_a_cancelled_stop_before_removing_the_folder() {
    let k = testkit::kernel(vec![Box::new(crate::BrowserModule)]).await;
    let owner = testkit::owner(&k);
    let ws = owner.workspace().unwrap();
    let h = Hub::of(&k).unwrap();
    let dir = make_profile(&k, ws, PROFILE);
    let chrome = Arc::new(SyntheticChrome { pause_stop: true, ..Default::default() });
    install_chrome(&k, &h, ws, PROFILE, chrome.clone());

    let mut stopping = Box::pin(h.stop_profile(PROFILE));
    assert!(poll!(&mut stopping).is_pending());
    assert_eq!(chrome.stops.load(Ordering::SeqCst), 1);
    drop(stopping);

    let mut resetting = pin!(owner.call("browser.profile_forget", json!({"id":PROFILE})));
    assert!(poll!(&mut resetting).is_pending());
    assert_eq!(chrome.stops.load(Ordering::SeqCst), 2);
    assert!(dir.join("synthetic-data").exists());
    chrome.finish_stop.notify_one();
    assert_eq!(resetting.await.unwrap()["tabs_closed"], 0);
    assert!(!dir.exists());
}
