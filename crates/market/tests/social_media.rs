//! The social media playbook passes with no connected account, its month is planned, said yes to,
//! posted by hand, reported and invoiced in its story, and each protection in it is held by a test
//! that fails when the protection is taken out. Its correspondence is kept in
//! docs/verification/playbooks/social-media-management-for-local-businesses/.

mod written;

use chausar_market::check::{self, CheckReport, Verdict};
use chausar_market::{Market, Modules, load};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

const ID: &str = "social-media-management-for-local-businesses";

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

/// Runs the check on the files.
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

async fn fails_without(file: &str, from: &str, to: &str, times: usize) {
    let r = run(&without(file, from, to, times)).await;
    let broke = r.verdict != Verdict::Pass || r.scenarios.iter().any(|s| s.failed > 0) || r.errors > 0;
    assert!(broke, "Taking {from:?} out of {file} changed nothing the check notices.");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_story_runs_with_no_account_and_its_letters_are_kept() {
    let r = run(&playbook()).await;
    assert_eq!((r.errors, r.warnings, r.blocked), (0, 0, 0), "{}", shown(&r));
    assert_eq!(r.verdict, Verdict::Pass);
    for s in &r.scenarios {
        assert_eq!(s.failed, 0, "{} failed", s.id);
    }
    for id in ["the-story", "missing-information", "same-pictures-twice"] {
        assert!(r.scenarios.iter().any(|s| s.id == id), "{id} did not run");
    }
    let story = r.scenarios.iter().find(|s| s.id == "the-story").expect("story");
    let report = story
        .transcript
        .iter()
        .find(|t| t.subject.as_deref().is_some_and(|s| s.contains("what went out")))
        .expect("the month report");
    assert!(report.text.contains("Went out: 5"), "{}", report.text);
    assert!(report.text.contains("2,220"), "{}", report.text);
    let differ = written::changed(ID, &r.scenarios);
    assert!(
        differ.is_empty(),
        "The messages changed: {}. Run again with CHAUSAR_BLESS=1, read what changed, and commit it.",
        differ.join(", ")
    );
}

// Each of these takes one protection out, and the check must then fail.

#[tokio::test(flavor = "multi_thread")]
async fn a_post_cannot_be_written_with_another_shops_picture() {
    fails_without("objects.yaml", "event: write, to: drafted, guard: \"not empty(fields.picture) and picture.state == 'usable' and picture.shop == fields.shop and shop.state == 'active'\"", "event: write, to: drafted, guard: \"true\"", 1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_post_without_its_own_picture_is_not_ready() {
    fails_without("delivery.yaml", "rule: \"not empty(fields.picture) and picture.state == 'usable' and picture.shop == fields.shop and shop.state == 'active'\"", "rule: \"true\"", 1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_picture_of_another_shop_is_noticed() {
    fails_without(
        "delivery.yaml",
        "rule: \"empty(fields.picture) or picture.shop == fields.shop\"",
        "rule: \"true\"",
        1,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_clinics_post_needs_its_licensed_reader() {
    fails_without(
        "delivery.yaml",
        "rule: \"not shop.regulated or fields.professional_ok\"",
        "rule: \"true\"",
        1,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_yes_covers_only_the_words_that_were_shown() {
    fails_without("objects.yaml", "event: yes, to: shop_said_yes, guard: \"hours_until(fields.publish_on) > 0 and fields.text == fields.shown_text", "event: yes, to: shop_said_yes, guard: \"true or fields.text == fields.shown_text", 1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_picture_nobody_agreed_to_is_set_aside() {
    fails_without(
        "objects.yaml",
        "event: accept, to: usable, guard: \"fields.people_agreed\"",
        "event: accept, to: usable, guard: \"true\"",
        1,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_yes_that_no_longer_stands_is_taken_back() {
    fails_without(
        "delivery.yaml",
        "rule: \"state == 'shop_said_yes' and fields.text == fields.shown_text and",
        "rule: \"state == 'shop_said_yes' and ",
        1,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_changed_offer_sends_the_post_back_to_be_written() {
    fails_without("delivery.yaml", "rule: \"not fields.mentions_offer or fields.offer_ref == shop.offer_now\"\n    severity: block\n    fail: The shop changed", "rule: \"true\"\n    severity: block\n    fail: The shop changed", 1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn words_that_promise_a_result_are_held() {
    fails_without("delivery.yaml", "not any_of(lower(coalesce(fields.text, '')), ['guarantee', '100%', ' cure', 'miracle', 'risk-free', 'best in'])", "true", 1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_invoice_with_posts_we_missed_is_not_issued_unasked() {
    fails_without(
        "workflows/monthly-billing.json",
        "\"value\": \"not_posted_by_us\"",
        "\"value\": \"never\"",
        1,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_calendar_pasted_twice_plans_each_post_once() {
    fails_without(
        "workflows/plan-month.json",
        "\"value\": \"{{ nodes.twin.output.rows | length }}\",\n       \"op\": \"gt\",\n       \"to\": 1",
        "\"value\": \"{{ nodes.twin.output.rows | length }}\",\n       \"op\": \"gt\",\n       \"to\": 100",
        1,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn pictures_sent_twice_are_recorded_once() {
    fails_without(
        "workflows/import-pictures.json",
        "\"value\": \"{{ nodes.same.output.rows | length }}\",\n       \"op\": \"gt\",\n       \"to\": 1",
        "\"value\": \"{{ nodes.same.output.rows | length }}\",\n       \"op\": \"gt\",\n       \"to\": 100",
        1,
    )
    .await;
}
