//! Corrections must reach already planned work and employer wording.
#[allow(dead_code)]
#[path = "common/apply.rs"]
mod apply;
mod common;
use chausar_kernel::Code;
use serde_json::json;

#[tokio::test(flavor = "multi_thread")]
async fn ac_015_changing_back_does_not_restore_permission_to_submit() {
    let (w, board, a) = apply::on_board(|| panic!("stale application reached the board"), true).await;
    let who = a["candidate_id"].as_str().unwrap();
    assert_eq!(a["state"], "approved");
    w.prefer(who, "cities", json!(["Pune"]), "I now accept Pune only").await;
    assert_eq!(w.ok("careers.shortlist", json!({"candidate_id": who})).await, json!([]));
    assert_eq!(w.ok("careers.applications_waiting", json!({})).await, json!([]));
    let held = w.ok("careers.application", json!({"id": a["id"]})).await;
    assert_eq!(held["state"], "withdrawn");
    assert_eq!(held["vacancy_problem"], "preferences");
    assert_eq!(held["approved"], a["fingerprint"]);
    w.prefer(who, "cities", json!(["Bengaluru"]), "Bengaluru again").await;
    let request = json!({"id": a["id"], "fingerprint": a["fingerprint"]});
    assert_eq!(w.no("careers.application_submit", request).await.code, Code::Conflict);
    assert!(board.got.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn ac_013_unrelated_confirmed_figures_do_not_revive_a_retracted_claim() {
    let w = common::world().await;
    let p = w.ready("Sana Pillai", "+447700900014").await;
    let claim = "Led a team of 40";
    let id = w.claim(&p.id, claim, claim).await;
    let other = "Reviewed 40 contracts";
    w.claim(&p.id, other, other).await;
    w.confirm_profile(&p.id).await;
    let check = |text: &str| {
        w.ok(
            "careers.text_check",
            json!({
                "candidate_id": p.id, "audience": "employer", "text": text
            }),
        )
    };
    assert_eq!(check(claim).await["ok"], true);
    let quote = "That team size was wrong";
    let statement = w.says(&p.id, quote).await;
    w.ok(
        "careers.evidence_settle",
        json!({"id": id, "is_true": false, "statement_id": statement, "quote": quote}),
    )
    .await;
    assert_eq!(check("I led a team of 40.").await["ok"], false);
    assert_eq!(check(other).await["ok"], true);
}
