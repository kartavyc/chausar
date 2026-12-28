use super::*;
use chausar_kernel::testkit;
use futures::poll;
use std::pin::pin;
use tokio::sync::{Notify, broadcast};

/// Stop exactly between discovery of a popup and completion of its Chrome session.
#[derive(Default)]
struct DelayedPopup(Notify);

#[async_trait::async_trait]
impl Cdp for DelayedPopup {
    async fn call(&self, session: Option<&str>, method: &str, params: Value) -> Result<Value> {
        if method == "Target.attachToTarget" {
            return Ok(json!({"sessionId": params["targetId"]}));
        }
        if session == Some("popup") && method == "Network.setBypassServiceWorker" {
            self.0.notified().await;
        }
        Ok(json!({}))
    }
    fn events(&self) -> broadcast::Receiver<CdpEvent> {
        broadcast::channel(1).1
    }
    fn closed(&self) -> bool {
        false
    }
}

#[tokio::test]
async fn a_new_popup_waits_for_its_own_session_and_respects_a_takeover() {
    let k = testkit::kernel(vec![Box::new(crate::BrowserModule)]).await;
    let ws = testkit::first_workspace(&k);
    let h = Hub::of(&k).unwrap();
    h.forbid_launch.store(true, Ordering::SeqCst);
    let chrome = Arc::new(DelayedPopup::default());
    let cdp: Arc<dyn Cdp> = chrome.clone();
    k.db().write(|tx| {
        tx.execute(
            "INSERT INTO browser_profiles(id,workspace_id,name,kind,agent_id,headless,created_at,updated_at)
             VALUES('profile',?,'Session','agent','tester',1,0,0)",
            [&ws],
        )?;
        tx.execute(
            "INSERT INTO browser_tabs(id,workspace_id,profile_id,agent_id,url,title,state,created_at,updated_at)
             VALUES('one',?,'profile','tester','about:blank','','agent',0,0)",
            [&ws],
        )?;
        Ok(())
    }).unwrap();
    h.attach(&k, &ws, "profile", "one", "parent", None, false, cdp.clone()).await.unwrap();
    let event = CdpEvent {
        method: "Target.targetCreated".into(),
        params: json!({"targetInfo":{"type":"page","targetId":"popup","openerId":"parent"}}),
        session: None,
    };
    let mut downloads = HashMap::new();
    let mut registering =
        pin!(handle(&k, &h, "profile", &ws, &cdp, std::path::Path::new("."), &mut downloads, event));
    assert!(poll!(&mut registering).is_pending());
    let id: String = k
        .db()
        .read(|db| Ok(db.query_row("SELECT id FROM browser_tabs WHERE opener='one'", [], |r| r.get(0))?))
        .unwrap();

    // An immediate reader waits for attachment while the already live parent stays usable.
    let owner = testkit::owner(&k);
    let mut first = pin!(h.ensure(&owner, &id));
    assert!(poll!(&mut first).is_pending());
    assert!(poll!(pin!(h.ensure(&owner, "one"))).is_ready());
    let agent = testkit::agent(&k, "tester");
    let mut action = pin!(crate::ops::drive(&agent, &id));
    assert!(poll!(&mut action).is_pending());
    k.db()
        .write(|tx| {
            tx.advance::<HandoffMachine>(&id, TabEvent::Take, None)?;
            Ok(())
        })
        .unwrap();
    chrome.0.notify_one();
    registering.await.unwrap();
    assert_eq!(first.await.unwrap().target, "popup");
    assert_eq!(action.await.err().unwrap().code, Code::NotAllowedNow);
    assert!(lock(&h.attaching).is_empty());
}

#[tokio::test]
async fn cancellation_releases_all_waiters_including_close() {
    let h = Hub::default();
    let reservation = h.attaching("one");
    let mut waiter = pin!(h.wait_for_attachment("one"));
    let mut closing = pin!(h.close_tab("one"));
    assert!(poll!(&mut waiter).is_pending());
    assert!(poll!(&mut closing).is_pending());
    drop(reservation);
    assert!(poll!(&mut waiter).is_ready());
    assert!(poll!(&mut closing).is_ready());
}

#[derive(Default)]
struct ResetPage {
    redirected: AtomicBool,
    commands: Mutex<Vec<String>>,
}

