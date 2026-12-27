//! The seller settlement playbook passes, comes to the figures worked out outside it for a month
//! of 640 orders, and every protection in it is held by a test that fails when the protection is
//! taken out: the playbook is changed in one place and the check must then fail. Its
//! correspondence is kept in docs/verification/playbooks/seller-settlement-reconciliation-and-margins/.

mod written;

use chausar_market::check::{self, CheckReport, Verdict};
use chausar_market::{Market, Modules, load};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

const ID: &str = "seller-settlement-reconciliation-and-margins";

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
async fn fails_without(file: &str, from: &str, to: &str, times: usize) {
    let r = run(&without(file, from, to, times)).await;
    let broke = r.verdict != Verdict::Pass || r.scenarios.iter().any(|s| s.failed > 0) || r.errors > 0;
    assert!(broke, "Taking {from:?} out of {file} changed nothing the check notices.");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_story_and_a_month_of_640_orders_hold() {
    let r = run(&playbook()).await;
    assert_eq!((r.errors, r.warnings, r.blocked), (0, 0, 0), "{}", shown(&r));
    assert_eq!(r.verdict, Verdict::Pass);
    for s in &r.scenarios {
        assert_eq!(s.failed, 0, "{} failed", s.id);
    }
    for id in [
        "the-story",
        "a-month-of-640-orders",
        "files-missing-or-wrong",
        "same-file-twice",
        "asks-for-figures-to-change",
    ] {
        assert!(r.scenarios.iter().any(|s| s.id == id), "{id} did not run");
    }
    let differ = written::changed(ID, &r.scenarios);
    assert!(
        differ.is_empty(),
        "The messages changed: {}. Run again with CHAUSAR_BLESS=1, read what changed, and commit it.",
        differ.join(", ")
    );
}

// Each of these takes one protection out. The seller's own order that was never paid is listed.
#[tokio::test(flavor = "multi_thread")]
async fn an_order_never_paid_is_listed() {
    fails_without(
        "workflows/close-month.json",
        "add('unpaid_order', 'Not paid: '",
        "(() => 0)('unpaid_order', 'Not paid: '",
        1,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_fee_above_the_fee_card_is_listed() {
    fails_without(
        "workflows/close-month.json",
        "const d = charged - card; if (d > tol)",
        "const d = charged - card; if (d > tol + 1e12)",
        1,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_month_with_a_file_missing_is_never_complete() {
    fails_without(
        "delivery.yaml",
        "rule: \"fields.has_settlement and fields.has_orders and fields.has_bank\"",
        "rule: \"true\"",
        1,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_report_always_says_what_no_finding_explains() {
    fails_without(
        "messages/month-report.md",
        "  - Not explained by any finding: {{ money(fields.bridge_not_explained) }}",
        "",
        1,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_percentage_that_cannot_be_read_with_certainty_is_never_accepted() {
    fails_without(
        "workflows/take-file.json",
        "bps === null || bps > 10000 || (m && Number(m[1]) === 0 && m[2] && !m[3])",
        "false",
        1,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_invoice_is_attached_only_when_its_pdf_is_finished() {
    fails_without(
        "workflows/monthly-billing.json",
        "\"value\": \"{{ nodes.pdf.output.draft }}\"",
        "\"value\": \"{{ nodes.pdf.output.format }}\"",
        1,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_list_cut_short_in_the_report_says_what_it_leaves_out() {
    fails_without("messages/month-report.md", "{{#if more.claims_count > 0}}", "{{#if false}}", 2).await;
}
