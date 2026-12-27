//! The reference playbook passes and its scenarios pass, and every message its scenarios send is
//! kept in docs/verification/playbooks/overdue-payment-follow-up/, in order, for people to read.
//! A change to any word fails this test until the correspondence is written again with
//! `CHAUSAR_BLESS=1` and read. The rules themselves are tested on tidy-books in tests/rules.rs.

mod written;

use chausar_market::check::{self, CheckReport, Verdict};
use chausar_market::{Market, Modules, load};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use written::written;

fn modules() -> Vec<Box<dyn chausar_kernel::Module>> {
    let mut all: Vec<Box<dyn chausar_kernel::Module>> =
        chausar_engine::modules().into_iter().filter(|m| m.name() != "market").collect();
    all.push(Box::new(Market::new(modules)));
    all
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn reference() -> BTreeMap<String, String> {
    load::read_dir(&root().join("playbooks/overdue-payment-follow-up")).expect("reference playbook")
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
async fn reference_playbook_has_no_errors_and_its_scenarios_pass() {
    let r = run(&reference()).await;
    let shown: Vec<String> = r
        .problems
        .iter()
        .map(|p| format!("{:?} {} {} {}: {}", p.level, p.code, p.file, p.path, p.message))
        .collect();
    assert_eq!((r.errors, r.warnings, r.blocked), (0, 0, 0), "{}", shown.join("\n"));
    assert_eq!(r.verdict, Verdict::Pass);
    assert!(r.scenarios.len() >= 3);
    for s in &r.scenarios {
        assert_eq!(s.failed, 0, "{} failed", s.id);
        assert!(s.passed >= 5, "{} asserts too little", s.id);
    }
    // The ending letter promises to be exact: the reminders it says were removed are the ones
    // that really went to the client's customers, and our letters to the client are named apart.
    let story = r.scenarios.iter().find(|s| s.id == "the-story").expect("the story");
    let end = story
        .transcript
        .iter()
        .find(|t| t.subject.as_deref() == Some("Your follow-up has ended"))
        .expect("the ending letter");
    let before = story.transcript.iter().filter(|t| t.n < end.n);
    let to_customers =
        before.clone().filter(|t| t.about.as_deref().is_some_and(|a| a.starts_with("od_invoice "))).count();
    let said = |pattern: &str| -> Option<usize> {
        let re = regex::Regex::new(pattern).expect("pattern");
        re.captures(&end.text).and_then(|c| c[1].parse().ok())
    };
    assert_eq!(said(r"The (\d+) reminders we sent to your customers"), Some(to_customers), "{}", end.text);
    assert!(said(r"(\d+) of our own letters to you").is_some_and(|n| n > 0), "{}", end.text);
    // The correspondence, kept for people to read.
    let dir = root().join("docs/verification/playbooks/overdue-payment-follow-up");
    let bless = std::env::var("CHAUSAR_BLESS").is_ok();
    let mut differ = vec![];
    for s in &r.scenarios {
        let path = dir.join(format!("{}.md", s.id));
        let now = written(s);
        if bless {
            std::fs::create_dir_all(&dir).expect("verification folder");
            std::fs::write(&path, &now).expect("write the correspondence");
        } else if std::fs::read_to_string(&path).ok().as_deref() != Some(now.as_str()) {
            differ.push(path.display().to_string());
        }
    }
    assert!(
        differ.is_empty(),
        "The messages changed: {}. Run again with CHAUSAR_BLESS=1, read what changed, and commit it.",
        differ.join(", ")
    );
}

/// What the author could not confirm reaches the owner before agreeing, and never a customer.
#[tokio::test(flavor = "multi_thread")]
async fn unconfirmed_law_is_shown_to_the_owner_and_kept_out_of_messages() {
    let files = reference();
    let k = chausar_kernel::testkit::kernel(modules()).await;
    let c = chausar_kernel::testkit::owner(&k);
    let p = c.call("playbooks.preview", serde_json::json!({"files": files, "answers": {}})).await.unwrap();
    k.shutdown().await;
    let shown = p["check_before_relying"].to_string();
    for point in ["37(2)(g)", "15 October 2025"] {
        assert!(shown.contains(point), "{point} is not shown to the owner: {shown}");
        for (path, text) in
            files.iter().filter(|(f, _)| f.starts_with("messages/") || f.starts_with("samples/"))
        {
            assert!(!text.contains(point), "{path} tells a customer {point}");
        }
    }
}
