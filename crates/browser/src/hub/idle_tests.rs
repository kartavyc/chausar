//! A real renderer, a manual kernel clock and pressure readings local to one sweep.
use super::*;
use crate::{BrowserModule, model::TabState, page::eval};
use chausar_kernel::testkit;

#[path = "../../tests/fixture/mod.rs"]
mod fixture;

struct NoRuns;

#[async_trait::async_trait]
impl chausar_kernel::Module for NoRuns {
    fn name(&self) -> &'static str {
        "test_chats"
    }
    fn register(&self, s: &mut chausar_kernel::Setup) {
        s.provide(Arc::new(BrowserAgentBusy(|_, _, _| Ok(false))));
    }
}

async fn open(c: &Ctx, base: &str, path: &str) -> String {
    c.call("browser.open", json!({"url":format!("{base}{path}"),"own_profile":true})).await.unwrap()["id"]
        .as_str()
        .unwrap()
        .into()
}

async fn reopen(c: &Ctx, id: &str) {
    let doc = c.call("browser.snapshot", json!({"tab":id})).await.unwrap();
    assert!(doc["snapshot"]["text"].as_str().unwrap().contains("Fixture home"));
}

#[tokio::test]
async fn pressure_changes_preserve_profiles_and_count_from_last_use() {
    if crate::chrome::find().is_none() {
        eprintln!("SKIPPED: no Chrome or Chromium on this computer");
        return;
    }
    let k = testkit::kernel(vec![Box::new(BrowserModule), Box::new(fixture::Net), Box::new(NoRuns)]).await;
    let h = Hub::of(&k).unwrap();
    let (base, _, seen) = fixture::serve().await;
    fixture::known(&k, &base);
    let a = testkit::agent(&k, "finch");
    let b = testkit::agent(&k, "tern");
    let owner = testkit::owner(&k);
    let first = open(&a, &base, "/").await;
    let untouched = open(&a, &base, "/").await;
    let watched = open(&a, &base, "/").await;
    let private = open(&a, &base, "/").await;
    let draft = open(&a, &base, "/form").await;
    let second = open(&b, &base, "/").await;
    assert_ne!(h.live(&first).unwrap().profile_id, h.live(&second).unwrap().profile_id);
    for (id, name) in [(&first, "Finch"), (&second, "Tern")] {
        eval(&h.live(id).unwrap(), &format!("localStorage.shop='{name}'")).await.unwrap();
    }
    eval(&h.live(&draft).unwrap(), "document.querySelector('textarea').value='Notes'").await.unwrap();

    // More than three candidates must not shorten either deadline.
    k.clock().advance(5 * MINUTE - 1);
    h.sweep_with_pressure(&k, 10 * MINUTE, || panic!("no sampling before five minutes")).await;
    k.clock().advance(1);
    h.sweep_with_pressure(&k, 10 * MINUTE, || pressure::elevated(Some(1))).await;
    for id in [&first, &untouched, &watched, &private, &draft, &second] {
        assert!(h.is_live(id));
    }
    owner.call("browser.watch", json!({"tab":watched,"on":true})).await.unwrap();
    a.call("browser.ask_person", json!({"tab":private,"reason":"Check the sample"})).await.unwrap();
    h.sweep_with_pressure(&k, 10 * MINUTE, || pressure::elevated(Some(2))).await;
    for (name, id) in [("first", &first), ("untouched", &untouched), ("second", &second)] {
        assert!(!h.is_live(id), "{name} failed to sleep under pressure");
    }
    for (c, id, name) in [(&a, &first, "Finch"), (&b, &second, "Tern")] {
        reopen(c, id).await;
        assert_eq!(eval(&h.live(id).unwrap(), "localStorage.shop").await.unwrap(), name);
        assert!(!h.is_live(&untouched));
    }

    // Pressure subsides. The ordinary ten-minute profile stop must also wait.
    k.clock().advance(15 * MINUTE - 1);
    h.sweep_with_pressure(&k, 10 * MINUTE, || pressure::elevated(Some(1))).await;
    assert!(h.is_live(&first) && h.is_live(&second));
    reopen(&a, &first).await;
    k.clock().advance(1);
    h.sweep_with_pressure(&k, 10 * MINUTE, || pressure::elevated(Some(1))).await;
    assert!(h.is_live(&first) && !h.is_live(&second));
    assert!(h.is_live(&watched) && h.is_live(&private));
    assert_eq!(
        eval(&h.live(&draft).unwrap(), "document.querySelector('textarea').value").await.unwrap(),
        "Notes"
    );

    // A new critical reading can reclaim the reused page after another five minutes.
    k.clock().advance(5 * MINUTE);
    h.sweep_with_pressure(&k, 10 * MINUTE, || pressure::elevated(Some(4))).await;
    assert!(!h.is_live(&first));
    assert!(h.is_live(&watched) && h.is_live(&private) && h.is_live(&draft));
    k.clock().advance(35 * MINUTE - 1);
    h.sweep(&k, 10 * MINUTE).await;
    let state = |id: &str| load(&k, &testkit::first_workspace(&k), id).unwrap().state;
    assert_eq!(state(&untouched), TabState::Agent);
    k.clock().advance(1);
    h.sweep(&k, 10 * MINUTE).await;
    assert_eq!(state(&untouched), TabState::Closed);
    assert_eq!(state(&first), TabState::Agent);
    assert_eq!(state(&second), TabState::Agent);
    assert_eq!(state(&private), TabState::Asked);
    assert!(h.is_live(&watched) && h.is_live(&private) && h.is_live(&draft));
    assert!(seen.all().iter().all(|event| !event.starts_with("submit")));
    h.stop_all().await;
}

#[tokio::test]
async fn a_lost_browser_does_not_start_an_idle_deadline() {
    if crate::chrome::find().is_none() {
        eprintln!("SKIPPED: no Chrome or Chromium on this computer");
        return;
    }
    let k = testkit::kernel(vec![Box::new(BrowserModule), Box::new(fixture::Net), Box::new(NoRuns)]).await;
    let h = Hub::of(&k).unwrap();
    let (base, _, _) = fixture::serve().await;
    fixture::known(&k, &base);
    let c = testkit::agent(&k, "finch");
    let tab = open(&c, &base, "/").await;
    let other = open(&c, &base, "/article").await;
    let profile = h.live(&tab).unwrap().profile_id.clone();
    let running = lock(&h.running)[&profile].clone();
    // Drop only this disposable profile's child, without a graceful Browser.close.
    drop(running.chrome.lock().await.take().unwrap());
    testkit::eventually("fixture browser disconnected", || running.cdp.closed()).await;
    k.clock().advance(61 * MINUTE);
    h.sweep(&k, 10 * MINUTE).await;
    assert!(h.running_profiles().is_empty());
    reopen(&c, &tab).await;
    assert!(!h.is_live(&other));
    assert_eq!(c.call("browser.tab", json!({"tab":other})).await.unwrap()["state"], "agent");
    h.stop_all().await;
}
