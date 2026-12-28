use base64::Engine as _;
use chausar_business::Business;
use chausar_files::FilesModule;
use chausar_kernel::{Actor, Code, Ctx, Kernel, testkit};
use chausar_server::{ServerModule, transfer};
use serde_json::{Value, json};

const NAME: &str = "Finch Instrument Works";
const STREET: &str = "44 Alder Crescent";
const CITY: &str = "Bellhaven";
const EMAIL: &str = "accounts@finch.invalid";
const PHONE: &str = "+919100003424";

async fn engine() -> Kernel {
    // Exercise Files with real storage, using the deterministic HTML fallback without a browser.
    testkit::kernel(vec![
        Box::new(Business),
        Box::new(FilesModule::default()),
        Box::new(ServerModule::default()),
    ])
    .await
}

async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

async fn customer(c: &Ctx, name: &str, street: &str) -> Value {
    call(
        c,
        "objects.create",
        json!({"type":"customer", "fields":{"name":name, "address":street, "city":CITY}}),
    )
    .await["id"]
        .clone()
}

async fn issue(c: &Ctx, customer: &Value) -> Value {
    let draft = call(
        c,
        "money.invoice_create",
        json!({"customer":customer, "lines":[{"description":"Equipment inspection", "unit_minor":10000}]}),
    )
    .await;
    call(c, "money.invoice_issue", json!({"id":draft["id"]})).await
}

async fn bytes(c: &Ctx, file: &Value) -> Vec<u8> {
    let read = call(c, "files.read", json!({"id":file["file_id"], "encoding":"base64"})).await;
    base64::engine::general_purpose::STANDARD.decode(read["base64"].as_str().unwrap()).unwrap()
}

fn has_buyer_without_contacts(html: &str) {
    assert!(html.contains(NAME) && html.contains(&format!("{STREET}, {CITY}")), "{html}");
    for unrelated in [EMAIL, PHONE, "Changed Buyer", "91 New Avenue", "Private customer note"] {
        assert!(!html.contains(unrelated), "unexpected {unrelated}: {html}");
    }
}

#[tokio::test]
async fn first_paper_after_failed_save_and_erasure_uses_issue_time_buyer() {
    let k = engine().await;
    let c = testkit::owner(&k);
    call(
        &c,
        "workspaces.update",
        json!({"id":c.workspace().unwrap(), "settings":{"address":"11 Cedar Avenue"}}),
    )
    .await;
    let buyer = customer(&c, NAME, STREET).await;
    call(
        &c,
        "objects.update",
        json!({"id":buyer,"fields":{"email":EMAIL,"phone":PHONE,"notes":"Private customer note"}}),
    )
    .await;

    let first = issue(&c, &buyer).await;
    let saved = call(&c, "money.document_file", json!({"id":first["id"]})).await;
    let original = bytes(&c, &saved).await;
    has_buyer_without_contacts(std::str::from_utf8(&original).unwrap());

    // Claim every name Files can use for the next invoice, so after_issue cannot save its paper.
    let (series, last) = first["fields"]["number"].as_str().unwrap().rsplit_once('/').unwrap();
    let next = format!("{}-{:04}", series.replace('/', "-"), last.parse::<u32>().unwrap() + 1);
    let mut paths = vec![format!("Invoices/Invoice {next}.html")];
    paths.extend((2..=5).map(|n| format!("Invoices/Invoice {next} ({n}).html")));
    for path in &paths {
        call(&c, "files.write", json!({"path":path, "text":"Already here"})).await;
    }
    let second = issue(&c, &buyer).await;
    let second_id = &second["id"];
    let err = c.call("money.document_file", json!({"id":second_id})).await.unwrap_err();
    assert_eq!(err.code, Code::Conflict);
    assert!(err.message.contains("every name"));

    call(
        &c,
        "objects.update",
        json!({"id":buyer,"fields":{"name":"Changed Buyer","address":"91 New Avenue"}}),
    )
    .await;
    let rendered = call(&c, "money.render", json!({"id":second_id})).await;
    has_buyer_without_contacts(rendered["html"].as_str().unwrap());
    call(&c, "privacy.forget", json!({"subject":buyer})).await;
    assert_eq!(c.call("objects.get", json!({"id":buyer})).await.unwrap_err().code, Code::NotFound);
    for path in paths {
        call(&c, "files.remove", json!({"path":path})).await;
    }

    let file = call(&c, "money.document_file", json!({"id":second_id})).await;
    assert_eq!(file["missing"], json!([]));
    assert_eq!(file["format"], "html");
    has_buyer_without_contacts(std::str::from_utf8(&bytes(&c, &file).await).unwrap());
    assert_eq!(call(&c, "money.render", json!({"id":second_id})).await, rendered);
    let saved_again = call(&c, "money.document_file", json!({"id":first["id"]})).await;
    assert_eq!(saved_again["file_id"], saved["file_id"]);
    assert_eq!(saved_again["sha256"], saved["sha256"]);
    assert_eq!(bytes(&c, &saved_again).await, original);

    let credit = call(
        &c,
        "money.credit_note_issue",
        json!({"invoice":second_id,"reason":"Partial return","taxable_minor":2000}),
    )
    .await;
    let html = call(&c, "money.render", json!({"id":credit["id"]})).await;
    has_buyer_without_contacts(html["html"].as_str().unwrap());
    let credit_file = call(&c, "money.document_file", json!({"id":credit["id"]})).await;
    has_buyer_without_contacts(std::str::from_utf8(&bytes(&c, &credit_file).await).unwrap());

    let payment = call(&c, "money.payment_record", json!({"invoice":second_id,"amount_minor":8000})).await;
    let receipt = call(&c, "money.document_file", json!({"id":payment["id"]})).await;
    let body = String::from_utf8(bytes(&c, &receipt).await).unwrap();
    assert!(body.contains(NAME), "{body}");
    for private in [STREET, CITY, EMAIL, PHONE, "Changed Buyer"] {
        assert!(!body.contains(private), "unexpected {private}: {body}");
    }
    assert_eq!(call(&c, "objects.get", json!({"id":second_id})).await["state"], "paid");

    let other = call(&c, "workspaces.create", json!({"kind":"business", "name":"Other business"})).await;
    let stranger = k.ctx(Actor::Owner, other["id"].as_str());
    for op in ["money.render", "money.document_file"] {
        let err = stranger.call(op, json!({"id":second_id})).await.unwrap_err();
        assert_eq!(err.code, Code::NotFound);
        assert!(!format!("{err:?}").contains(NAME));
    }
    k.shutdown().await;
}

