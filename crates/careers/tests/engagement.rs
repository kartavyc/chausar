//! Desktop scenario E. One candidate, including the evidence behind the Numbers screen after reopening.

mod common;

use chausar_careers::applications::{Pack, Submitter};
use chausar_careers::sources::adapters::Platform;
use chausar_kernel::{Code, Ctx, DAY, Dispatch, HOUR, MINUTE, testkit};
use common::post::Post;
use common::{Make, Ready, START, World};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const POSTING: &str = "https://job-boards.greenhouse.io/cedarplain/jobs/4001";
const RECRUITER: &str = "hiring@cedarplain.example";
const NAME: &str = "Mira Example";

// The board URL identifies the adapter. The only destination is this in-memory log.
#[derive(Default)]
struct Board(Mutex<Vec<(String, Pack)>>);

#[async_trait::async_trait]
impl Submitter for Board {
    fn platform(&self) -> Platform {
        Platform::Greenhouse
    }

    async fn submit(&self, _: &Ctx, url: &str, pack: &Pack) -> Dispatch {
        self.0.lock().unwrap().push((url.into(), pack.clone()));
        Dispatch::Confirmed(json!({"reference": "CEDAR-41"}))
    }
}

fn only(rows: &Value) -> &Value {
    let [row] = rows.as_array().unwrap().as_slice() else { panic!("expected one record: {rows}") };
    row
}

async fn choose(w: &World, p: &Ready) -> String {
    let posting = |url: &str| {
        json!({
            "company": "Cedar Plain", "company_domain": "cedarplain.example", "title": "Product Manager",
            "city": "Bengaluru", "url": url, "posted_on": "2026-01-03", "text": "You will own billing and payments."
        })
    };
    let first = w.ok("careers.role_add", posting(POSTING)).await;
    let copy = w.ok("careers.role_add", posting("https://listing.example/jobs/42")).await;
    assert_eq!(first["added"], true);
    assert_eq!(copy["added"], false);
    assert_eq!(copy["role"]["id"], first["role"]["id"]);

    w.grades("strong", &p.led);
    let who = json!({"candidate_id": p.id});
    for expected in [1, 0] {
        let matched = w.ok("careers.match", who.clone()).await;
        assert_eq!(matched["found"], expected, "{matched}");
        assert_eq!(matched["graded"], expected, "{matched}");
    }
    let list = w.ok("careers.shortlist_build", who).await;
    let role = only(&list["roles"]);
    assert_eq!(role["candidate_id"], p.id);
    assert_eq!(role["role_id"], first["role"]["id"]);
    assert_eq!(role["url"], POSTING);
    assert_eq!(role["reasons"][0]["evidence_ids"], json!([p.led]));
    w.ok("careers.shortlist_answer", json!({"opportunity_id": role["id"], "answer": "accept"})).await;
    role["id"].as_str().unwrap().into()
}

async fn apply(w: &World, p: &Ready, opportunity: &str, board: &Board) -> Value {
    w.ok("careers.site_allow", json!({"url": POSTING, "allowed": true, "note": "Local test board"})).await;
    let cv = w.cv(p, opportunity).await;
    w.ok("careers.document_file", json!({"id": cv["id"]})).await;
    let draft =
        w.ok("careers.application_prepare", json!({"opportunity_id": opportunity, "cv_id": cv["id"]})).await;
    let waiting = w.ok("careers.applications_waiting", json!({})).await;
    let review = &only(&waiting)["application"];
    assert_eq!(review, &draft);
    assert_eq!(review["candidate_id"], p.id);
    assert_eq!(review["opportunity_id"], opportunity);
    assert_eq!(review["pack"]["cv"]["document_id"], cv["id"]);
    let submit = json!({"id": review["id"], "fingerprint": review["fingerprint"]});
    assert_eq!(w.no("careers.application_submit", submit.clone()).await.code, Code::NotAllowedNow);
    assert!(board.0.lock().unwrap().is_empty());

    let yes = "Yes, submit this CV to Cedar Plain.";
    let statement = w.says(&p.id, yes).await;
    let approved = w.ok("careers.application_approve", json!({
        "id": review["id"], "fingerprint": review["fingerprint"], "statement_id": statement, "quote": yes
    })).await;
    assert_eq!(approved["approved"], review["fingerprint"]);
    let sent = w.ok("careers.application_submit", submit).await;
    assert_eq!(sent["state"], "submitted");
    assert_eq!(sent["reference"], "CEDAR-41");
    assert_eq!(json!(*board.0.lock().unwrap()), json!([[POSTING, review["pack"]]]));
    sent
}

