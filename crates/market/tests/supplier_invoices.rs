//! The supplier invoice playbook passes, comes to the figures worked out outside it (from the files
//! themselves) for a month of 430 supplier invoices, and every protection in it is held by a test
//! that fails when the protection is taken out: the playbook is changed in one place and the check
//! must then fail. Its correspondence is kept in
//! docs/verification/playbooks/supplier-invoice-capture-and-exceptions/.

mod written;

use chausar_market::check::{self, CheckReport, Verdict};
use chausar_market::{Market, Modules, load};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

const ID: &str = "supplier-invoice-capture-and-exceptions";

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
async fn the_story_and_a_month_of_430_invoices_hold() {
    let r = run(&playbook()).await;
    assert_eq!((r.errors, r.warnings, r.blocked), (0, 0, 0), "{}", shown(&r));
    assert_eq!(r.verdict, Verdict::Pass);
    for s in &r.scenarios {
        assert_eq!(s.failed, 0, "{} failed", s.id);
    }
    for id in ["the-story", "busy-month", "files-missing", "lines-missing", "same-file-twice", "wrong-files"]
    {
        assert!(r.scenarios.iter().any(|s| s.id == id), "{id} did not run");
    }
    let differ = written::changed(ID, &r.scenarios);
    assert!(
        differ.is_empty(),
        "The messages changed: {}. Run again with CHAUSAR_BLESS=1, read what changed, and commit it.",
        differ.join(", ")
    );
}

// Each of these takes one protection out.
#[tokio::test(flavor = "multi_thread")]
async fn a_month_with_a_file_missing_is_never_complete() {
    fails_without("delivery.yaml", "rule: \"fields.has_register and fields.has_2b and (fields.has_payables or not fields.needs_payables)\"", "rule: \"true\"", 1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_line_keyed_twice_is_listed() {
    fails_without(
        "workflows/close-month.json",
        "const first = g.lines.find((y) => sig(y) === sig(x));",
        "const first = null;",
        1,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_invoice_the_supplier_has_not_filed_is_listed() {
    fails_without("workflows/close-month.json", "notInCount++; gapNotIn += g.tax;", "continue;", 1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_gstin_whose_check_character_is_wrong_is_listed() {
    fails_without(
        "workflows/close-month.json",
        "return CH[(36 - (sum % 36)) % 36] === g[14];",
        "return true;",
        1,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_report_always_says_what_no_item_explains() {
    fails_without(
        "workflows/close-month.json",
        "r.gap.push('Not explained by any item: ' + side(notExplained, true));",
        "",
        1,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_gstr2b_of_another_business_is_never_used() {
    fails_without(
        "workflows/take-file.json",
        "other: found.length > 0 && !found.includes(own)",
        "other: false",
        1,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_client_is_asked_again_only_after_a_week() {
    fails_without(
        "delivery.yaml",
        "days_since(fields.last_chased_on) >= 7",
        "days_since(fields.last_chased_on) >= 0",
        1,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_report_waits_for_the_owner() {
    fails_without("messages/month-report.md", "approval: always", "approval: never", 1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_invoice_already_booked_in_an_earlier_month_is_listed() {
    fails_without("workflows/close-month.json", "if (!label || label >= month) continue;", "continue;", 1)
        .await;
}
