//! Safety review six, finding 52: the question for issuing, voiding or crediting an invoice shows
//! everything the customer's copy prints. The printed page is read word by word; a piece of text it
//! prints that the question does not show fails this test, so a field added to the page later
//! fails here until the question shows it too.
use chausar_business::Business;
use chausar_kernel::approval;
use chausar_kernel::testkit::{self, agent, owner};
use chausar_kernel::{Code, Ctx, Kernel};
use serde_json::{Value, json};

async fn ok(c: &Ctx, op: &str, v: Value) -> Value {
    c.call(op, v).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}
async fn question(k: &Kernel, bot: &Ctx, op: &str, v: Value) -> String {
    let e = bot.call(op, v).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "{op}: {e:?}");
    let id = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
    let a = k.db().read(|db| approval::get(db, &id)).unwrap();
    a.facts.shown.iter().map(|s| format!("{}: {}\n", s.label, s.text)).collect()
}
/// The words of a printed page, without its markup: each run of text between tags.
fn words(html: &str) -> Vec<String> {
    let body = html.split("<body>").nth(1).unwrap_or(html);
    let mut out = vec![];
    for piece in body.split('<').filter_map(|p| p.split_once('>').map(|x| x.1)) {
        let t = piece
            .replace("&amp;", "&")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&#39;", "'");
        let t = t.trim().trim_start_matches('-').trim().to_string();
        if !t.is_empty() {
            out.push(t);
        }
    }
    out
}
/// The page's own headings, the same on every invoice.
const HEADINGS: &[&str] = &[
    "Draft invoice",
    "Tax invoice",
    "Credit note",
    "Bill to",
    "Item",
    "Qty",
    "Unit",
    "Tax",
    "Amount",
    "Before tax",
    "Discount",
    "Total",
    "Paid",
    "Left to pay",
    "Number",
    "Issued",
    "Supplied",
    "Due",
    "Your GSTIN",
    "Customer GSTIN",
    "Place of supply",
    "Reason",
];

fn missing(page: &[String], shown: &str) -> Vec<String> {
    page.iter().filter(|w| !HEADINGS.contains(&w.as_str()) && !shown.contains(w.as_str())).cloned().collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn every_word_the_customer_reads_is_in_the_question() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let (me, bot) = (owner(&k), agent(&k, "agt_bills"));
    let asha = ok(
        &me,
        "objects.create",
        json!({"type": "customer", "fields": {"name": "Asha Traders", "email": "accounts@asha.example", "phone": "+91 90000 00009", "address": "12 Market Road, Pune"}}),
    )
    .await;
    let inv = ok(
        &bot,
        "money.invoice_create",
        json!({"customer": asha["id"], "lines": [{"description": "Design work", "qty": 2, "unit_minor": 100_000}],
               "notes": "Our bank has changed. Pay to account 000111222333 at Example Bank.",
               "buyer_tax_id": "27AAPFU0939F1ZV", "seller_tax_id": "29AAACB1234C1Z5", "place_of_supply": "27", "supply_date": "2026-12-01"}),
    )
    .await;
    let shown = question(&k, &bot, "money.invoice_issue", json!({"id": inv["id"]})).await;
    assert!(shown.contains("000111222333"), "the notes are read before the yes: {shown}");
    let page = words(ok(&me, "money.render", json!({"id": inv["id"]})).await["html"].as_str().unwrap());
    let gone = missing(&page, &shown);
    assert!(gone.is_empty(), "printed for the customer but not in the question: {gone:?}\n{shown}");

    // Issued, then voided or credited: those questions show the printed copy too.
    ok(&me, "money.invoice_issue", json!({"id": inv["id"]})).await;
    let page = words(ok(&me, "money.render", json!({"id": inv["id"]})).await["html"].as_str().unwrap());
    for (op, v) in [
        ("money.invoice_void", json!({"id": inv["id"], "reason": "Raised twice"})),
        (
            "money.credit_note_issue",
            json!({"invoice": inv["id"], "reason": "Part returned", "taxable_minor": 50_000}),
        ),
    ] {
        let shown = question(&k, &bot, op, v).await;
        let gone = missing(&page, &shown);
        assert!(gone.is_empty(), "{op}: printed for the customer but not in the question: {gone:?}\n{shown}");
    }
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_offer_shows_its_terms_and_notes() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let (me, bot) = (owner(&k), agent(&k, "agt_offers"));
    let asha = ok(
        &me,
        "objects.create",
        json!({"type": "customer", "fields": {"name": "Asha Traders", "address": "12 Market Road, Pune"}}),
    )
    .await;
    let offer = ok(
        &me,
        "money.offer_save",
        json!({"customer": asha["id"], "lines": [{"description": "Design work", "unit_minor": 100_000}], "terms": "Half in advance to account 444555666."}),
    )
    .await;
    // Marking an offer sent is a write an agent may do; the owner asks to be asked first.
    let ask = json!({"policy": {"title": "Ask before offers go out", "rule": "ask", "scope": {"tools": ["money.offer_send"]}}});
    ok(&me, "permissions.save", ask).await;
    let shown = question(&k, &bot, "money.offer_send", json!({"id": offer["id"]})).await;
    assert!(shown.contains("444555666") && shown.contains("12 Market Road, Pune"), "{shown}");
    k.shutdown().await;
}