async fn invitation(w: &World, post: &Post, sent: &Value) -> Value {
    // A board submission has no inbox thread. Ask about its reference on this same opportunity.
    let note = format!(
        "Hello, could we discuss my Product Manager application {}?",
        sent["reference"].as_str().unwrap()
    );
    let sequence = w
        .ok(
            "careers.approach_start",
            json!({
                "opportunity_id": sent["opportunity_id"], "email": RECRUITER, "connection_id": "con_one",
                "emails": [{"subject": "Product Manager role", "text": note},
                           {"working_days": 4, "text": "Hello, did you get a chance to read my application?"}]
            }),
        )
        .await;
    let id = &sequence["id"];
    for step in 1..=2 {
        let current = w.ok("outreach.get", json!({"id": id})).await;
        w.ok(
            "careers.approach_approve",
            json!({
                "sequence_id": id, "step": step, "fingerprint": current["steps"][step - 1]["fingerprint"]
            }),
        )
        .await;
    }
    w.k.clock().advance(11 * MINUTE);
    testkit::eventually("approved email in the local inbox", || !post.left(RECRUITER).is_empty()).await;
    w.calm().await;
    let mail = &post.left(RECRUITER)[0];
    assert_eq!(mail.text, note);
    let invite =
        "Thank you for applying. Please join us for an interview on 7 January at 11:30 IST for one hour.";
    post.receive(&w.k, RECRUITER, Some(&mail.thread), invite, false);
    w.calm().await;
    let replies = w.ok("outreach.replies", json!({"sequence_id": id})).await;
    let reply = only(&replies);
    assert_eq!(reply["kind"], "reply");
    assert_eq!(reply["sequence_id"], *id);
    assert_eq!(reply["thread_id"], mail.thread);
    let thread = w.ok("inbox.thread", json!({"id": mail.thread})).await;
    assert_eq!(thread["messages"][1]["id"], reply["id"]);
    assert_eq!(thread["messages"][1]["text"], invite);
    let ended = w.ok("outreach.get", json!({"id": id})).await;
    assert_eq!(ended["steps"][1]["state"], "cancelled");
    let role = w.ok("careers.opportunity", json!({"id": sent["opportunity_id"]})).await;
    assert_eq!(role["state"], "replied");
    reply.clone()
}

async fn interview(w: &World, p: &Ready, opportunity: &str, reply: &Value) -> Value {
    // 7 January at 11:30 in Kolkata, as offered in the email.
    let at = START + 2 * DAY + 90 * MINUTE;
    let slot = json!({"starts_at": at, "ends_at": at + HOUR});
    let words = "I am free on 7 January at 11:30 IST for an hour.";
    let said = w.says(&p.id, words).await;
    w.ok(
        "careers.availability_set",
        json!({"candidate_id": p.id, "slots": [slot], "statement_id": said, "quote": words}),
    )
    .await;
    let proposal =
        w.ok("careers.interview_propose", json!({"opportunity_id": opportunity, "slots": [slot]})).await;
    let id = &proposal["interview"]["id"];
    w.ok(
        "careers.interview_schedule",
        json!({
            "id": id, "starts_at": at, "ends_at": at + HOUR,
            "reference": {"source": "email", "id": reply["id"], "dated": reply["received_at"]}
        }),
    )
    .await;
    let yes = w.says(&p.id, "Yes, I will be there").await;
    w.ok("careers.interview_confirm", json!({"id": id, "statement_id": yes, "quote": "I will be there"}))
        .await;
    w.calm().await;
    id.clone()
}

