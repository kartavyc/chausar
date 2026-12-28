//! The job search playbook passes with no connected account: one person is found, agrees, is asked,
//! is shown jobs, gets papers, writes to an employer, has an interview planned, gets the weekly
//! report, complains, pays and is erased in its story. Each protection in it is held by a test that
//! fails when the protection is taken out, and nothing in it states a term the owner has not decided.
//! Its correspondence is kept in docs/verification/playbooks/job-search-service/.

mod job_search_employer;
mod job_search_final_notice;
mod job_search_manual;
mod job_search_papers;
mod written;

use chausar_market::check::{self, CheckReport, Verdict};
use chausar_market::format::Playbook;
use chausar_market::report::Report;
use chausar_market::{Market, Modules, load, runtime};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

const ID: &str = "job-search-service";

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
    let mut all: Vec<String> = r
        .problems
        .iter()
        .map(|p| format!("{:?} {} {} {}: {}", p.level, p.code, p.file, p.path, p.message))
        .collect();
    all.sort();
    all.join("\n")
}

#[tokio::test(flavor = "multi_thread")]
async fn desk_mail_requires_the_current_confirmed_service_address() {
    let mut files = playbook();
    files.insert(
        "tests/service-email.yaml".into(),
        include_str!("fixtures/job-search-service-email.yaml").into(),
    );
    let r = run(&files).await;
    let result =
        r.scenarios.iter().find(|s| s.id == "service-email").unwrap_or_else(|| panic!("{}", shown(&r)));
    assert_eq!((result.failed, result.blocked), (0, 0), "{}", shown(&r));
    assert!(result.transcript.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn desk_enrollment_uses_the_confirmed_address_for_the_invitation_and_opt_in() {
    let mut files = playbook();
    let cases = [
        ("two-addresses", "Leena Das", "+447700900128", "leena@signup.example", "leena@private.example"),
        (
            "connected-signup",
            "Isha Bose",
            "+447700900129",
            "con_connected_signup@sandbox.invalid",
            "isha@private.example",
        ),
    ];
    for (id, name, phone, signup, service) in cases {
        files.insert(
            format!("tests/{id}.yaml"),
            include_str!("fixtures/job-search-two-addresses.yaml")
                .replace("SCENARIO_ID", id)
                .replace("Leena Das", name)
                .replace("+447700900128", phone)
                .replace("SANDBOX_MAILBOX", &format!("con_{}", id.replace('-', "_")))
                .replace("SIGNUP_ADDRESS", signup)
                .replace("leena@private.example", service),
        );
    }
    let r = run(&files).await;
    assert_eq!(r.verdict, Verdict::Pass, "{}", shown(&r));
    for (id, _, _, _, service) in cases {
        let scenario = r.scenarios.iter().find(|scenario| scenario.id == id).unwrap();
        assert_eq!((scenario.failed, scenario.blocked), (0, 0), "{}", shown(&r));
        assert_eq!(scenario.transcript.len(), 2);
        assert!(scenario.transcript.iter().all(|mail| mail.to == service));
    }
}

/// Takes one protection out: `from` must be there exactly once.
async fn fails_without(file: &str, from: &str, to: &str) {
    let mut f = playbook();
    let t = f.get_mut(file).unwrap_or_else(|| panic!("{file} is not in the playbook"));
    assert_eq!(t.matches(from).count(), 1, "{from:?} is not once in {file}; the test needs updating");
    *t = t.replace(from, to);
    let r = run(&f).await;
    let broke = r.verdict != Verdict::Pass || r.scenarios.iter().any(|s| s.failed > 0) || r.errors > 0;
    assert!(broke, "Taking {from:?} out of {file} changed nothing the check notices.");
    println!("{file}: {}", shown(&r).lines().take(4).collect::<Vec<_>>().join("\n"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_story_runs_with_no_account_and_its_letters_are_kept() {
    let r = run(&playbook()).await;
    assert_eq!((r.errors, r.warnings, r.blocked), (0, 0, 0), "{}", shown(&r));
    assert_eq!(r.verdict, Verdict::Pass);
    for id in ["the-story", "half-the-answers", "the-round-twice", "what-is-held", "one-has-to-wait"] {
        assert!(r.scenarios.iter().any(|s| s.id == id && s.failed == 0), "{id} did not run whole");
    }
    let story = r.scenarios.iter().find(|s| s.id == "the-story").expect("story");
    let letter = |about: &str| {
        let found = story.transcript.iter().find(|t| t.subject.as_deref().is_some_and(|s| s.contains(about)));
        found.unwrap_or_else(|| panic!("no letter {about:?}"))
    };
    // The week is counted from records, what she told the desk is marked as her word, and the
    // owner said yes before it left.
    let week = letter("Your week with");
    assert!(week.text.contains("Applications sent: 0"), "{}", week.text);
    assert!(week.text.contains("We have not checked these."), "{}", week.text);
    assert!(week.released_by.contains("approved"), "{}", week.released_by);
    // The employer hears from her, once, and only after she read the whole of it.
    let asked = letter("May this go to Orbit Labs");
    let sent: Vec<_> = story.transcript.iter().filter(|t| t.to == "dev@orbitlabs.example").collect();
    assert_eq!(sent.len(), 1);
    assert!(asked.n < sent[0].n && asked.text.contains(sent[0].text.trim()), "{}", asked.text);
    // Before the price was decided no letter spoke of one.
    let fee = letter("About our fee").n;
    for t in story.transcript.iter().filter(|t| t.n < fee) {
        assert!(!t.text.contains("rupees") && !t.text.contains('₹'), "{}: {}", t.n, t.text);
    }
    let differ = written::changed(ID, &r.scenarios);
    assert!(
        differ.is_empty(),
        "The messages changed: {}. Run again with CHAUSAR_BLESS=1, read what changed, and commit it.",
        differ.join(", ")
    );
}

/// Price, interview promise, deadline, guarantee and refund are the owner's to decide. The playbook
/// gives none of them a value, and says so where it is bought.
#[test]
fn no_term_the_owner_has_not_decided_is_stated() {
    let f = playbook();
    for (file, text) in f.iter().filter(|(n, _)| !n.starts_with("tests/")) {
        for (i, line) in text.lines().enumerate() {
            let l = line.to_lowercase();
            let amount = ["₹", "rs.", "rs ", "inr "].iter().any(|c| {
                l.split(c).skip(1).any(|rest| rest.trim_start().starts_with(|d: char| d.is_ascii_digit()))
            });
            assert!(!amount, "{file}:{} states an amount: {line}", i + 1);
        }
    }
    let setup = &f["playbook.yaml"];
    let fee = setup
        .split("- id: service_fee")
        .nth(1)
        .expect("the fee is asked")
        .split("- id:")
        .next()
        .unwrap_or_default();
    assert!(fee.contains("required: false") && !fee.contains("default:"), "{fee}");
    for (file, text) in f.iter().filter(|(n, _)| n.starts_with("messages/")) {
        let l = text.rsplit("\n---\n").next().unwrap_or_default().to_lowercase();
        for w in ["guarantee", "refund", "money back", "within 30 days", "we promise"] {
            assert!(!l.contains(w), "{file} says {w:?}");
        }
    }
    assert!(
        f["business.yaml"]
            .contains("Price, interview promise, deadline, guarantee, refund and renewal are not decided.")
    );
}

/// The owner has decided no price yet, and leaves every answer empty that may be. It is installed and
/// switched on all the same: the check alone does not show this, as it fills in the sample answers.
#[tokio::test(flavor = "multi_thread")]
async fn it_works_before_any_price_is_decided() {
    use serde_json::json;
    let m: Modules = Arc::new(modules);
    let (k, home) = chausar_market::scratch_engine(&m).await;
    let c = chausar_kernel::testkit::owner(&k);
    c.call("sandbox.connect", json!({"ids": ["con_desk"]})).await.expect("a stand-in mailbox");
    let files = playbook();
    let answers = json!({"business_name": "Kaveri Careers Desk", "owner_name": "Farah Iqbal", "city": "Bengaluru",
        "desk_mailbox": "con_desk", "form_link": "https://kaveri-careers.example/join",
        "payment_details": "Kaveri Careers Desk, UPI kaveri@okaxis", "accounts_kept_years": "8"});
    let p = c.call("playbooks.preview", json!({"files": files, "answers": answers})).await.unwrap();
    assert_eq!(p["questions"], json!([]), "a price is asked for, but not demanded");
    let v = c
        .call(
            "playbooks.install",
            json!({"files": files, "answers": answers, "fingerprint": p["fingerprint"]}),
        )
        .await
        .unwrap();
    let on = c.call("playbooks.activate", json!({"installation": v["installation"]})).await;
    let on = on.unwrap_or_else(|e| panic!("{}", e.message));
    assert_eq!(on["state"], "active", "{on:#}");
    k.shutdown().await;
    let _ = std::fs::remove_dir_all(home);
}

// Each of these takes one protection out, and the check must then fail.

#[tokio::test(flavor = "multi_thread")]
async fn nobody_under_age_and_nobody_unpicked_is_invited() {
    fails_without(
        "objects.yaml",
        "guard: \"fields.is_adult and not empty(fields.candidate)\"",
        "guard: \"true\"",
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_text_changed_after_she_read_it_is_not_agreed_to() {
    fails_without(
        "objects.yaml",
        "event: agree, to: agreed, guard: \"fields.text == fields.shown_text\"",
        "event: agree, to: agreed, guard: \"true\"",
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_letter_that_promises_something_is_held() {
    fails_without("delivery.yaml", "not any_of(text, ['guarantee', 'guaranteed', 'we promise', 'you will get', 'assured', 'money back', 'refund', 'last chance', 'hurry', '100%'])", "true").await;
}

#[test]
fn nobody_is_asked_twice_before_they_answered() {
    let mut report = Report::default();
    let pb = load::load(&playbook(), &mut report).unwrap_or_else(|| panic!("{:?}", report.problems));
    assert_eq!(report.errors(), 0, "{:?}", report.problems);
    let cases = [("may_ask", 0), ("may_resume_papers", 1)];
    let passes = |pb: &Playbook, (check, waiting): (&str, u32), today: &str| {
        let ctx = json!({
            "state": "active",
            "fields": {
                "candidate": "cnd_fixture", "email": "leena@example.test", "service_email_confirmed": true,
                "asked": "choice", "asked_on": "2026-12-16"
            },
            "params": {"quiet_days": 3},
            "outreach": {"waiting": waiting},
            "today": today
        });
        runtime::run_check(pb, check, &ctx).unwrap().pass
    };
    let quiet_days = " and (coalesce(fields.asked, 'nothing') == 'nothing' or empty(fields.asked_on) or days_since(fields.asked_on) >= params.quiet_days)";
    for case @ (id, _) in cases {
        assert!(!passes(&pb, case, "2026-12-17"), "{id} allows a second question too soon");
        assert!(passes(&pb, case, "2026-12-19"), "{id} holds a question after the quiet period");

        let mut mutant = pb.clone();
        let check = mutant.delivery.checks.iter_mut().find(|check| check.id == id).unwrap();
        let rule = check.rule.as_mut().unwrap();
        assert_eq!(rule.matches(quiet_days).count(), 1, "{id} needs exactly one quiet-days clause");
        *rule = rule.replacen(quiet_days, "", 1);

        for other @ (other_id, _) in cases {
            assert_eq!(
                passes(&mutant, other, "2026-12-17"),
                case == other,
                "Removing the quiet-days clause from {id} should change only that check, saw {other_id}"
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_is_erased_before_they_were_told() {
    let mut files = playbook();
    let workflow = files.get_mut("workflows/forget.json").unwrap();
    let from = "\"value\": \"{{ nodes.told.output.pass }}\",\n       \"op\": \"is_true\"";
    let to = "\"value\": \"{{ nodes.told.output.pass }}\",\n       \"op\": \"not_empty\"";
    assert_eq!(workflow.matches(from).count(), 1, "the forget mutation needs exactly one target");
    *workflow = workflow.replacen(from, to, 1);

    let report = run(&files).await;
    // The erasure operation also checks for the receipt. The workflow must stop before it calls it.
    let misrouted = json!({"steps": [
        {"node_id": "told", "output": {"pass": false}},
        {"node_id": "is_told", "output": {"result": true}}
    ]});
    assert!(
        report.problems.iter().any(|problem| {
            if problem.file != "tests/the-story.yaml" || problem.code != "scenario_failed" {
                return false;
            }
            problem
                .message
                .strip_prefix("the-story: the run gave ")
                .and_then(|message| message.rsplit_once(", which does not contain "))
                .and_then(|(actual, _)| serde_json::from_str::<Value>(actual).ok())
                .is_some_and(|actual| check::contains(&actual, &misrouted))
        }),
        "The story did not catch the forget workflow accepting a false receipt check.\n{}",
        shown(&report)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_same_sign_up_twice_is_one_person() {
    fails_without(
        "workflows/new-sign-up.json",
        "\"value\": \"{{ nodes.same.output.rows | length }}\",\n       \"op\": \"eq\"",
        "\"value\": \"{{ nodes.same.output.rows | length }}\",\n       \"op\": \"gte\"",
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn no_employer_is_written_to_whom_the_person_did_not_choose() {
    fails_without("workflows/write-to-employer.json", "selectattr('state', 'in', ['accepted', 'working', 'resting']) | list | length }}\",\n       \"op\": \"gt\"", "selectattr('state', 'in', ['accepted', 'working', 'resting']) | list | length }}\",\n       \"op\": \"gte\"").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_note_with_something_invented_is_not_shown_for_a_yes() {
    fails_without(
        "workflows/write-to-employer.json",
        "\"value\": \"{{ nodes.review.output.findings | length }}\",\n       \"op\": \"eq\"",
        "\"value\": \"{{ nodes.review.output.findings | length }}\",\n       \"op\": \"gte\"",
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_billed_while_no_price_is_decided() {
    fails_without(
        "workflows/bill-agreed-fees.json",
        "selectattr('is_set') | list) | length }}\",\n       \"op\": \"gt\"",
        "selectattr('is_set') | list) | length }}\",\n       \"op\": \"gte\"",
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_weekly_report_goes_once_a_week() {
    fails_without(
        "workflows/weekly-report.json",
        "\"value\": \"{{ nodes.report.output.week }}\",\n       \"op\": \"ne\"",
        "\"value\": \"{{ nodes.report.output.week }}\",\n       \"op\": \"contains\"",
    )
    .await;
}

/// No job fits one person yet: the round goes on to the next one, and hers stays on the list. With
/// the way round taken out, her list stops the whole round.
#[tokio::test(flavor = "multi_thread")]
async fn one_person_who_has_to_wait_does_not_stop_the_others() {
    let mut f = playbook();
    let round = f.get_mut("workflows/desk-round.json").expect("the round");
    let mut w: serde_json::Value = serde_json::from_str(round).expect("json");
    let d = &mut w["definition"];
    let list = d["nodes"].as_array_mut().unwrap().iter_mut().find(|n| n["id"] == "list").expect("list");
    assert_eq!(list.as_object_mut().unwrap().remove("on_error"), Some("branch".into()));
    d["edges"].as_array_mut().unwrap().retain(|e| !(e["from"] == "list" && e["port"] == "error"));
    *round = w.to_string();
    let r = run(&f).await;
    let failed: Vec<_> = r.scenarios.iter().filter(|s| s.failed > 0).map(|s| s.id.as_str()).collect();
    assert!(failed.contains(&"one-has-to-wait"), "{}", shown(&r));
}

#[tokio::test(flavor = "multi_thread")]
async fn fee_validation_tracks_the_operations_in_the_workflow() {
    use chausar_market::check::rules;
    use chausar_market::report::Report;
    let m: Modules = Arc::new(modules);
    let (k, home) = chausar_market::scratch_engine(&m).await;
    let validate = |files: &BTreeMap<String, String>| {
        let mut r = Report::default();
        let pb = load::load(files, &mut r).expect("valid format");
        rules::run(&mut rules::Ctx { pb: &pb, k: &k, r: &mut r, effects: &BTreeMap::new() });
        r.problems.into_iter().map(|p| (p.code, p.message)).collect::<Vec<_>>()
    };
    let mut files = playbook();
    let clean = validate(&files);
    let has = |report: &[(String, String)], code: &str, detail: &str| {
        report.iter().any(|(c, msg)| c == code && msg.contains(detail))
    };
    for (file, op, code, detail) in [
        (
            "workflows/say-the-fee.json",
            "playbooks.job_search_fee_quote",
            "value_never_given",
            "fee-note reads said",
        ),
        (
            "workflows/client-replies.json",
            "playbooks.job_search_fee_bind",
            "field_never_filled",
            "js_client.fee_charge",
        ),
    ] {
        assert!(!has(&clean, code, detail), "{clean:?}");
        let mut changed = files.clone();
        changed.insert(file.to_owned(), files[file].replace(op, "objects.get"));
        let errors = validate(&changed);
        assert!(has(&errors, code, detail), "{errors:?}");
        if op.ends_with("_quote") {
            assert!(has(&errors, "untested_message", "fee-note"));
            assert!(has(&errors, "unused_message", "fee-note"));
        } else {
            assert!(has(&errors, "unknown_message", "trigger.data.message_id"));
        }
    }
    files.remove("messages/fee-note.md").expect("fee letter");
    assert!(has(&validate(&files), "unknown_message", "fee-note"));
    k.shutdown().await;
    let _ = std::fs::remove_dir_all(home);
}
