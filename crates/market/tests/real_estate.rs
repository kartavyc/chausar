//! The real estate website playbook passes, really builds and hands over a broker's site in its
//! story, and each protection in it is held by a test that fails when the protection is taken out.
//! Its correspondence is kept in docs/verification/playbooks/real-estate-website-transformation/.
//! With `CHAUSAR_SITE_OUT=<folder>` the story's handed-over zip is written there, for pictures.

mod written;

use base64::Engine;
use chausar_market::check::{self, CheckReport, Verdict};
use chausar_market::{Market, Modules, load};
use serde_json::json;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

const ID: &str = "real-estate-website-transformation";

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
            .find(|s| s["title"] == "Godavari Homes")
            .expect("the story's site");
        let handed = c.call("sites.handovers", json!({"site_id": site["id"]})).await.expect("handovers");
        let zip_path = handed
            .as_array()
            .and_then(|h| h.first())
            .and_then(|h| h["zip_path"].as_str())
            .map(str::to_string);
        let zip_path = zip_path.unwrap_or_else(|| "Websites/godavari-homes/v2/godavari-homes-v2.zip".into());
        let f = c.call("files.read", json!({"path": zip_path, "encoding": "base64"})).await.expect("the zip");
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(f["base64"].as_str().expect("base64"))
            .expect("zip");
        std::fs::create_dir_all(dir).expect("folder");
        std::fs::write(dir.join("godavari-homes.zip"), bytes).expect("write the zip");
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
async fn the_story_builds_and_hands_over_a_real_site() {
    let keep = std::env::var("CHAUSAR_SITE_OUT").ok().map(PathBuf::from);
    let r = run(&playbook(), keep.as_ref()).await;
    assert_eq!((r.errors, r.warnings, r.blocked), (0, 0, 0), "{}", shown(&r));
    assert_eq!(r.verdict, Verdict::Pass);
    for s in &r.scenarios {
        assert_eq!(s.failed, 0, "{} failed", s.id);
    }
    for id in ["the-story", "registration-missing", "banned-words", "same-sheet-twice"] {
        assert!(r.scenarios.iter().any(|s| s.id == id), "{id} did not run");
    }
    let story = r.scenarios.iter().find(|s| s.id == "the-story").expect("story");
    let handover = story
        .transcript
        .iter()
        .find(|t| t.files.iter().any(|f| f.ends_with(".zip") || f.contains(".zip ")))
        .expect("the handover went with its zip");
    assert!(handover.text.contains("first version we hand over"), "{}", handover.text);
    assert!(handover.text.contains("Pages that show a RERA registration number"), "{}", handover.text);
    // The two invoices of 2 January are issued in one run, in either order, so which of them is
    // number 1 changes from run to run. The record shows their number as N and keeps them in the
    // order of what they bill, as they may leave a minute apart.
    let mask = |t: &str| {
        regex::Regex::new(r"INV([/-])2026-27([/-])\d{4}")
            .expect("pattern")
            .replace_all(t, "INV${1}2026-27${2}N")
            .into_owned()
    };
    let mut scenarios = r.scenarios.clone();
    for s in &mut scenarios {
        for t in &mut s.transcript {
            t.text = mask(&t.text);
            t.subject = t.subject.as_deref().map(mask);
            t.files = t.files.iter().map(|f| mask(f)).collect();
            if let Some(a) = t.about.as_mut() {
                *a = mask(a);
            }
        }
        // They also leave on one day or the next, in either order: the record gives both the day
        // the first left.
        let is_invoice =
            |t: &chausar_market::check::Sent| t.about.as_deref().is_some_and(|a| a.starts_with("invoice "));
        let first = s.transcript.iter().filter(|t| is_invoice(t)).map(|t| t.at.clone()).min();
        for t in &mut s.transcript {
            if is_invoice(t)
                && let Some(f) = &first
            {
                t.at = f.clone();
            }
        }
        s.transcript.sort_by(|a, b| (a.at.get(..10), &a.text).cmp(&(b.at.get(..10), &b.text)));
        for (i, t) in s.transcript.iter_mut().enumerate() {
            t.n = i + 1;
        }
    }
    let differ = written::changed(ID, &scenarios);
    assert!(
        differ.is_empty(),
        "The messages changed: {}. Run again with CHAUSAR_BLESS=1, read what changed, and commit it.",
        differ.join(", ")
    );
}

// Each of these takes one protection out, and the check must then fail.

#[tokio::test(flavor = "multi_thread")]
async fn a_listing_that_needs_a_registration_is_held_back() {
    fails_without(
        "workflows/make-site.json",
        "registration_required: !!x.needs_rera",
        "registration_required: false",
        1,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_site_unchanged_since_its_handover_is_not_handed_over_again() {
    fails_without("workflows/hand-over.json", "\"to\": \"unchanged\",", "\"to\": \"build\",", 1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_broker_who_wants_banned_words_is_never_proposed_to() {
    fails_without(
        "sales.yaml",
        "{id: banned-claims, when: \"fields.wants_banned_claims\"",
        "{id: banned-claims, when: \"false\"",
        1,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn no_site_is_started_without_the_brokers_registration() {
    fails_without("objects.yaml", "guard: \"not empty(fields.agent_rera) and ", "guard: \"", 1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_room_sheet_with_a_way_to_nowhere_is_refused() {
    fails_without("workflows/take-walkthrough.json", "if (!ids.includes((to || '').trim())", "if (false", 1)
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_same_walkthrough_twice_does_not_double_its_rooms() {
    fails_without("workflows/take-walkthrough.json", "\"to\": \"change\",", "\"to\": \"add\",", 1).await;
}
