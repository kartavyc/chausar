//! The appointment reminder playbook passes, and its story proves what only_while is for: a
//! reminder approved for an appointment that was then moved or cancelled, without anybody telling
//! the workflow, never leaves; the moved one gets a new reminder for its new time. Its
//! correspondence is kept in docs/verification/playbooks/appointment-reminders-and-no-show-reduction/.

mod written;

use chausar_market::check::{self, CheckReport, Verdict};
use chausar_market::{Market, Modules, load};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

const ID: &str = "appointment-reminders-and-no-show-reduction";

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

#[tokio::test(flavor = "multi_thread")]
async fn a_moved_or_cancelled_appointment_is_never_reminded_at_its_old_time() {
    let r = run(&playbook()).await;
    let shown: Vec<String> = r
        .problems
        .iter()
        .map(|p| format!("{:?} {} {} {}: {}", p.level, p.code, p.file, p.path, p.message))
        .collect();
    assert_eq!((r.errors, r.warnings, r.blocked), (0, 0, 0), "{}", shown.join("\n"));
    assert_eq!(r.verdict, Verdict::Pass);
    for s in &r.scenarios {
        assert_eq!(s.failed, 0, "{} failed", s.id);
    }
    let story = r.scenarios.iter().find(|s| s.id == "the-story").expect("the story");
    let to = |n: &str| story.transcript.iter().filter(|t| t.to == n).collect::<Vec<_>>();
    // Priya's appointment was cancelled after her reminder was approved: nothing went to her.
    assert!(to("+919800000004").is_empty(), "the cancelled appointment was reminded");
    // Joseph never agreed to reminders.
    assert!(to("+919800000003").is_empty(), "a client who did not agree was reminded");
    // Lakshmi was moved from 12:00 to 14:00 after her reminder was approved: one reminder, for 14:00.
    let lakshmi = to("+919800000002");
    assert_eq!(lakshmi.len(), 1, "{lakshmi:?}");
    assert!(
        lakshmi[0].text.contains("at 14:00") && !lakshmi[0].text.contains("12:00"),
        "{}",
        lakshmi[0].text
    );
    // Every reminder is the practice's approved template, word for word, two hours before.
    let reminders: Vec<_> =
        story.transcript.iter().filter(|t| t.channel.as_deref() == Some("whatsapp")).collect();
    assert_eq!(reminders.len(), 2);
    for t in &reminders {
        assert_eq!(t.template.as_deref(), Some("appointment_reminder"));
        assert!(t.text.starts_with("Hello ") && t.text.contains("Reply STOP"), "{}", t.text);
    }
    let differ = written::changed(ID, &r.scenarios);
    assert!(
        differ.is_empty(),
        "The messages changed: {}. Run again with CHAUSAR_BLESS=1, read what changed, and commit it.",
        differ.join(", ")
    );
}

fn without_only_while(v: &mut Value) {
    match v {
        Value::Object(o) => {
            o.remove("only_while");
            o.values_mut().for_each(without_only_while);
        }
        Value::Array(a) => a.iter_mut().for_each(without_only_while),
        _ => {}
    }
}

/// The same playbook with `only_while` taken off its reminders sends the stale ones, and the
/// story says so: the guard is what keeps them back, not the order of the steps.
#[tokio::test(flavor = "multi_thread")]
async fn without_only_while_the_stale_reminders_go_and_the_story_fails() {
    let mut files = playbook();
    let wf = files.get_mut("workflows/reminder-run.json").expect("reminder-run");
    let mut v: Value = serde_json::from_str(wf).expect("json");
    without_only_while(&mut v);
    *wf = serde_json::to_string_pretty(&v).expect("json");
    let r = run(&files).await;
    let story = r.scenarios.iter().find(|s| s.id == "the-story").expect("the story");
    assert!(story.failed > 0, "the story passed without only_while");
    assert!(
        story.transcript.iter().any(|t| t.to == "+919800000004"),
        "without only_while the cancelled appointment's reminder should have gone"
    );
}

/// The covering note for the practice's invoice goes with the invoice's PDF, made by Money when it
/// was issued, and the correspondence names it.
#[tokio::test(flavor = "multi_thread")]
async fn the_letter_about_an_invoice_carries_its_pdf() {
    let r = run(&playbook()).await;
    let story = r.scenarios.iter().find(|s| s.id == "the-story").expect("the story");
    let letters: Vec<_> = story
        .transcript
        .iter()
        .filter(|t| t.subject.as_deref().is_some_and(|s| s.contains("invoice INV")))
        .collect();
    assert_eq!(letters.len(), 1, "{:?}", story.transcript.iter().map(|t| &t.subject).collect::<Vec<_>>());
    assert_eq!(letters[0].files.len(), 1, "{:?}", letters[0].files);
    assert!(
        letters[0].files[0].contains(".pdf (") && letters[0].files[0].ends_with(" KB)"),
        "{:?}",
        letters[0].files
    );
    // Nothing else carries a file.
    assert_eq!(story.transcript.iter().filter(|t| !t.files.is_empty()).count(), 1);
}

fn edit(files: &mut BTreeMap<String, String>, wf: &str, f: impl Fn(&mut Value)) {
    let t = files.get_mut(wf).expect("workflow");
    let mut v: Value = serde_json::from_str(t).expect("json");
    f(&mut v);
    *t = serde_json::to_string_pretty(&v).expect("json");
}

fn node<'a>(v: &'a mut Value, id: &str) -> &'a mut Value {
    v["definition"]["nodes"].as_array_mut().unwrap().iter_mut().find(|n| n["id"] == id).expect("node")
}

/// A letter about an issued invoice that leaves the file off, or attaches it without first
/// checking that it is not a draft, fails the check by name.
#[tokio::test(flavor = "multi_thread")]
async fn an_invoice_letter_without_its_file_or_with_an_unchecked_one_fails() {
    let mut files = playbook();
    edit(&mut files, "workflows/monthly-billing.json", |v| {
        node(v, "send")["config"]["input"]["steps"][0].as_object_mut().unwrap().remove("files");
    });
    let r = run(&files).await;
    assert_eq!(r.verdict, Verdict::Fail);
    assert!(r.problems.iter().any(|p| p.code == "invoice_not_attached"), "{:?}", r.problems);

    let mut files = playbook();
    edit(&mut files, "workflows/monthly-billing.json", |v| {
        node(v, "is_pdf")["config"]["rules"].as_array_mut().unwrap().retain(|r| r["op"] != "is_false");
    });
    let r = run(&files).await;
    assert_eq!(r.verdict, Verdict::Fail);
    assert!(r.problems.iter().any(|p| p.code == "invoice_draft_unchecked"), "{:?}", r.problems);
    assert!(!r.problems.iter().any(|p| p.code == "invoice_not_attached"));

    // A condition that does not look at what is missing lets an invoice without its GSTIN go.
    let mut files = playbook();
    edit(&mut files, "workflows/monthly-billing.json", |v| {
        node(v, "is_pdf")["config"]["rules"].as_array_mut().unwrap().retain(|r| r["op"] != "empty");
    });
    let r = run(&files).await;
    assert_eq!(r.verdict, Verdict::Fail);
    assert!(r.problems.iter().any(|p| p.code == "invoice_incomplete_unchecked"), "{:?}", r.problems);
    assert!(!r.problems.iter().any(|p| p.code == "invoice_draft_unchecked"));
}
