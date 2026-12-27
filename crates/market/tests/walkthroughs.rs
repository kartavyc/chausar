//! The property walkthroughs playbook passes, really builds the walkthrough of one flat in its story,
//! shows it twice and hands it over, and each protection in it is held by a test that fails when the
//! protection is taken out. Its correspondence is kept in
//! docs/verification/playbooks/interactive-property-walkthroughs/. With `CHAUSAR_SITE_OUT=<folder>`
//! the zip of the version the client kept is written there, for pictures.

mod written;

use base64::Engine;
use chausar_market::check::{self, CheckReport, Verdict};
use chausar_market::{Market, Modules, load};
use serde_json::json;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

const ID: &str = "interactive-property-walkthroughs";

fn modules() -> Vec<Box<dyn chausar_kernel::Module>> {
    let mut all: Vec<Box<dyn chausar_kernel::Module>> =
        chausar_engine::modules().into_iter().filter(|m| m.name() != "market").collect();
    all.push(Box::new(Market::new(modules)));
    all
}

fn playbook() -> BTreeMap<String, String> {
    load::read_dir(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../playbooks").join(ID))
        .expect("playbook")
}

/// Runs the check; with `keep`, writes the zip the story handed over to that folder first.
async fn run(files: &BTreeMap<String, String>, keep: Option<&PathBuf>) -> CheckReport {
    let m: Modules = Arc::new(modules);
    let (k, home) = chausar_market::scratch_engine(&m).await;
    let r = check::check(&k, files, &[]).await;
    if let Some(dir) = keep {
        let c = chausar_kernel::testkit::owner(&k);
        let sites = c.call("sites.list", json!({})).await.expect("sites");
        let site = sites
            .as_array()
            .into_iter()
            .flatten()
            .find(|s| s["title"] == "Kesar Realty: baner-2bhk")
            .expect("the story's site");
        let handed = c.call("sites.handovers", json!({"site_id": site["id"]})).await.expect("handovers");
        let zip_path = handed
            .as_array()
            .and_then(|h| h.first())
            .and_then(|h| h["zip_path"].as_str())
            .map(str::to_string);
        let zip_path = zip_path.expect("the story handed a version over");
        let f = c.call("files.read", json!({"path": zip_path, "encoding": "base64"})).await.expect("the zip");
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(f["base64"].as_str().expect("base64"))
            .expect("zip");
        std::fs::create_dir_all(dir).expect("folder");
        std::fs::write(dir.join("baner-2bhk.zip"), bytes).expect("write the zip");
    }
    k.shutdown().await;
    let _ = std::fs::remove_dir_all(home);
    r
}

fn shown(r: &CheckReport) -> String {
    r.problems
        .iter()
        .map(|p| format!("{:?} {} {} {}: {}", p.level, p.code, p.file, p.path, p.message))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The playbook with one protection taken out: `from` must be there exactly as many times as said.
fn without(file: &str, from: &str, to: &str, times: usize) -> BTreeMap<String, String> {
    let mut f = playbook();
    let t = f.get_mut(file).unwrap_or_else(|| panic!("{file} is not in the playbook"));
    assert_eq!(
        t.matches(from).count(),
        times,
        "{from:?} is not in {file} {times} times; the test needs updating"
    );
    *t = t.replace(from, to);
    f
}

async fn fails_without(file: &str, from: &str, to: &str, times: usize) {
    let r = run(&without(file, from, to, times), None).await;
    let broke = r.verdict != Verdict::Pass || r.scenarios.iter().any(|s| s.failed > 0) || r.errors > 0;
    assert!(broke, "Taking {from:?} out of {file} changed nothing the check notices.");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_story_makes_shows_and_hands_over_a_walkthrough() {
    let keep = std::env::var("CHAUSAR_SITE_OUT").ok().map(PathBuf::from);
    let r = run(&playbook(), keep.as_ref()).await;
    assert_eq!((r.errors, r.warnings, r.blocked), (0, 0, 0), "{}", shown(&r));
    assert_eq!(r.verdict, Verdict::Pass);
    for s in &r.scenarios {
        assert_eq!(s.failed, 0, "{} failed", s.id);
    }
    for id in ["the-story", "refusals", "same-sheet-twice", "own-checks"] {
        assert!(r.scenarios.iter().any(|s| s.id == id), "{id} did not run");
    }
    let story = r.scenarios.iter().find(|s| s.id == "the-story").expect("story");
    let shown_twice = story.transcript.iter().filter(|t| t.files.iter().any(|f| f.contains(".zip"))).count();
    assert_eq!(shown_twice, 2, "the walkthrough is shown, corrected and shown again");
    let kept = story
        .transcript
        .iter()
        .find(|t| t.subject.as_deref().is_some_and(|s| s.ends_with("the walkthrough is yours")))
        .expect("kept");
    assert!(kept.text.contains("needs no account with us"), "{}", kept.text);
    let invoices = story
        .transcript
        .iter()
        .filter(|t| t.subject.as_deref().is_some_and(|s| s.contains("invoice INV")))
        .count();
    assert_eq!(invoices, 2, "one invoice for each half");
    let differ = written::changed(ID, &r.scenarios);
    assert!(
        differ.is_empty(),
        "The messages changed: {}. Run again with CHAUSAR_BLESS=1, read what changed, and commit it.",
        differ.join(", ")
    );
}

// Each of these takes one protection out, and the check must then fail.

#[tokio::test(flavor = "multi_thread")]
async fn a_home_without_its_registration_is_not_made() {
    fails_without(
        "workflows/make-walk.json",
        "if (f.needs_rera && !String(f.rera_project",
        "if (false && !String(f.rera_project",
        1,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn no_photo_is_taken_in_while_the_rights_are_unclear() {
    fails_without("workflows/take-walkthrough.json", "return {ok: !want.length,", "return {ok: true,", 1)
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn another_homes_photo_is_refused() {
    fails_without("workflows/make-walk.json", "if (twin) reasons.push", "if (false) reasons.push", 1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn one_firm_gets_one_note() {
    fails_without("workflows/find-homes.json", "return {fresh: !taken};", "return {fresh: true};", 1).await;
}
