//! Erasure across the CRM, Money and a Switchkar candidate file. All entries are local fixtures.

use base64::Engine as _;
use chausar_business::objects::{self, Managed, Source};
use chausar_business::{Business, ops_objects::JOB_SEARCH_FEE_REVIEW_SOURCE};
use chausar_careers::Careers;
use chausar_files::FilesModule;
use chausar_kernel::{Clock, Code, Ctx, Module, testkit};
use serde_json::{Value, json};

const BILLING_NAME: &str = "Aven Kestrel";
const CRM_NAME: &str = "Aven Sundervale";
const BILLING_EMAIL: &str = "bookkeeping@aven.example";
const CAREERS_EMAIL: &str = "candidate@aven.example";
const STREET: &str = "41 Cattail Walk";
const AMOUNT: i64 = 2500;
const DATE: &str = "2026-01-06";
const BANK_REFERENCE: &str = "FIXTURE-25";

fn modules() -> Vec<Box<dyn Module>> {
    vec![
        Box::new(Business),
        Box::new(Careers { timers: false, bases: Default::default(), submitters: vec![], bridge: None }),
        Box::new(FilesModule::default()),
    ]
}

async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

async fn refuse(c: &Ctx, op: &str, input: Value, code: Code) {
    let error = c.call(op, input).await.expect_err(op);
    assert_eq!(error.code, code, "{op}: {error:?}");
}

async fn desk_schema(c: &Ctx) {
    call(
        c,
        "objects.type_save",
        json!({"name":"js_client","title":"Candidate file","plural":"Candidate files","title_field":"name",
        "fields":[
            {"key":"name","title":"Name","kind":"text","required":true},
            {"key":"candidate","title":"Candidate","kind":"text"},
            {"key":"ref","title":"Reference","kind":"text"},
            {"key":"email","title":"Service email","kind":"email"},
            {"key":"customer","title":"Billed as","kind":"relation","to":["customer"]},
            {"key":"fee_charge","title":"Reviewed fee","kind":"text"}
        ]}),
    )
    .await;
}

async fn customer(c: &Ctx) -> Value {
    call(
        c,
        "objects.create",
        json!({"type":"customer","fields":{"name":BILLING_NAME,"address":STREET,"email":CAREERS_EMAIL}}),
    )
    .await["id"]
        .clone()
}

async fn client(c: &Ctx, name: &str, email: &str) -> (Value, Value) {
    let candidate =
        call(c, "careers.candidate_create", json!({"name":name,"email":email,"is_test":true})).await;
    let desk = call(
        c,
        "objects.create",
        json!({"type":"js_client","fields":{"name":name,"candidate":candidate["id"],"ref":candidate["ref"],"email":email}}),
    )
    .await;
    (candidate["id"].clone(), desk["id"].clone())
}

fn reviewed_fee(c: &Ctx, desk: &Value, buyer: &Value) {
    // Seed the stored result of the reviewed fee transaction without a mailbox or a fee letter.
    c.write(|tx| {
        objects::patch(
            tx,
            c.workspace()?,
            desk.as_str().unwrap(),
            serde_json::from_value(json!({"customer":buyer,"fee_charge":"fixture-reviewed-25"}))?,
            None,
            &Source { source: Some(JOB_SEARCH_FEE_REVIEW_SOURCE.into()) },
            Managed::No,
        )?;
        Ok(())
    })
    .unwrap();
}

async fn issue(c: &Ctx, buyer: &Value) -> Value {
    let draft = call(
        c,
        "money.invoice_create",
        json!({"customer":buyer,"lines":[{
            "description":"Career planning session","unit_minor":AMOUNT
        }]}),
    )
    .await;
    call(c, "money.invoice_issue", json!({"id":draft["id"]})).await
}

async fn receipt(c: &Ctx, payment: &Value) -> (Value, String) {
    let paper = call(c, "money.document_file", json!({"id":payment})).await;
    assert_eq!(paper["format"], "html");
    assert_eq!(paper["missing"], json!([]));
    let data = call(c, "files.read", json!({"id":paper["file_id"],"encoding":"base64"})).await;
    let html = base64::engine::general_purpose::STANDARD.decode(data["base64"].as_str().unwrap()).unwrap();
    (paper, String::from_utf8(html).unwrap())
}

fn assert_contacts_absent(text: &str) {
    for value in [CRM_NAME, BILLING_EMAIL, CAREERS_EMAIL] {
        assert!(!text.contains(value), "found {value} in {text}");
    }
}

