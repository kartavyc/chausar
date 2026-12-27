//! An application ready to go to a stand-in employer site, and an interview to book.

use super::common::{HOUR, Make, Ready, World};
use chausar_careers::applications::{Pack, Submitter};
use chausar_careers::sources::adapters::Platform;
use chausar_kernel::{Ctx, DAY, Dispatch};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

pub async fn pack(w: &World, p: &Ready, o: &str) -> Value {
    let cv = w.cv(p, o).await;
    assert_eq!(cv["state"], "ready", "{cv}");
    let l = w
        .ok("careers.document_draft", json!({"candidate_id": p.id, "opportunity_id": o, "kind": "cover_letter", "lines": [
            {"kind": "plain", "text": "Thank you for reading my application."},
            {"kind": "claim", "text": "I managed the billing product at Orbit Labs for 3 years", "evidence_ids": [p.led]}
        ]}))
        .await;
    assert_eq!(l["state"], "ready", "{l}");
    for d in [&cv, &l] {
        w.ok("careers.document_file", json!({"id": d["id"]})).await;
    }
    w.ok("careers.application_prepare", json!({"opportunity_id": o, "cv_id": cv["id"], "letter_id": l["id"], "checklist": ["Notice period: 60 days", "Two references"]})).await
}
pub struct Board {
    answer: fn() -> Dispatch,
    pub got: Mutex<Vec<(String, Pack)>>,
}
#[async_trait::async_trait]
impl Submitter for Board {
    fn platform(&self) -> Platform {
        Platform::Greenhouse
    }
    async fn submit(&self, _: &Ctx, url: &str, pack: &Pack) -> Dispatch {
        self.got.lock().unwrap().push((url.into(), pack.clone()));
        (self.answer)()
    }
}
/// A candidate with an approved application on a Greenhouse board.
pub async fn on_board(answer: fn() -> Dispatch, allow: bool) -> (World, Arc<Board>, Value) {
    let b = Arc::new(Board { answer, got: Mutex::default() });
    let w = Make { submitters: vec![b.clone()], ..Default::default() }.go().await;
    let p = w.ready("Ojas Mehta", "+447700900065").await;
    w.ok("careers.role_add", json!({"company": "Orbit Labs", "company_domain": "orbitlabs.example", "title": "Product Manager", "city": "Bengaluru", "url": "https://job-boards.greenhouse.io/orbitlabs/jobs/4001", "posted_on": "2026-01-03", "text": "You will own billing and payments."})).await;
    w.grades("strong", &p.led);
    w.ok("careers.match", json!({"candidate_id": p.id})).await;
    let o = w.ok("careers.shortlist_build", json!({"candidate_id": p.id})).await["roles"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    w.ok("careers.shortlist_answer", json!({"opportunity_id": o, "answer": "accept"})).await;
    if allow {
        w.ok("careers.site_allow", json!({"url": "https://job-boards.greenhouse.io/orbitlabs", "allowed": true, "note": "Agreed in writing."})).await;
    }
    let a = pack(&w, &p, &o).await;
    let a =
        w.ok("careers.application_approve", json!({"id": a["id"], "fingerprint": a["fingerprint"]})).await;
    (w, b, a)
}

/// Tomorrow at an hour, as a slot.
pub fn slot(w: &World, day: i64, hour: i64) -> Value {
    let at = w.now() - w.now() % DAY + day * DAY + hour * HOUR;
    json!({"starts_at": at, "ends_at": at + HOUR})
}
pub async fn booked(w: &World, o: &str, s: &Value, reference: &str) -> Value {
    let i = w.ok("careers.interview_propose", json!({"opportunity_id": o, "slots": [s]})).await["interview"]
        .clone();
    w.ok("careers.interview_schedule", json!({"id": i["id"], "starts_at": s["starts_at"], "ends_at": s["ends_at"], "place": "Video call", "reference": {"source": "email", "id": reference, "dated": w.now()}})).await
}
pub async fn free(w: &World, p: &Ready, s: &[&Value]) {
    let said = w.says(&p.id, "I am free at those times").await;
    w.ok(
        "careers.availability_set",
        json!({"candidate_id": p.id, "slots": s, "statement_id": said, "quote": "free at those times"}),
    )
    .await;
}
