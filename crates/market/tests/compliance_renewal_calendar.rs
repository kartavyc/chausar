//! The renewal and filing calendar passes, and every protection in it is held by a test that fails when the protection is
//! taken out: the playbook is changed in one place and the check must then fail. Its
//! correspondence is kept in docs/verification/playbooks/compliance-renewal-calendar/.

mod written;

use chausar_market::check::{self, CheckReport, Verdict};
use chausar_market::{Market, Modules, load};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

const ID: &str = "compliance-renewal-calendar";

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

#[tokio::test(flavor = "multi_thread")]
async fn the_story_and_the_other_scenarios_hold() {
    let r = run(&playbook()).await;
    assert_eq!((r.errors, r.warnings, r.blocked), (0, 0, 0), "{}", shown(&r));
    assert_eq!(r.verdict, Verdict::Pass);
    for s in &r.scenarios {
        assert_eq!(s.failed, 0, "{} failed", s.id);
    }
    for id in [
        "the-story",
        "a-date-moves",
        "a-register-of-120-items",
        "five-on-one-day",
        "accountants-and-words",
        "asks-us-to-file",
        "missing-or-wrong",
        "same-list-twice",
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

/// Several edits at once, for a protection kept in two places.
async fn fails_without_all(edits: &[(&str, &str, &str)]) {
    let mut f = playbook();
    for (file, from, to) in edits {
        let t = f.get_mut(*file).unwrap_or_else(|| panic!("{file} is not in the playbook"));
        assert!(t.contains(from), "{from:?} is not in {file}; the test needs updating");
        *t = t.replacen(from, to, 1);
    }
    let r = run(&f).await;
    let broke = r.verdict != Verdict::Pass || r.scenarios.iter().any(|s| s.failed > 0) || r.errors > 0;
    assert!(
        broke,
        "Taking the protection out ({}) changed nothing the check notices.",
        edits.iter().map(|e| e.0).collect::<Vec<_>>().join(", ")
    );
}

// Each of these takes one protection out; the check must then fail.
#[tokio::test(flavor = "multi_thread")]
async fn only_while_open() {
    fails_without_all(&[(
        "workflows/reminder-run.json",
        r#"         {
          "id": "{{ item.id }}",
          "field": "state",
          "is": "checked",
          "words": "The item is still open, with no acknowledgement recorded"
         },
"#,
        r#""#,
    )])
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn only_while_date() {
    fails_without_all(&[(
        "workflows/reminder-run.json",
        r#"         },
         {
          "id": "{{ item.id }}",
          "field": "due_on",
          "is": "{{ item.fields.due_on }}",
          "words": "Its date has not been moved"
         }"#,
        r#"         }"#,
    )])
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn read_recently() {
    fails_without_all(&[(
        "delivery.yaml",
        r#"and days_since(fields.read_on) <= params.recheck_days and (("#,
        r#"and (("#,
    )])
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn only_checked() {
    fails_without_all(&[
        ("delivery.yaml", r#"rule: "state == 'checked' and not empty(fields.read_on) and days_since(fields.read_on) <= params.recheck_days and (("#, r#"rule: "not empty(fields.read_on) and days_since(fields.read_on) <= params.recheck_days and (("#),
        ("workflows/reminder-run.json", r#""field": "state",
        "op": "eq",
        "value": "checked""#, r#""field": "id",
        "op": "ne",
        "value": "none""#),
    ])
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn evidence_ack() {
    fails_without_all(&[(
        "workflows/record-done.json",
        r#"{
       "value": "{{ trigger.ack_reference }}",
       "op": "not_empty"
      }"#,
        r#"{
       "value": "x",
       "op": "eq",
       "to": "x"
      }"#,
    )])
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn evidence_day() {
    fails_without_all(&[(
        "workflows/record-done.json",
        r#"{
       "value": "{{ trigger.done_on }}",
       "op": "not_empty"
      }"#,
        r#"{
       "value": "x",
       "op": "eq",
       "to": "x"
      }"#,
    )])
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn missed_date_letters() {
    fails_without_all(&[(
        "workflows/reminder-run.json",
        r#"{
       "value": "{{ nodes.late.output.pass }}",
       "op": "is_true"
      }"#,
        r#"{
       "value": "x",
       "op": "eq",
       "to": "x"
      }"#,
    )])
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn unchecked_list() {
    fails_without_all(&[(
        "messages/month-view.md",
        r#"Not yet checked, so we send no reminder on them"#,
        r#"Other items"#,
    )])
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn pdf_not_draft() {
    fails_without_all(&[(
        "workflows/monthly-billing.json",
        r#"{
       "value": "{{ nodes.pdf.output.draft }}",
       "op": "is_false"
      }"#,
        r#"{
       "value": "x",
       "op": "eq",
       "to": "x"
      }"#,
    )])
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn pdf_missing() {
    fails_without_all(&[(
        "workflows/monthly-billing.json",
        r#"{
       "value": "{{ nodes.pdf.output.missing }}",
       "op": "empty"
      }"#,
        r#"{
       "value": "x",
       "op": "eq",
       "to": "x"
      }"#,
    )])
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn wants_filing() {
    fails_without_all(&[("sales.yaml", r#"when: "fields.wants_us_to_file""#, r#"when: "false""#)]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn register_agreed() {
    fails_without_all(&[(
        "workflows/start-client.json",
        r#"{
       "value": "{{ nodes.client.output.fields.register_agreed }}",
       "op": "is_true"
      }"#,
        r#"{
       "value": "x",
       "op": "eq",
       "to": "x"
      }"#,
    )])
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn verify_source() {
    fails_without_all(&[(
        "workflows/verify-item.json",
        r#"{
       "value": "{{ trigger.source_url }}",
       "op": "not_empty"
      }"#,
        r#"{
       "value": "x",
       "op": "eq",
       "to": "x"
      }"#,
    )])
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn verify_read() {
    fails_without_all(&[(
        "workflows/verify-item.json",
        r#"{
       "value": "{{ trigger.read_on }}",
       "op": "not_empty"
      }"#,
        r#"{
       "value": "x",
       "op": "eq",
       "to": "x"
      }"#,
    )])
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn verify_due() {
    fails_without_all(&[(
        "workflows/verify-item.json",
        r#"{
       "value": "{{ trigger.due_on }}",
       "op": "not_empty"
      }"#,
        r#"{
       "value": "x",
       "op": "eq",
       "to": "x"
      }"#,
    )])
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn skipped_mark() {
    fails_without_all(&[(
        "workflows/reminder-run.json",
        r#""reminders_sent": "{{ nodes.cross.output.result.crossed }}""#,
        r#""reminders_sent": 1"#,
    )])
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn extension_notification() {
    fails_without_all(&[(
        "workflows/record-extension.json",
        r#"{
       "value": "{{ trigger.notification }}",
       "op": "not_empty"
      }"#,
        r#"{
       "value": "x",
       "op": "eq",
       "to": "x"
      }"#,
    )])
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn next_from_rule() {
    fails_without_all(&[(
        "workflows/record-done.json",
        r#"String(f.rule_due_on).slice(0, 10)"#,
        r#"String(f.due_on).slice(0, 10)"#,
    )])
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn ca_allowed() {
    fails_without_all(&[(
        "workflows/reminder-run.json",
        r#"{
       "value": "{{ nodes.client.output.fields.ca_may_be_written }}",
       "op": "is_true"
      }"#,
        r#"{
       "value": "x",
       "op": "eq",
       "to": "x"
      }"#,
    )])
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn ca_none() {
    fails_without_all(&[(
        "workflows/reminder-run.json",
        r#"{
       "value": "{{ nodes.client.output.fields.ca_email }}",
       "op": "ne",
       "to": "none"
      }"#,
        r#"{
       "value": "x",
       "op": "eq",
       "to": "x"
      }"#,
    )])
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn advice_words() {
    fails_without_all(&[
        ("delivery.yaml", r#"rule: "not any_of(text, ['guarantee', 'we will file', 'you will avoid', 'you should claim', 'tax advice', 'legal advice', 'no penalty'])""#, r#"rule: "true""#),
    ])
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reminder_must_name_its_item() {
    fails_without_all(&[
        (
            "messages/reminder-30.md",
            r#"subject: "{{ fields.what }}: due"#,
            r#"subject: "{{ fields.authority }}: due"#,
        ),
        (
            "messages/reminder-30.md",
            r#"{{ fields.what }} ({{ fields.authority }}) is due"#,
            r#"Your item is due"#,
        ),
    ])
    .await;
}