#[async_trait::async_trait]
impl Cdp for ResetPage {
    async fn call(&self, _: Option<&str>, method: &str, params: Value) -> Result<Value> {
        lock(&self.commands).push(method.into());
        let original = "http://127.0.0.1:8000/";
        match method {
            "Target.attachToTarget" => Ok(json!({"sessionId":"session"})),
            "Storage.getStorageKeyForFrame" => Ok(json!({"storageKey":original})),
            "Storage.getCookies" => Ok(json!({"cookies":[]})),
            "Page.getFrameTree" => {
                let url =
                    if self.redirected.load(Ordering::SeqCst) { "http://127.0.0.1:9000/" } else { original };
                Ok(json!({"frameTree":{"frame":{"id":"target","loaderId":"doc","url":url}}}))
            }
            "Storage.clearDataForStorageKey" => {
                assert_eq!(params["storageKey"], original);
                assert!(
                    !params["storageTypes"]
                        .as_str()
                        .unwrap()
                        .split(',')
                        .any(|s| matches!(s, "cookies" | "all"))
                );
                Err(Error::unavailable("Unsupported in this fixture."))
            }
            _ => Ok(json!({})),
        }
    }
    fn events(&self) -> broadcast::Receiver<CdpEvent> {
        broadcast::channel(1).1
    }
    fn closed(&self) -> bool {
        false
    }
}

#[tokio::test]
async fn site_reset_rechecks_the_live_frame_and_never_falls_back_to_a_wider_scope() {
    let k = testkit::kernel(vec![Box::new(crate::BrowserModule)]).await;
    let ws = testkit::first_workspace(&k);
    let c = testkit::owner(&k);
    let profile = c.call("browser.profile_create", json!({"name":"Sample"})).await.unwrap();
    let id = profile["id"].as_str().unwrap();
    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO browser_tabs(id,workspace_id,profile_id,url,title,state,created_at,updated_at)
             VALUES('one',?,?,'http://127.0.0.1:8000/','','agent',0,0)",
                params![ws, id],
            )?;
            Ok(())
        })
        .unwrap();
    let h = Hub::of(&k).unwrap();
    let page = Arc::new(ResetPage::default());
    h.attach(&k, &ws, id, "one", "target", None, false, page.clone()).await.unwrap();
    for redirect in [true, false] {
        page.redirected.store(false, Ordering::SeqCst);
        let target =
            json!({"tab":"one","profile_id":id,"profile_name":"Sample","origin":"http://127.0.0.1:8000"});
        let review = c.call("browser.site_reset_review", target).await.unwrap();
        // The tab row and storage key still show the reviewed address when Chrome redirects.
        page.redirected.store(redirect, Ordering::SeqCst);
        lock(&page.commands).clear();
        let error =
            c.call("browser.site_reset", json!({"review":review,"confirmed":true})).await.unwrap_err();
        let mut expected = vec!["Storage.getStorageKeyForFrame", "Storage.getCookies", "Page.getFrameTree"];
        if redirect {
            assert_eq!(error.code, Code::Conflict);
        } else {
            expected.push("Storage.clearDataForStorageKey");
        }
        assert_eq!(*lock(&page.commands), expected);
    }
}

#[tokio::test]
async fn a_tag_requires_a_live_agent_tab_and_revocation_removes_its_grant() {
    use chausar_kernel::kernel::{BrowserChat, ShareBrowserTab};
    let k = testkit::kernel(vec![Box::new(crate::BrowserModule)]).await;
    let owner = testkit::owner(&k);
    let ws = owner.workspace().unwrap();
    let profile = owner.call("browser.profile_create", json!({"name":"Sample"})).await.unwrap();
    let id = profile["id"].as_str().unwrap();
    k.db().write(|tx| {
        tx.execute(
            "INSERT INTO browser_tabs(id,workspace_id,profile_id,url,title,state,created_at,updated_at,conversation_id,chat_isolated)
             VALUES('tab_checked',?,?,'https://sample.invalid/','','agent',0,0,'other',1)",params![ws,id])?;
        Ok(())
    }).unwrap();
    let h = Hub::of(&k).unwrap();
    h.forbid_launch.store(true, Ordering::SeqCst);
    let page = Arc::new(ResetPage::default());
    let t = h.attach(&k, ws, id, "tab_checked", "target", None, false, page).await.unwrap();
    *lock(&t.url) = "https://sample.invalid/".into();
    let grant = k.ext::<ShareBrowserTab>().unwrap();
    let chat = BrowserChat { id: "chosen".into(), isolated: false };
    let share = || owner.write(|tx| (grant.0)(&owner, tx, &chat, "sample", &t.id));
    let count = || {
        owner
            .read(|db| {
                Ok(db.query_row("SELECT count(*) FROM browser_tab_shares", [], |r| r.get::<_, i64>(0))?)
            })
            .unwrap()
    };
    assert!(share().is_err());
    owner.call("browser.profile_agents", json!({"id":id,"agents":["sample"]})).await.unwrap();
    t.person.store(true, Ordering::SeqCst);
    assert!(share().is_err());
    t.person.store(false, Ordering::SeqCst);
    assert_eq!(count(), 0);
    share().unwrap();
    share().unwrap();
    assert_eq!(count(), 1);
    owner.call("browser.profile_agents", json!({"id":id,"agents":[]})).await.unwrap();
    assert_eq!(count(), 0);
    owner.call("browser.profile_agents", json!({"id":id,"agents":["sample"]})).await.unwrap();
    h.close_tab(&t.id).await;
    assert!(share().is_err());
    assert_eq!(count(), 0);
}