#[tokio::test]
async fn legacy_buyer_details_are_not_reconstructed_from_the_customer() {
    let k = engine().await;
    let c = testkit::owner(&k);
    let buyer = customer(&c, NAME, STREET).await;
    let kept = issue(&c, &buyer).await;
    let unsaved = issue(&c, &buyer).await;
    let original = call(&c, "money.document_file", json!({"id":kept["id"]})).await;
    let original_bytes = bytes(&c, &original).await;

    // Model pre-v8 issuance with and without an existing Files record.
    let unsaved_id = unsaved["id"].as_str().unwrap();
    c.write(|tx| {
        tx.execute("DELETE FROM money_buyers", [])?;
        let n = tx.execute(
            "DELETE FROM objects WHERE type='document_file' AND json_extract(fields,'$.document')=?1",
            [unsaved_id],
        )?;
        assert_eq!(n, 1);
        Ok(())
    })
    .unwrap();

    for op in ["money.render", "money.document_check", "money.document_file"] {
        let err = c.call(op, json!({"id":unsaved_id})).await.unwrap_err();
        assert_eq!(err.code, Code::NotAllowedNow);
        assert!(err.message.contains("time of issue"));
        assert!(!format!("{err:?}").contains(NAME));
    }
    call(&c, "privacy.forget", json!({"subject":buyer})).await;
    let still_kept = call(&c, "money.document_file", json!({"id":kept["id"]})).await;
    assert_eq!(still_kept["sha256"], original["sha256"]);
    assert_eq!(bytes(&c, &still_kept).await, original_bytes);
    let err = c.call("money.render", json!({"id":kept["id"]})).await.unwrap_err();
    assert_eq!(err.code, Code::NotAllowedNow);
    k.shutdown().await;
}

#[tokio::test]
async fn split_receipts_only_name_an_agreed_invoice_buyer() {
    let k = engine().await;
    let c = testkit::owner(&k);
    let buyer = customer(&c, NAME, STREET).await;
    let other = customer(&c, "Heron Music", "32 Oak Crescent").await;
    let a = issue(&c, &buyer).await;
    let b = issue(&c, &buyer).await;
    let d = issue(&c, &other).await;
    for (invoice, name) in [(&b, Some(NAME)), (&d, None)] {
        let p = call(
            &c,
            "money.payment_record",
            json!({"allocations":[{"invoice":a["id"],"minor":1000},{"invoice":invoice["id"],"minor":1000}],"amount_minor":2000}),
        )
        .await;
        let file = call(&c, "money.document_file", json!({"id":p["id"]})).await;
        let html = String::from_utf8(bytes(&c, &file).await).unwrap();
        assert_eq!(html.contains(NAME), name.is_some(), "{html}");
        assert!(!html.contains("Heron Music"), "{html}");
        assert_eq!(
            file["missing"],
            if name.is_some() { json!([]) } else { json!(["Who the payment came from"]) }
        );
    }
    k.shutdown().await;
}

#[tokio::test]
async fn buyer_snapshot_travels_with_its_issued_invoice() {
    let source = engine().await;
    let from = testkit::owner(&source);
    let buyer = customer(&from, NAME, STREET).await;
    let invoice = issue(&from, &buyer).await;
    call(&from, "privacy.forget", json!({"subject":buyer})).await;
    let ws = from.workspace().unwrap();
    let export = call(&from, "transfer.export", json!({"workspace_id":ws})).await;
    let path = source
        .home()
        .root()
        .join("transfers")
        .join(format!("{}.chausar", export["file_id"].as_str().unwrap()));

    let destination = engine().await;
    let file = transfer::receive_file(&destination, &path).unwrap();
    call(&testkit::owner(&destination), "transfer.import", json!({"file_id":file})).await;
    let arrived = destination.ctx(Actor::Owner, Some(ws));
    let rendered = call(&arrived, "money.render", json!({"id":invoice["id"]})).await;
    has_buyer_without_contacts(rendered["html"].as_str().unwrap());
    assert_eq!(arrived.call("objects.get", json!({"id":buyer})).await.unwrap_err().code, Code::NotFound);
    destination.shutdown().await;
    source.shutdown().await;
}
