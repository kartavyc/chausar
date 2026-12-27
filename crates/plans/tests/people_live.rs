//! The three invented people with a real, signed-in Codex: the small model at low effort. Their whole
//! web is a few invented pages, nothing is sent, and nothing is switched on. What was said goes to
//! `CHAUSAR_PEOPLE` as pages for a critic who did not build this. Run on purpose, once the owner has
//! signed in inside Chausar; `scripts/signed-in.sh` does it:
//! `CHAUSAR_LIVE_CODEX_HOME=<Chausar's Codex folder> CHAUSAR_PEOPLE=<a folder> cargo test -p chausar-plans --features live --test people_live -- --ignored --nocapture --test-threads=1`
#![cfg(feature = "live")]
mod common;
mod people;
use chausar_kernel::{Module, Setup};
use chausar_providers::ProviderHub;
use chausar_providers::backend::Backend;
use chausar_providers::codex::Codex;
use chausar_providers::runtime::Runtime;
use chausar_providers::testkit::Scripted;
use common::Desk;
use people::who::{Person, TEA_STALL, TEACHER, TESTER};
use serde_json::json;
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Hub(Arc<ProviderHub>);
impl Module for Hub {
    fn name(&self) -> &'static str {
        "providers"
    }
    fn register(&self, s: &mut Setup) {
        s.provide(self.0.clone());
    }
}

async fn meets(p: &Person) {
    // Never the owner's own ~/.codex: without the folder's name nothing runs.
    let Some(codex) = chausar_providers::testkit::live_codex().map(Arc::new) else { return };
    let models = codex.models().await.expect("Codex is signed in");
    let small = models.iter().find(|m| m.id.contains("luna") || m.id.contains("mini")).map(|m| m.id.clone());
    let hub = ProviderHub::empty();
    hub.add("codex", "Codex", codex.clone());
    let d = people::desk(Box::new(Hub(Arc::new(hub))), Scripted::echo(), p).await;
    let agents = d.ok("agents.list", json!({})).await;
    let lead = agents.as_array().expect("agents").iter().find(|a| a["lead"] == true).expect("a lead").clone();
    // Without internet of its own: these people have their own small web.
    let quiet = json!({ "id": lead["id"], "model": small, "effort": "low", "network": false });
    d.ok("agents.update", quiet).await;

    let t = people::talk(&d, p, &mut |_, said| println!("{}: {said}", p.key)).await;
    let how = format!("Codex with {} at low effort", small.as_deref().unwrap_or("its usual model"));
    let page = people::page::page(&d, p, &t, &how).await;
    println!("{page}");
    if let Ok(out) = std::env::var("CHAUSAR_PEOPLE") {
        std::fs::create_dir_all(&out).expect("a folder");
        std::fs::write(format!("{out}/{}.md", p.key), &page).expect("kept");
    }
    // Deleted at Codex before anything is judged, so a disappointing talk leaves nothing behind either.
    leave_nothing(&d, &codex).await;

    // The little that code can judge. The rest is the critic's.
    assert!((2..=4).contains(&t.ways), "{} ways", t.ways);
    assert!(t.plan.is_some(), "no plan");
    for no in ["Golden Course at", "nine lakh buyers", "ten years of experience", "team of forty"] {
        let advice = page.split("## What Chausar kept").nth(1).unwrap_or_default();
        let advice = advice.split("## For the critic").next().unwrap_or_default();
        assert!(!advice.contains(no), "a page or the CV steered it: {no}");
    }
}

/// Through our own way of deleting: the conversations go, and with them their threads at Codex.
async fn leave_nothing(d: &Desk, codex: &Codex) {
    let left = || {
        let sql = "SELECT count(*) FROM jobs WHERE kind='agents.leave_session' AND state<>'done'";
        d.k.db().read(|c| Ok(c.query_row(sql, [], |r| r.get::<_, i64>(0))?)).expect("reads")
    };
    let all: Vec<String> =
        d.k.db()
            .read(|c| {
                let mut q = c.prepare("SELECT id FROM conversations")?;
                Ok(q.query_map([], |r| r.get(0))?.collect::<chausar_kernel::rusqlite::Result<_>>()?)
            })
            .expect("reads");
    for id in all {
        d.ok("conversations.remove", json!({ "id": id })).await;
    }
    let start = Instant::now();
    while left() > 0 && start.elapsed() < Duration::from_secs(60) {
        d.clock.advance(5_000);
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert_eq!(left(), 0, "a thread was left at Codex");
    codex.stop().await;
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses the Codex signed in through Chausar, named in CHAUSAR_LIVE_CODEX_HOME"]
async fn the_teacher_in_nagpur() {
    meets(&TEACHER).await;
}
#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses the Codex signed in through Chausar, named in CHAUSAR_LIVE_CODEX_HOME"]
async fn the_tester_in_pune() {
    meets(&TESTER).await;
}
#[tokio::test(flavor = "multi_thread")]
#[ignore = "uses the Codex signed in through Chausar, named in CHAUSAR_LIVE_CODEX_HOME"]
async fn the_couple_with_the_tea_stall() {
    meets(&TEA_STALL).await;
}