// A fictional receipt amount in the owner's books. No service price is configured.
const RECEIVED: i64 = 12_345;

async fn record_receipt(w: &World) -> Value {
    let candidates = w.ok("objects.query", json!({"type": "candidate"})).await;
    let candidate = only(&candidates["rows"]);
    let payment = w
        .ok(
            "money.payment_record",
            json!({
                "method": "payment_link", "reference": "manual-entry-41",
                "amount_minor": RECEIVED, "currency": "INR"
            }),
        )
        .await;
    w.ok("objects.link", json!({"from": candidate["id"], "rel": "payment", "to": payment["id"]})).await;
    payment["id"].clone()
}

async fn check_receipt(w: &World, p: &Ready, id: &Value) {
    let payments = w.ok("objects.query", json!({"type": "payment"})).await;
    assert_eq!(only(&payments["rows"])["id"], *id);
    let saved = w.ok("objects.get", json!({"id": id, "links": true})).await;
    let link = only(&saved["links"]);
    assert_eq!(link["rel"], "payment");
    assert_eq!(link["direction"], "in");
    let candidates = w.ok("objects.query", json!({"type": "candidate"})).await;
    assert_eq!(link["id"], only(&candidates["rows"])["id"]);
    let summary = w.ok("money.summary", json!({})).await;
    assert_eq!(summary["received"]["INR"]["minor"], RECEIVED);
    assert_eq!(only(&summary["received"]["INR"]["ids"]), id);

    // The owner can record a payment without proving what the provider received.
    let check = w.ok("careers.payment_check", json!({"candidate_id": p.id, "payment_id": id})).await;
    assert_eq!(check["confirmed"], false, "{check}");
    assert_eq!(w.flags("money").await.len(), 1);
}