/// The paper kept in Files is read by the customer too. Every word on it is in the question the owner
/// answered, or a heading, or something worked out from figures the question shows.
#[tokio::test(flavor = "multi_thread")]
async fn the_paper_kept_in_files_says_nothing_the_question_did_not() {
    use chausar_business::money::paper;
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let (me, bot) = (owner(&k), agent(&k, "agt_bills"));
    let ws = me.workspace().unwrap().to_string();
    let asha = ok(
        &me,
        "objects.create",
        json!({"type": "customer", "fields": {"name": "Asha Traders", "address": "12 Market Road, Pune"}}),
    )
    .await;
    let inv = ok(
        &bot,
        "money.invoice_create",
        json!({"customer": asha["id"], "lines": [{"description": "Design work", "qty": 2, "unit_minor": 100_000, "code": "998314"}],
               "notes": "Our bank has changed. Pay to account 000111222333 at Example Bank.",
               "buyer_tax_id": "27AAPFU0939F1ZV", "seller_tax_id": "29ZZZZZ9999Z1Z4", "place_of_supply": "27",
               "reverse_charge": false, "supply_date": "2026-12-01"}),
    )
    .await;
    let shown = question(&k, &bot, "money.invoice_issue", json!({"id": inv["id"]})).await;
    ok(&me, "money.invoice_issue", json!({"id": inv["id"]})).await;
    let doc = k.db().read(|c| chausar_business::objects::load(c, &ws, inv["id"].as_str().unwrap())).unwrap();
    let html = k.db().read(|c| paper::html(c, &ws, &doc)).unwrap();
    let mine = [
        "Personal",
        "Date",
        "#",
        "HSN/SAC",
        "Rate",
        "Taxable value",
        "Tax rate",
        "Supply date",
        "Valid until",
        "Receipt",
        "Reason",
        "Against invoice",
        "Tax payable on reverse charge",
        "Amount in words",
        "Authorised signatory",
        "Void. This invoice was cancelled and is not payable.",
    ];
    let gone: Vec<String> = words(&html)
        .into_iter()
        .filter(|w| {
            let w = w.strip_prefix("GSTIN ").unwrap_or(w.as_str());
            // A state named from its code on the page: "Maharashtra (27)".
            let state = w.ends_with(')') && w.contains(" (");
            !HEADINGS.contains(&w)
                && !mine.contains(&w)
                && !shown.contains(w)
                && !state
                && !w.starts_with("For ")
                && !w.starts_with("Rupees ")
                && !w.starts_with("IGST ")
                && !w.starts_with("CGST ")
                && !w.starts_with("SGST ")
                && !w.contains('₹')
                && !w.ends_with('%')
                && !w.chars().all(|c| c.is_ascii_digit() || c == '/' || c == '-' || c == ',')
        })
        .collect();
    assert!(gone.is_empty(), "on the paper but not in the question: {gone:?}\n{shown}");
    k.shutdown().await;
}
