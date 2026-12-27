//! A file a client sends becomes proposed records that count only once a person accepted them,
//! line by line (docs/design/client-files.md). The files are the fixtures of
//! crates/files/tests/tables: a long-format settlement report, a seller's workbook, a bank
//! statement with DR and CR, and a PDF. Invented sellers and figures only.

use chausar_kernel::testkit::{self, agent, owner};
use chausar_kernel::{Actor, Code, Ctx, Kernel, Role};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::Instant;

async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}
async fn refused(c: &Ctx, op: &str, input: Value) -> chausar_kernel::Error {
    match c.call(op, input).await {
        Ok(v) => panic!("{op} ran when it should not have: {v}"),
        Err(e) => e,
    }
}

fn fixture(name: &str) -> Vec<u8> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../files/tests/tables").join(name);
    std::fs::read(p).unwrap()
}
fn b64(b: &[u8]) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            s.push(if i <= c.len() { A[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    s
}

async fn kernel() -> Kernel {
    testkit::kernel(vec![
        Box::new(chausar_business::Business),
        Box::new(chausar_files::FilesModule::default()),
    ])
    .await
}
fn member(k: &Kernel) -> Ctx {
    k.ctx(Actor::Person { device_id: "dev_1".into(), role: Role::Member }, Some(&testkit::first_workspace(k)))
}

async fn settlement_type(c: &Ctx) {
    call(
        c,
        "objects.type_save",
        json!({"name": "ss_order_settled", "title": "Settled order", "plural": "Settled orders", "title_field": "order", "fields": [
            {"key": "order", "title": "Order", "kind": "text"},
            {"key": "sku", "title": "SKU", "kind": "text"},
            {"key": "posted", "title": "Posted", "kind": "date"},
            {"key": "principal", "title": "Principal", "kind": "money"},
            {"key": "commission", "title": "Commission", "kind": "money"},
            {"key": "fba_fee", "title": "FBA fee", "kind": "money"},
            {"key": "coupon", "title": "Coupon", "kind": "money"},
            {"key": "refund", "title": "Refund", "kind": "money"},
            {"key": "client", "title": "Client", "kind": "text"},
            {"key": "month", "title": "Month", "kind": "text"},
        ]}),
    )
    .await;
}

fn settlement_layout() -> Value {
    json!({
        "type": "ss_order_settled",
        "columns": [
            {"name": "settlement-id"}, {"name": "posted-date", "field": "posted"},
            {"name": "order-id", "field": "order"}, {"name": "sku", "field": "sku"},
            {"name": "amount-type"}, {"name": "amount-description"}, {"name": "amount"}
        ],
        "key": ["order"],
        "set": ["client", "month"],
        "client_field": "client",
        "long": {
            "name_columns": ["amount-type", "amount-description"],
            "value_column": "amount",
            "fields": {
                "ItemPrice / Principal": "principal",
                "ItemFees / Commission": "commission",
                "ItemFees / FBA fee": "fba_fee",
                "Promotion / Coupon": "coupon",
                "Refund / Principal": "refund",
                "Refund / Commission": "commission"
            }
        }
    })
}

fn minor(v: &Value) -> i64 {
    v["minor"].as_i64().unwrap_or_else(|| panic!("not money: {v}"))
}

/// An agent reads the settlement report in; nothing counts until a person accepted every line.
#[tokio::test]
async fn an_agent_reads_a_settlement_report_in_and_only_a_person_makes_it_count() {
    let k = kernel().await;
    let c = owner(&k);
    let a = agent(&k, "agent_books");
    settlement_type(&c).await;
    let tsv = String::from_utf8(fixture("settlement-long.tsv")).unwrap();
    let source = json!({"text": tsv, "name": "settlement-oct.tsv"});
    let set = json!({"client": "Lotus Home Linen", "month": "2026-10"});

    let l = call(
        &a,
        "objects.layout_propose",
        json!({"name": "settlement report", "layout": settlement_layout()}),
    )
    .await;
    let lay = l["layout"]["id"].as_str().unwrap().to_string();
    assert_eq!(l["layout"]["state"], "proposed");
    // Trying keeps nothing.
    let t = call(&a, "objects.layout_try", json!({"layout": lay, "source": source, "set": set})).await;
    assert_eq!(t["state"], "would_propose", "{t}");
    assert_eq!(t["pairs"][0]["cells"].as_array().unwrap().len(), 3, "three rows make the first order");
    assert_eq!(call(&c, "objects.imports", json!({})).await["imports"], json!([]));

    let r = call(&a, "objects.import_file", json!({"layout": lay, "source": source, "set": set})).await;
    assert_eq!(r["state"], "proposed", "{r}");
    let imp = r["import"].clone();
    let id = imp["id"].as_str().unwrap();
    assert_eq!(
        (imp["lines"].as_u64(), imp["creates"].as_u64(), imp["rows"].as_u64()),
        (Some(4), Some(4), Some(11))
    );
    assert_eq!(imp["notes"]["below"][0], "Total | 2,583.80");
    assert_eq!(
        call(&c, "objects.query", json!({"type": "ss_order_settled"})).await["total"],
        0,
        "nothing counts yet"
    );

    // An agent cannot confirm the layout or accept the file, whatever a cell or a caller says.
    for (op, input) in [
        ("objects.import_accept", json!({"id": id, "seen": imp["digest"]})),
        ("objects.layout_confirm", json!({"id": lay, "hash": l["layout"]["hash"]})),
    ] {
        // Two locks, each tested alone: the engine keeps it off agents and workflows, and the
        // operation itself takes only a person, so nothing else that reaches it (the house's own
        // jobs, a check) can accept either.
        let e = refused(&a, op, input.clone()).await;
        assert_eq!(e.code, Code::Denied, "{op}: {e:?}");
        assert!(e.message.contains("only available to the owner"), "{op}: {e:?}");
        let house = k.ctx(Actor::system("workflows"), Some(&testkit::first_workspace(&k)));
        let e = refused(&house, op, input).await;
        assert_eq!(e.code, Code::Denied, "{op}: {e:?}");
        assert!(e.message.starts_with("Only a person can"), "{op}: {e:?}");
    }
    let e = refused(&a, "objects.import_decline", json!({"id": id})).await;
    assert!(e.message.contains("only available to the owner"), "{e:?}");
    assert_eq!(call(&c, "objects.query", json!({"type": "ss_order_settled"})).await["total"], 0);

    // The person sees every line beside the rows it comes from.
    let seen = call(&c, "objects.import_lines", json!({"id": id})).await;
    assert_eq!(seen["total"], 4);
    let first = &seen["lines"][0];
    assert_eq!(first["rows"], json!([5, 6, 7]));
    assert_eq!(first["cells"][1]["amount-description"], "Commission");
    assert_eq!(minor(&first["fields"]["principal"]), 125_000);
    assert_eq!(minor(&first["fields"]["commission"]), -18_750);
    assert_eq!(minor(&seen["lines"][3]["fields"]["refund"]), -125_000);
    assert_eq!(minor(&seen["lines"][3]["fields"]["commission"]), 15_000, "a refunded commission comes back");

    // What was shown is what counts: another digest is refused.
    let e = refused(&c, "objects.import_accept", json!({"id": id, "seen": "0".repeat(64)})).await;
    assert_eq!(e.code, Code::Conflict);
    let done = call(&c, "objects.import_accept", json!({"id": id, "seen": imp["digest"]})).await;
    assert_eq!(done["state"], "accepted");
    assert_eq!(done["layout_state"], "confirmed", "accepting confirmed the layout it was read with");
    let rows = call(
        &c,
        "objects.query",
        json!({"type": "ss_order_settled", "sort": [{"field": "order", "dir": "asc"}]}),
    )
    .await;
    assert_eq!(rows["total"], 4);
    assert_eq!(rows["rows"][0]["fields"]["client"], "Lotus Home Linen");
    assert_eq!(rows["rows"][0]["fields"]["posted"], "2026-10-01");
    // Every record knows the file and the rows it came from.
    let h = call(&c, "objects.history", json!({"id": rows["rows"][0]["id"]})).await;
    assert!(h.to_string().contains(&format!("import:{id}:rows 5, 6, 7")), "{h}");

    // The same file again doubles nothing.
    let again =
        call(&a, "objects.import_file", json!({"layout": "settlement report", "source": source, "set": set}))
            .await;
    assert_eq!(again["state"], "repeat");
    assert_eq!(again["import"]["id"], id);
    assert_eq!(call(&c, "objects.query", json!({"type": "ss_order_settled"})).await["total"], 4);
}

/// A different file with an order already on file: refused by the layout's rule, or skipped, and
/// two waiting files with the same orders cannot both count.
#[tokio::test]
async fn orders_already_on_file_are_never_counted_twice() {
    let k = kernel().await;
    let c = owner(&k);
    settlement_type(&c).await;
    let mut l = settlement_layout();
    let lay = call(&c, "objects.layout_propose", json!({"name": "settlement", "layout": l})).await;
    let lay_id = lay["layout"]["id"].as_str().unwrap().to_string();
    call(&c, "objects.layout_confirm", json!({"id": lay_id, "hash": lay["layout"]["hash"]})).await;
    let tsv = String::from_utf8(fixture("settlement-long.tsv")).unwrap();
    let set = json!({"client": "Lotus Home Linen", "month": "2026-10"});
    let first =
        call(&c, "objects.import_file", json!({"layout": "settlement", "source": {"text": tsv}, "set": set}))
            .await;
    // The same orders in another file (one note line changed), read while the first still waits.
    let other = tsv.replace("Period\t2026-10-01", "Period:\t2026-10-01");
    let second = call(
        &c,
        "objects.import_file",
        json!({"layout": "settlement", "source": {"text": other}, "set": set}),
    )
    .await;
    assert_eq!(second["state"], "proposed");
    call(
        &c,
        "objects.import_accept",
        json!({"id": first["import"]["id"], "seen": first["import"]["digest"]}),
    )
    .await;
    let e = refused(
        &c,
        "objects.import_accept",
        json!({"id": second["import"]["id"], "seen": second["import"]["digest"]}),
    )
    .await;
    assert_eq!(e.code, Code::Conflict, "{e:?}");
    assert!(e.message.contains("changed since this file was read"), "{}", e.message);
    assert_eq!(call(&c, "objects.query", json!({"type": "ss_order_settled"})).await["total"], 4);
    call(&c, "objects.import_decline", json!({"id": second["import"]["id"]})).await;
    // Read again now: the layout refuses orders on file, with each row named.
    let third = call(
        &c,
        "objects.import_file",
        json!({"layout": "settlement", "source": {"text": other}, "set": set}),
    )
    .await;
    assert_eq!(third["state"], "refused");
    assert!(third["problems"][0]["message"].as_str().unwrap().contains("already on file"), "{third}");
    // With "skip" they are left out and counted, and nothing is proposed twice.
    l["on_existing"] = json!("skip");
    let v2 = call(&c, "objects.layout_propose", json!({"name": "settlement", "layout": l})).await;
    let fourth = call(
        &c,
        "objects.import_file",
        json!({"layout": v2["layout"]["id"], "source": {"text": other}, "set": set}),
    )
    .await;
    assert_eq!(fourth["state"], "proposed");
    assert_eq!((fourth["import"]["lines"].as_u64(), fourth["skipped"].as_u64()), (Some(0), Some(4)));
}

/// A seller's workbook: the sheet chosen by the layout, notes above, real dates, a formula's
/// stored value marked, totals below.
#[tokio::test]
async fn a_workbook_becomes_proposed_records_with_its_formulas_said() {
    let k = kernel().await;
    let c = owner(&k);
    call(
        &c,
        "objects.type_save",
        json!({"name": "ss_payment_line", "title": "Payment line", "plural": "Payment lines", "title_field": "order", "fields": [
            {"key": "day", "title": "Day", "kind": "date"},
            {"key": "order", "title": "Order", "kind": "text"},
            {"key": "kind", "title": "Kind", "kind": "text"},
            {"key": "what", "title": "What", "kind": "text"},
            {"key": "amount", "title": "Amount", "kind": "money"},
            {"key": "note", "title": "Note", "kind": "text"},
        ]}),
    )
    .await;
    let layout = json!({"type": "ss_payment_line", "sheet": "Transactions", "dates": "dmy", "columns": [
        {"name": "Date", "field": "day"}, {"name": "Order ID", "field": "order"}, {"name": "Type", "field": "kind"},
        {"name": "Description", "field": "what"}, {"name": "Amount", "field": "amount"}, {"name": "Note", "field": "note"}
    ]});
    let lay =
        call(&c, "objects.layout_propose", json!({"name": "payments workbook", "layout": layout})).await;
    let src = json!({"base64": b64(&fixture("seller-workbook.xlsx")), "name": "payments.xlsx"});
    let r = call(&c, "objects.import_file", json!({"layout": lay["layout"]["id"], "source": src})).await;
    assert_eq!(r["state"], "proposed", "{r}");
    assert_eq!(r["file"]["sheet"], "Transactions");
    assert_eq!(r["formula_count"], 1, "{r}");
    let seen = call(&c, "objects.import_lines", json!({"id": r["import"]["id"]})).await;
    let lines = seen["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 6, "{seen}");
    // A cell written like a formula is only text.
    assert!(
        lines.iter().any(|l| l["fields"]["note"].as_str().is_some_and(|n| n.starts_with("=HYPERLINK"))),
        "{seen}"
    );
    assert_eq!(c.call("objects.query", json!({"type": "ss_payment_line"})).await.unwrap()["total"], 0);
}

/// A bank statement says the sign twice over (parentheses, DR and CR); a PDF report; a date that
/// could be read two ways is refused until the layout says which comes first.
#[tokio::test]
async fn a_bank_statement_and_a_pdf_keep_every_sign_and_an_unclear_date_is_refused() {
    let k = kernel().await;
    let c = owner(&k);
    call(
        &c,
        "objects.type_save",
        json!({"name": "ss_bank", "title": "Bank line", "plural": "Bank lines", "title_field": "what", "fields": [
            {"key": "day", "title": "Day", "kind": "date"},
            {"key": "what", "title": "What", "kind": "text"},
            {"key": "ref", "title": "Reference", "kind": "text"},
            {"key": "amount", "title": "Amount", "kind": "money"},
            {"key": "marked", "title": "Marked", "kind": "money"},
        ]}),
    )
    .await;
    let mut layout = json!({"type": "ss_bank", "amounts": "dr_out", "key": ["ref"], "columns": [
        {"name": "Txn Date", "field": "day"}, {"name": "Narration", "field": "what"}, {"name": "Ref No", "field": "ref"},
        {"name": "Amount", "field": "amount", "amounts": "plain"}, {"name": "Dr/Cr Amount", "field": "marked"}, {"name": "Balance"}
    ]});
    let src = json!({"text": String::from_utf8(fixture("bank-statement.csv")).unwrap()});
    let lay = call(&c, "objects.layout_propose", json!({"name": "bank", "layout": layout})).await;
    let r = call(&c, "objects.import_file", json!({"layout": lay["layout"]["id"], "source": src})).await;
    assert_eq!(r["state"], "refused");
    let p = &r["problems"][0];
    assert_eq!((p["row"].as_u64(), p["column"].as_str()), (Some(6), Some("Txn Date")), "{r}");
    assert!(p["message"].as_str().unwrap().contains("could be read two ways"), "{p}");
    assert!(c.call("objects.imports", json!({})).await.unwrap()["imports"].as_array().unwrap().is_empty());

    layout["dates"] = json!("dmy");
    let lay = call(&c, "objects.layout_propose", json!({"name": "bank", "layout": layout})).await;
    let r = call(&c, "objects.import_file", json!({"layout": lay["layout"]["id"], "source": src})).await;
    assert_eq!(r["state"], "proposed", "{r}");
    let seen = call(&c, "objects.import_lines", json!({"id": r["import"]["id"]})).await;
    let got: Vec<(String, i64, i64)> = seen["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| {
            (
                l["fields"]["day"].as_str().unwrap().into(),
                minor(&l["fields"]["amount"]),
                minor(&l["fields"]["marked"]),
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            ("2026-11-03".into(), 125_000, 125_000),
            ("2026-11-04".into(), -50_000, -50_000),
            ("2026-11-05".into(), -8_050, -8_050),
            ("2026-11-19".into(), 98_000, 98_000)
        ]
    );

    // The PDF payout statement, read from where its letters stand.
    call(
        &c,
        "objects.type_save",
        json!({"name": "ss_payout", "title": "Payout line", "plural": "Payout lines", "title_field": "order", "fields": [
            {"key": "day", "title": "Day", "kind": "date"}, {"key": "order", "title": "Order", "kind": "text"},
            {"key": "kind", "title": "Kind", "kind": "text"}, {"key": "what", "title": "What", "kind": "text"},
            {"key": "amount", "title": "Amount", "kind": "money"},
        ]}),
    )
    .await;
    let lay = call(&c, "objects.layout_propose", json!({"name": "payout pdf", "layout": {"type": "ss_payout", "dates": "dmy", "columns": [
        {"name": "Date", "field": "day"}, {"name": "Order ID", "field": "order"}, {"name": "Type", "field": "kind"},
        {"name": "Description", "field": "what"}, {"name": "Amount", "field": "amount"}
    ]}})).await;
    let r = call(&c, "objects.import_file", json!({"layout": lay["layout"]["id"], "source": {"base64": b64(&fixture("payout.pdf")), "name": "payout.pdf"}})).await;
    assert_eq!(r["state"], "proposed", "{r}");
    assert_eq!(r["import"]["format"], "pdf");
    assert_eq!(r["import"]["notes"]["between"][0], "Page 1 of 2");
    let seen = call(&c, "objects.import_lines", json!({"id": r["import"]["id"]})).await;
    let sum: i64 = seen["lines"].as_array().unwrap().iter().map(|l| minor(&l["fields"]["amount"])).sum();
    assert_eq!(sum, 228_765, "the lines add up to the report's own total");
    // A PDF row that cannot be put into columns is refused, never shifted.
    let e = refused(
        &c,
        "objects.import_file",
        json!({"layout": lay["layout"]["id"], "source": {"base64": b64(&fixture("payout-gap.pdf"))}}),
    )
    .await;
    assert!(e.message.contains("cannot be told apart for certain"), "{e:?}");
}

/// A file whose columns changed is refused with words saying what changed; a teammate may accept;
/// a declined file may be read again.
#[tokio::test]
async fn changed_columns_are_named_and_a_teammate_may_decide() {
    let k = kernel().await;
    let c = owner(&k);
    settlement_type(&c).await;
    let lay =
        call(&c, "objects.layout_propose", json!({"name": "settlement", "layout": settlement_layout()}))
            .await;
    let lay_id = lay["layout"]["id"].as_str().unwrap();
    let tsv = String::from_utf8(fixture("settlement-long.tsv")).unwrap();
    let set = json!({"client": "Lotus Home Linen", "month": "2026-10"});
    let renamed = tsv.replace("\tsku\t", "\tseller-sku\t");
    let r =
        call(&c, "objects.import_file", json!({"layout": lay_id, "source": {"text": renamed}, "set": set}))
            .await;
    assert_eq!(r["state"], "refused");
    let words = r["problems"].to_string();
    assert!(words.contains("sku") && words.contains("seller-sku"), "{words}");
    // A kind of amount the layout does not know refuses the file rather than going somewhere.
    let odd = tsv.replace("Promotion\tCoupon", "Promotion\tLightning deal");
    let r =
        call(&c, "objects.import_file", json!({"layout": lay_id, "source": {"text": odd}, "set": set})).await;
    assert_eq!(r["state"], "refused");
    assert!(r["problems"].to_string().contains("Lightning deal"), "{r}");

    let r =
        call(&c, "objects.import_file", json!({"layout": lay_id, "source": {"text": tsv}, "set": set})).await;
    let m = member(&k);
    call(&m, "objects.import_decline", json!({"id": r["import"]["id"]})).await;
    let r =
        call(&c, "objects.import_file", json!({"layout": lay_id, "source": {"text": tsv}, "set": set})).await;
    assert_eq!(r["state"], "proposed", "a declined file may be read again");
    let done =
        call(&m, "objects.import_accept", json!({"id": r["import"]["id"], "seen": r["import"]["digest"]}))
            .await;
    assert_eq!(done["state"], "accepted");
    assert_eq!(call(&c, "objects.query", json!({"type": "ss_order_settled"})).await["total"], 4);
}

/// 50,000 rows: read, proposed and accepted whole, timed. Run with `--ignored --nocapture`.
#[tokio::test]
#[ignore = "takes a while; run by hand for the figures"]
async fn fifty_thousand_rows_are_proposed_and_accepted_whole() {
    let k = kernel().await;
    let c = owner(&k);
    settlement_type(&c).await;
    let mut tsv =
        String::from("settlement-id\tposted-date\torder-id\tsku\tamount-type\tamount-description\tamount\n");
    for i in 0..25_000 {
        tsv += &format!(
            "1\t2026-10-01\t402-{i:07}\tSKU-{}\tItemPrice\tPrincipal\t{}.00\n",
            i % 40,
            100 + i % 900
        );
        tsv += &format!(
            "1\t2026-10-01\t402-{i:07}\tSKU-{}\tItemFees\tCommission\t-{}.50\n",
            i % 40,
            10 + i % 90
        );
    }
    let set = json!({"client": "Lotus Home Linen", "month": "2026-10"});
    let lay =
        call(&c, "objects.layout_propose", json!({"name": "settlement", "layout": settlement_layout()}))
            .await;
    let t = Instant::now();
    let r = call(
        &c,
        "objects.import_file",
        json!({"layout": lay["layout"]["id"], "source": {"text": tsv}, "set": set}),
    )
    .await;
    let read = t.elapsed();
    assert_eq!(r["import"]["lines"], 25_000, "{}", r["problems"]);
    let t = Instant::now();
    call(&c, "objects.import_accept", json!({"id": r["import"]["id"], "seen": r["import"]["digest"]})).await;
    let accepted = t.elapsed();
    let sum = call(&c, "objects.query", json!({"type": "ss_order_settled", "group_by": [{"field": "client"}], "measures": [{"fn": "sum", "field": "principal", "as": "p"}, {"fn": "count", "as": "n"}]})).await;
    eprintln!("50,000 rows: read and proposed in {read:?}, accepted in {accepted:?}; {sum}");
    assert_eq!(sum["groups"][0]["measures"]["n"], 25_000);
}

/// A file of 5,000 orders accepted starts a "record added" workflow once, for the file, and the
/// question before accepting names it. Records typed one by one still start it each time.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_accepted_starts_a_workflow_once_not_once_per_record() {
    let k = testkit::kernel(vec![
        Box::new(chausar_business::Business),
        Box::new(chausar_files::FilesModule::default()),
        Box::new(chausar_workflows::Workflows),
    ])
    .await;
    let c = owner(&k);
    settlement_type(&c).await;
    let flow = json!({
        "nodes": [
            {"id": "start", "kind": "trigger", "config": {"on": "object", "type": "ss_order_settled"}},
            {"id": "end", "kind": "end", "config": {"result": {"n": "{{ trigger.batch.count }}"}}}
        ],
        "edges": [{"from": "start", "to": "end"}],
    });
    let wf = call(&c, "workflows.save", json!({"title": "New settled orders", "definition": flow})).await;
    call(&c, "workflows.publish", json!({"id": wf["id"]})).await;

    let mut tsv =
        String::from("settlement-id\tposted-date\torder-id\tsku\tamount-type\tamount-description\tamount\n");
    for i in 0..5_000 {
        tsv += &format!("1\t2026-10-01\t402-{i:07}\tSKU-1\tItemPrice\tPrincipal\t{}.00\n", 100 + i % 900);
    }
    let set = json!({"client": "Lotus Home Linen", "month": "2026-10"});
    let lay =
        call(&c, "objects.layout_propose", json!({"name": "settlement", "layout": settlement_layout()}))
            .await;
    let r = call(
        &c,
        "objects.import_file",
        json!({"layout": lay["layout"]["id"], "source": {"text": tsv}, "set": set}),
    )
    .await;
    assert_eq!(r["import"]["lines"], 5_000, "{}", r["problems"]);
    // What the question before accepting shows.
    let will =
        call(&c, "workflows.started_by_file", json!({"object_type": "ss_order_settled", "created": true}))
            .await;
    assert_eq!(will.as_array().unwrap().len(), 1, "{will}");
    assert_eq!(will[0]["title"], "New settled orders");

    call(&c, "objects.import_accept", json!({"id": r["import"]["id"], "seen": r["import"]["digest"]})).await;
    let runs = settle(&k).await;
    assert_eq!(runs.len(), 1, "one run for the file, not one per record: {runs:?}");
    let (state, output) = &runs[0];
    assert_eq!(state, "done");
    assert_eq!(output["n"], 5_000, "{output}");
    let skipped: i64 = k
        .db()
        .read(|db| {
            Ok(db.query_row("SELECT count(*) FROM workflow_fires WHERE run_id IS NULL", [], |r| r.get(0))?)
        })
        .unwrap();
    assert_eq!(skipped, 0, "nothing was left out as too many at once");

    // One record typed in still starts it, as before.
    let one = json!({"type": "ss_order_settled", "fields": {"order": "402-9999999"}});
    call(&c, "objects.create", one).await;
    assert_eq!(settle(&k).await.len(), 2);
}

/// Waits until no workflow is waiting to start, then lists the runs with their output.
async fn settle(k: &Kernel) -> Vec<(String, Value)> {
    // The workflow subscriber may still be reading thousands of object events before reaching
    // the batch. An empty jobs table is not evidence it has seen the import yet.
    let through: i64 = k
        .db()
        .read(|db| Ok(db.query_row("SELECT coalesce(max(seq), 0) FROM events", [], |row| row.get(0))?))
        .unwrap();
    for _ in 0..240 {
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        let (busy, runs): (i64, Vec<(String, Value)>) = k
            .db()
            .read(|db| {
                let busy = db.query_row(
                    "SELECT (NOT EXISTS (SELECT 1 FROM event_cursors WHERE name='workflows' AND seq>=?1))
                         OR EXISTS (SELECT 1 FROM jobs WHERE kind='workflows.fire'
                                    AND state IN ('queued','running','waiting'))",
                    [through],
                    |r| r.get(0),
                )?;
                let mut q = db.prepare(
                    "SELECT state, coalesce(output,'null') FROM workflow_runs ORDER BY created_at",
                )?;
                let runs = q
                    .query_map([], |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            serde_json::from_str(&r.get::<_, String>(1)?).unwrap_or(Value::Null),
                        ))
                    })?
                    .collect::<Result<Vec<_>, _>>()?;
                Ok((busy, runs))
            })
            .unwrap();
        let done = runs.iter().all(|(s, _)| s != "queued" && s != "running");
        if busy == 0 && done {
            return runs;
        }
    }
    let seen: Vec<(String, String, i64)> = k
        .db()
        .read(|db| {
            let mut q = db.prepare("SELECT kind, state, count(*) FROM jobs GROUP BY 1, 2 UNION ALL SELECT 'run', state, count(*) FROM workflow_runs GROUP BY 2")?;
            Ok(q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<Vec<_>, _>>()?)
        })
        .unwrap();
    panic!("workflows did not settle: {seen:?}");
}