async fn customer_records(w: &World, sent: &Value, reply: &Value, booked: &Value) {
    // Outreach names the customer's business record, which has its own id.
    let records = |kind: &str| w.ok("objects.query", json!({"type": kind}));
    let candidates = records("candidate").await;
    let candidate = only(&candidates["rows"]);
    assert_eq!(candidate["title"], NAME);
    let sequence = w.ok("outreach.get", json!({"id": reply["sequence_id"]})).await;
    assert_eq!(sequence["about"]["id"], candidate["id"]);
    let roles = records("role").await;
    let role = only(&roles["rows"]);
    assert_eq!(role["fields"]["link"], POSTING);
    let applications = records("application").await;
    let interviews = records("interview").await;
    let application = &only(&applications["rows"])["fields"];
    let interview = &only(&interviews["rows"])["fields"];
    for fields in [application, interview] {
        assert_eq!(fields["candidate"], candidate["id"]);
        assert_eq!(fields["role"], role["id"]);
    }
    assert_eq!(application["reference"], sent["reference"]);
    assert_eq!(interview["starts"], booked["starts_at"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_application_and_its_reply_reach_the_numbers_screen_once() {
    let home = testkit::temp_home();
    let board = Arc::new(Board::default());
    let post = Post::default();
    let open = |at, others| {
        Make {
            home: Some(home.clone()),
            post: Some(post.clone()),
            submitters: vec![board.clone()],
            at: Some(at),
            others,
            ..Default::default()
        }
        .go()
    };
    let w = open(START, None).await;
    let p = w.ready(NAME, "+447700900081").await;
    let consent = w
        .ok(
            "consent.check",
            json!({
                "about": {"type": "candidate", "id": p.id}, "purpose": "service", "channel": "whatsapp"
            }),
        )
        .await;
    assert_eq!(consent["allowed"], true);
    assert_eq!(consent["record"]["about"]["id"], p.id);
    assert_eq!(consent["record"]["evidence"]["version"], "v1");
    let duplicate = w.no("careers.candidate_create", json!({"name": NAME, "phone": "+44 7700 900081"})).await;
    assert_eq!(duplicate.code, Code::Conflict);

    let opportunity = choose(&w, &p).await;
    let sent = apply(&w, &p, &opportunity, &board).await;
    let reply = invitation(&w, &post, &sent).await;
    let meeting = interview(&w, &p, &opportunity, &reply).await;
    let report = w.ok("careers.report", json!({"candidate_id": p.id, "in_week_of": w.now()})).await;
    let payment = record_receipt(&w).await;

    let workspace = w.c.workspace().unwrap().to_string();
    let (at, providers) = (w.now(), w.o.clone());
    w.k.shutdown().await;
    drop(w);
    let w = open(at, Some(providers)).await;
    assert_eq!(w.c.workspace().unwrap(), workspace);
    let retry = json!({"id": sent["id"], "fingerprint": sent["fingerprint"]});
    assert_eq!(w.no("careers.application_submit", retry).await.code, Code::NotAllowedNow);
    w.calm().await;
    assert_eq!(board.0.lock().unwrap().len(), 1);
    assert_eq!(post.left(RECRUITER).len(), 1);

    let who = json!({"candidate_id": p.id});
    assert_eq!(only(&w.ok("careers.shortlist", who.clone()).await)["id"], opportunity);
    assert_eq!(only(&w.ok("careers.applications", who.clone()).await), &sent);
    let receipt = w.ok("receipts.get", json!({"id": sent["receipt_id"]})).await;
    assert_eq!(receipt["tool"], "careers.application_submit");
    assert_eq!(receipt["state"], "confirmed");
    assert_eq!(receipt["attempts"], 1);
    assert_eq!(receipt["request"], sent["pack"]);
    assert_eq!(receipt["response"]["reference"], sent["reference"]);
    let interviews = w.ok("careers.interviews", who.clone()).await;
    let booked = only(&interviews);
    assert_eq!(booked["id"], meeting);
    assert_eq!(booked["opportunity_id"], opportunity);
    assert_eq!(booked["reference"]["id"], reply["id"]);
    assert_eq!(booked["state"], "confirmed");
    assert_eq!(booked["counts"], true);
    let bookings = w.o.called("calendar.book");
    assert_eq!(bookings.len(), 1);
    assert_eq!(bookings[0]["start_at"], booked["starts_at"]);
    assert!(booked["calendar_event"].is_string());
    customer_records(&w, &sent, &reply, booked).await;

    let saved = w.ok("careers.reports", who).await;
    assert_eq!(only(&saved), &report);
    let item = |title| {
        only(&report["sections"].as_array().unwrap().iter().find(|s| s["title"] == title).unwrap()["items"])
    };
    assert_eq!(item("Roles shown to you")["id"], opportunity);
    assert_eq!(item("Emails sent")["proof"], post.left(RECRUITER)[0].id);
    assert_eq!(item("Applications sent")["id"], sent["id"]);
    assert_eq!(item("Applications sent")["proof"], sent["reference"]);
    assert_eq!(item("Replies")["proof"], format!("outreach:{}", reply["sequence_id"].as_str().unwrap()));
    assert_eq!(item("Interviews")["id"], meeting);
    assert_eq!(item("Interviews")["proof"], format!("email {}", reply["id"].as_str().unwrap()));

    let numbers = w.ok("careers.numbers", json!({})).await;
    for field in ["candidates", "applications_confirmed", "emails_sent", "replies", "interviews"] {
        assert_eq!(numbers[field], 1, "{field}: {numbers}");
    }
    assert_eq!(numbers["applications_reported"], 0);
    let figures = w.ok("careers.figures", json!({})).await;
    assert_eq!(figures["stages"], json!([{"stage": "interview", "people": [{"id": p.id, "name": NAME}]}]));
    check_receipt(&w, &p, &payment).await;
    w.k.shutdown().await;
}