#[tokio::test]
async fn crm_erasure_clears_the_desk_and_private_payment_text_but_keeps_the_reversal_chain() {
    let home = testkit::temp_home();
    let clock = Clock::manual(testkit::START);
    let k = testkit::open(home.clone(), clock.clone(), modules());
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    desk_schema(&c).await;
    let buyer = customer(&c).await;
    let (candidate, desk) = client(&c, BILLING_NAME, CAREERS_EMAIL).await;
    reviewed_fee(&c, &desk, &buyer);
    call(&c, "objects.update", json!({"id":buyer,"fields":{"email":BILLING_EMAIL}})).await;
    let projection =
        chausar_careers::project::record(&c, candidate.as_str().unwrap()).await.unwrap().unwrap();
    let (other_candidate, other_desk) = client(&c, "Lena Brookfield", "lena@bystander.example").await;
    call(&c, "objects.update", json!({"id":other_desk,"fields":{"customer":buyer}})).await;

    let invoice = issue(&c, &buyer).await;
    let invoice_id = &invoice["id"];
    let standalone = call(
        &c,
        "money.payment_record",
        json!({
            "customer":buyer,"amount_minor":1200,"method":"cash","reference":"CASH-FIXTURE-12"
        }),
    )
    .await;
    let saved = receipt(&c, &standalone["id"]).await;
    assert!(saved.1.contains(BILLING_NAME));
    call(&c, "objects.update", json!({"id":buyer,"fields":{"name":CRM_NAME}})).await;
    let original = call(
        &c,
        "money.payment_record",
        json!({
            "invoice":invoice_id,"amount_minor":AMOUNT,"received_on":DATE,
            "reference":format!("{BANK_REFERENCE} from {CRM_NAME} {BILLING_EMAIL}")
        }),
    )
    .await;
    let payment_id = &original["id"];
    let csv = format!(
        "Date,Description,Credit,Reference\n{DATE},Transfer from {CRM_NAME} {BILLING_EMAIL},25.00,{BANK_REFERENCE}\n"
    );
    let imported = call(&c, "money.bank_import", json!({"csv":csv})).await;
    let line = &imported["lines"][0]["id"];
    let review = call(&c, "money.bank_review", json!({"line":line})).await;
    assert_eq!(review["receipts"][0]["payment"], *payment_id);
    let matched = call(
        &c,
        "money.bank_link",
        json!({"line":line,"review":review["proof"],"receipt":review["receipts"][0]["choice"]}),
    )
    .await;
    assert_eq!(matched["payment_id"], *payment_id);
    call(&c, "money.payment_step", json!({"id":payment_id,"event":"reverse","reason":format!("Check duplicate for {CRM_NAME} at {CAREERS_EMAIL}")})).await;

    let old_review = call(&c, "money.bank_review", json!({"line":line})).await;
    assert_eq!(old_review["line"]["state"], "unmatched");
    assert!(old_review["line"]["description"].to_string().contains(CRM_NAME));
    assert!(call(&c, "objects.history", json!({"id":payment_id})).await.to_string().contains(CRM_NAME));
    let preview = call(&c, "privacy.forget_preview", json!({"subject":buyer})).await;
    let recognised = preview["recognised"]["other_ids"].as_array().unwrap();
    assert!(recognised.contains(&candidate) && recognised.contains(&desk));
    assert!(!recognised.contains(&other_candidate) && !recognised.contains(&other_desk));
    call(&c, "privacy.forget", json!({"subject":buyer})).await;
    k.shutdown().await;

    let k = testkit::open(home, clock, modules());
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    for id in [&buyer, &desk, &json!(projection)] {
        for op in ["objects.get", "objects.history"] {
            refuse(&c, op, json!({"id":id}), Code::NotFound).await;
        }
    }
    let erased = call(&c, "careers.candidate", json!({"id":candidate})).await;
    assert_eq!(erased["candidate"]["name"], "Erased");
    assert_eq!(erased["candidate"]["stage"], "closed");
    assert!(erased["candidate"]["email"].is_null());
    let bystander = call(&c, "objects.get", json!({"id":other_desk,"links":true})).await;
    assert_eq!(bystander["fields"]["candidate"], other_candidate);
    assert_eq!(bystander["fields"]["email"], "lena@bystander.example");
    assert!(bystander["fields"]["customer"].is_null());
    assert_eq!(bystander["links"], json!([]));

    let payment = call(&c, "objects.get", json!({"id":payment_id,"links":true})).await;
    assert_eq!(payment["state"], "reversed");
    for field in ["amount", "received_on", "customer", "allocations"] {
        assert_eq!(payment["fields"][field], original["fields"][field]);
    }
    assert!(payment["fields"]["reference"].as_str().unwrap().contains(BANK_REFERENCE));
    for record in [
        payment,
        call(&c, "objects.history", json!({"id":payment_id})).await,
        call(&c, "activity.states", json!({"id":payment_id})).await,
    ] {
        assert_contacts_absent(&record.to_string());
    }
    for ty in ["customer", "payment", "js_client"] {
        let found =
            call(&c, "objects.query", json!({"type":ty,"search":"Sundervale","include_archived":true})).await;
        assert_eq!(found["total"], 0, "{found}");
    }
    let (paper, standalone_html) = receipt(&c, &standalone["id"]).await;
    assert_eq!(paper["file_id"], saved.0["file_id"]);
    assert_eq!(paper["sha256"], saved.0["sha256"]);
    assert_eq!(standalone_html, saved.1);
    let (_, reversed_html) = receipt(&c, payment_id).await;
    assert!(reversed_html.contains(BILLING_NAME));
    assert!(!reversed_html.contains(STREET));
    assert_contacts_absent(&reversed_html);

    let before_settlement = call(&c, "objects.get", json!({"id":invoice_id})).await;
    assert_eq!(before_settlement["state"], "issued");
    assert_eq!(before_settlement["fields"]["balance"]["minor"], AMOUNT);
    let reopened = call(&c, "money.bank_review", json!({"line":line})).await;
    assert_contacts_absent(&reopened.to_string());
    assert_eq!(reopened["receipts"], json!([]));
    assert_eq!(reopened["line"]["reference"], BANK_REFERENCE);
    refuse(
        &c,
        "money.bank_confirm",
        json!({"line":line,"invoice":invoice_id,"review":old_review["proof"]}),
        Code::Conflict,
    )
    .await;
    let replacement =
        call(&c, "money.bank_confirm", json!({"line":line,"invoice":invoice_id,"review":reopened["proof"]}))
            .await;
    assert_ne!(replacement["id"], *payment_id);
    assert_eq!(replacement["fields"]["allocations"], original["fields"]["allocations"]);
    let history = call(&c, "activity.states", json!({"id":line})).await;
    let changes = history.as_array().unwrap();
    let events: Vec<_> = changes.iter().map(|change| change["event"].as_str().unwrap()).collect();
    assert_eq!(events, ["match", "unmatch", "match"]);
    assert_eq!(changes[1]["reason"], *payment_id);
    let settled = call(&c, "objects.get", json!({"id":invoice_id})).await;
    assert_eq!(settled["state"], "paid");
    assert_eq!(settled["fields"]["balance"]["minor"], 0);
    assert_eq!(settled["fields"]["number"], invoice["fields"]["number"]);
    let rendered = call(&c, "money.render", json!({"id":invoice_id})).await;
    assert!(rendered["html"].as_str().unwrap().contains(BILLING_NAME));
    assert!(rendered["html"].as_str().unwrap().contains(STREET));
    assert_contacts_absent(&rendered.to_string());
    k.shutdown().await;
}

#[tokio::test]
async fn careers_erasure_follows_the_reviewed_fee_buyer_when_the_contacts_differ() {
    let k = testkit::kernel(modules()).await;
    let c = testkit::owner(&k);
    desk_schema(&c).await;
    let buyer = customer(&c).await;
    let (candidate, desk) = client(&c, BILLING_NAME, CAREERS_EMAIL).await;
    reviewed_fee(&c, &desk, &buyer);
    call(&c, "objects.update", json!({"id":buyer,"fields":{"email":BILLING_EMAIL}})).await;
    call(&c, "careers.candidate_erase", json!({"id":candidate,"why":"Requested erasure"})).await;
    for id in [buyer, desk] {
        refuse(&c, "objects.get", json!({"id":id}), Code::NotFound).await;
    }
    assert_eq!(
        k.is_forgotten(c.workspace().unwrap(), &[BILLING_EMAIL.into(), CAREERS_EMAIL.into()], None).unwrap(),
        [true, true]
    );
    k.shutdown().await;
}
