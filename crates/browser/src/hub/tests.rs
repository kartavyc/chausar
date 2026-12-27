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
    let chrome = Arc::new(DelayedPopup::default());
    let cdp: Arc<dyn Cdp> = chrome.clone();
    k.db().write(|tx| {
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

    // An immediate reader must not try to restore or relaunch Chrome. No profile
    // exists yet, so such a lookup would fail without ever starting a real process.
    let mut first = pin!(h.ensure(&k, &id));
    assert!(poll!(&mut first).is_pending());
    assert!(poll!(pin!(h.ensure(&k, "one"))).is_ready());
    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO browser_profiles(id,workspace_id,name,kind,agent_id,headless,created_at,updated_at)
                 VALUES('profile',?,'Session','agent','tester',1,0,0)",
                [&ws],
            )?;
            Ok(())
        })
        .unwrap();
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
