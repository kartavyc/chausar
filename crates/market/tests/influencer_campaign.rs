//! The influencer campaign playbook passes, its correspondence is kept in
//! docs/verification/playbooks/influencer-campaign-management/, and the letter about its invoice
//! is held by a test that fails when the protection is taken out.

mod written;

use chausar_market::check::{self, CheckReport, Verdict};
use chausar_market::{Market, Modules, load};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

const ID: &str = "influencer-campaign-management";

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

async fn run(files: &BTreeMap<String, String>) -> CheckReport {
    let m: Modules = Arc::new(modules);
    let (k, home) = chausar_market::scratch_engine(&m).await;
    let r = check::check(&k, files, &[]).await;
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
#[allow(dead_code)]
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

/// The check no longer passes: an error, or a scenario that fails.
#[allow(dead_code)]
async fn fails_without(file: &str, from: &str, to: &str, times: usize) {
    let r = run(&without(file, from, to, times)).await;
    let broke = r.verdict != Verdict::Pass || r.scenarios.iter().any(|s| s.failed > 0) || r.errors > 0;
    assert!(broke, "Taking {from:?} out of {file} changed nothing the check notices.");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_playbook_passes_and_its_correspondence_is_kept() {
    let r = run(&playbook()).await;
    assert_eq!((r.errors, r.warnings, r.blocked), (0, 0, 0), "{}", shown(&r));
    assert_eq!(r.verdict, Verdict::Pass);
    for s in &r.scenarios {
        assert_eq!(s.failed, 0, "{} failed", s.id);
    }
    let differ = written::changed(ID, &r.scenarios);
    assert!(
        differ.is_empty(),
        "The messages changed: {}. Run again with CHAUSAR_BLESS=1, read what changed, and commit it.",
        differ.join(", ")
    );
}

/// An invoice that lacks something an Indian tax invoice must carry is never sent: the letter's
/// condition must look at what is missing.
#[tokio::test(flavor = "multi_thread")]
async fn a_letter_about_an_incomplete_invoice_is_not_allowed() {
    let mut files = playbook();
    let t = files.get_mut("workflows/campaign-billing.json").unwrap();
    let from =
        "      {\n       \"value\": \"{{ nodes.pdf.output.missing }}\",\n       \"op\": \"empty\"\n      }";
    assert_eq!(t.matches(from).count(), 1, "the condition changed; the test needs updating");
    *t = t.replace(
        from,
        "      {\n       \"value\": \"{{ nodes.pdf.output.draft }}\",\n       \"op\": \"is_false\"\n      }",
    );
    let r = run(&files).await;
    assert!(r.problems.iter().any(|p| p.code == "invoice_incomplete_unchecked"), "{}", shown(&r));
}

/// A creator's own fee is named to the brand only when that creator agreed to it: with the rule taken out
/// the request names the other creator's fee too, and the scenario that holds the exact words fails.
#[tokio::test(flavor = "multi_thread")]
async fn a_creators_private_fee_is_not_named_to_the_brand() {
    fails_without("workflows/ask-advance.json", "f.brand_sees === 'posts_results_and_fee'", "true", 1).await;
}

/// The request for the advance is never prepared when the amount it would give is one creator's fee that
/// they did not agree to show: with that way out taken away the request goes.
#[tokio::test(flavor = "multi_thread")]
async fn one_private_creator_is_not_asked_for_alone() {
    fails_without(
        "workflows/ask-advance.json",
        "const alone = rows.length === 1 && shared.length === 0;",
        "const alone = false;",
        1,
    )
    .await;
}
