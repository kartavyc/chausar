//! An issued document as a file: made once, the same every time, with DRAFT on a draft, and what the
//! record lacks listed first. The whole engine, so Files and the browser are the real ones.
use chausar_kernel::testkit::{self, owner};
use serde_json::{Value, json};

async fn call(c: &chausar_kernel::Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

#[tokio::test(flavor = "multi_thread")]
async fn an_issued_invoice_is_one_file_and_a_draft_says_so() {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let c = owner(&k);
    let cust = call(
        &c,
        "objects.create",
        json!({"type": "customer", "fields": {"name": "आशा ट्रेडर्स", "city": "Pune"}}),
    )
    .await;
    let inv = call(
        &c,
        "money.invoice_create",
        json!({"customer": cust["id"], "lines": [{"description": "Website build, ₹ work", "unit_minor": 249_900, "tax_bps": 1800, "code": "998314"}], "tax_treatment": "cgst_sgst",
               "place_of_supply": "Maharashtra", "reverse_charge": false}),
    )
    .await;
    // Before issuing: what the paper lacks is listed, and a draft gives a file marked DRAFT.
    let check = call(&c, "money.document_check", json!({"id": inv["id"]})).await;
    assert_eq!(check["issued"], false);
    let lack: Vec<&str> = check["missing"].as_array().unwrap().iter().map(|m| m.as_str().unwrap()).collect();
    assert!(lack.iter().any(|m| m.contains("GSTIN")), "{lack:?}");
    assert!(lack.iter().any(|m| m.contains("business address")), "{lack:?}");
    let draft = call(&c, "money.document_file", json!({"id": inv["id"]})).await;
    assert_eq!(draft["draft"], true);
    assert!(draft["path"].as_str().unwrap().starts_with("Invoices/Drafts/"), "{draft}");

    call(&c, "money.invoice_issue", json!({"id": inv["id"]})).await;
    let a = call(&c, "money.document_file", json!({"id": inv["id"]})).await;
    let b = call(&c, "money.document_file", json!({"id": inv["id"]})).await;
    assert_eq!(a["draft"], false);
    assert_eq!(
        (&a["file_id"], &a["sha256"], &a["path"]),
        (&b["file_id"], &b["sha256"], &b["path"]),
        "made once"
    );
    let fmt = a["format"].as_str().unwrap();
    assert!(matches!(fmt, "pdf" | "html"));
    if fmt == "html" {
        assert!(a["note"].as_str().unwrap().contains("no browser"), "said in words: {a}");
    }
    // The bytes in Files are the ones the hash names.
    let read = call(&c, "files.read", json!({"id": a["file_id"], "encoding": "base64"})).await;
    assert!(read.to_string().len() > 100, "{read}");
    // It cannot be put in the trash; and one that was deleted behind Files' back comes back as the same file.
    assert!(c.call("files.remove", json!({"path": a["path"]})).await.is_err());
    let back = call(&c, "money.document_file", json!({"id": inv["id"]})).await;
    assert_eq!(back["file_id"], a["file_id"]);
    // Only what has paper is asked for.
    assert!(c.call("money.document_file", json!({"id": cust["id"]})).await.is_err());
}

async fn issued_invoice(c: &chausar_kernel::Ctx, name: &str, descr: &str, lines: usize) -> Value {
    let cust = call(c, "objects.create", json!({"type": "customer", "fields": {"name": name, "address": "14 Station Road, Shivajinagar", "city": "Pune"}})).await;
    let rows: Vec<Value> = (0..lines)
        .map(|i| json!({"description": format!("{descr} {i}"), "unit_minor": 249_900 + i as i64, "tax_bps": 1800, "code": "998314"}))
        .collect();
    let inv = call(
        c,
        "money.invoice_create",
        json!({"customer": cust["id"], "lines": rows, "tax_treatment": "igst", "place_of_supply": "27",
               "reverse_charge": false, "seller_tax_id": "29ZZZZZ9999Z1Z4", "buyer_tax_id": "27AAPFU0939F1ZV"}),
    )
    .await;
    call(c, "money.invoice_issue", json!({"id": inv["id"]})).await;
    inv
}

#[tokio::test(flavor = "multi_thread")]
async fn issuing_puts_the_paper_in_files_where_it_cannot_be_changed_or_thrown_away() {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let c = owner(&k);
    call(
        &c,
        "workspaces.update",
        json!({"id": c.workspace().unwrap(), "settings": {"address": "3 Mill Lane, Pune 411001"}}),
    )
    .await;
    let inv = issued_invoice(&c, "आशा ट्रेडर्स", "Website build", 3).await;
    // Nobody asked for the file: issuing made it.
    let a = call(&c, "money.document_file", json!({"id": inv["id"]})).await;
    assert_eq!(a["draft"], false);
    let path = a["path"].as_str().unwrap().to_string();
    assert!(path.starts_with("Invoices/") && !path.contains("Drafts"), "{path}");
    let listed = call(&c, "files.list", json!({"path": "Invoices"})).await;
    assert_eq!(
        listed.as_array().map(|v| v
            .iter()
            .filter(|f| f["name"].as_str().is_some_and(|n| n.starts_with("Invoice")))
            .count()),
        Some(1),
        "{listed}"
    );
    // It does not go in the trash, is not written over and is not moved.
    let e = c.call("files.remove", json!({"path": path})).await.unwrap_err();
    assert!(e.message.contains("kept exactly as it was issued"), "{}", e.message);
    let e = c.call("files.write", json!({"path": path, "text": "changed"})).await.unwrap_err();
    assert!(e.message.contains("kept exactly as it was issued"), "{}", e.message);
    let e = c.call("files.move", json!({"from": path, "to": "Elsewhere/x.pdf"})).await.unwrap_err();
    assert!(e.message.contains("kept exactly as it was issued"), "{}", e.message);
    let e = c.call("files.remove", json!({"path": "Invoices"})).await.unwrap_err();
    assert!(e.message.contains("kept exactly as it was issued"), "{}", e.message);
    // Unchanged after all that: same bytes, same hash.
    let again = call(&c, "money.document_file", json!({"id": inv["id"]})).await;
    assert_eq!(
        (&again["file_id"], &again["sha256"], &again["note"]),
        (&a["file_id"], &a["sha256"], &Value::Null)
    );
    // A credit note gets its own file the same way.
    let cn = call(
        &c,
        "money.credit_note_issue",
        json!({"invoice": inv["id"], "reason": "Work was not done", "taxable_minor": 100_000}),
    )
    .await;
    let b = call(&c, "money.document_file", json!({"id": cn["id"]})).await;
    assert_ne!(b["file_id"], a["file_id"]);
    assert!(b["path"].as_str().unwrap().starts_with("Invoices/Credit note"), "{b}");
    // A file that is not an invoice's goes where the owner likes.
    call(&c, "files.write", json!({"path": "Notes/a.txt", "text": "x"})).await;
    call(&c, "files.remove", json!({"path": "Notes/a.txt"})).await;
}

/// Papers with a short name, a long one and many lines, for a person to look at. Set
/// `CHAUSAR_PAPER_DUMP` to a folder to have the files written there.
#[tokio::test(flavor = "multi_thread")]
async fn papers_of_every_size_are_made() {
    use base64::Engine as _;
    let k = testkit::kernel(chausar_engine::modules()).await;
    let c = owner(&k);
    call(
        &c,
        "workspaces.update",
        json!({"id": c.workspace().unwrap(), "settings": {"address": "3 Mill Lane, Pune 411001"}}),
    )
    .await;
    let long = "Annual maintenance and support of the customer's warehouse management software including on-site visits, remote monitoring and quarterly reviews of reports";
    let cases = [
        ("Ravi", "Setup", 1usize),
        ("आशा ट्रेडर्स एंड संस प्राइवेट लिमिटेड, पुणे", "वेबसाइट का काम", 4),
        ("Kulkarni Brothers Hardware and Building Material Suppliers Private Limited", long, 60),
    ];
    for (i, (name, descr, lines)) in cases.into_iter().enumerate() {
        let inv = issued_invoice(&c, name, descr, lines).await;
        let f = call(&c, "money.document_file", json!({"id": inv["id"]})).await;
        let read = call(&c, "files.read", json!({"id": f["file_id"], "encoding": "base64"})).await;
        let bytes =
            base64::engine::general_purpose::STANDARD.decode(read["base64"].as_str().unwrap()).unwrap();
        if f["format"] == "pdf" {
            assert!(bytes.starts_with(b"%PDF"), "a PDF");
        }
        if let Ok(dir) = std::env::var("CHAUSAR_PAPER_DUMP") {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(format!("{dir}/paper-{i}.{}", f["format"].as_str().unwrap()), &bytes).unwrap();
        }
        if i == 1 {
            let cn = call(&c, "money.credit_note_issue", json!({"invoice": inv["id"], "reason": "Two pages were not delivered", "taxable_minor": 300_000})).await;
            let f = call(&c, "money.document_file", json!({"id": cn["id"]})).await;
            assert_eq!(f["draft"], false, "{f}");
            if let Ok(dir) = std::env::var("CHAUSAR_PAPER_DUMP") {
                let read = call(&c, "files.read", json!({"id": f["file_id"], "encoding": "base64"})).await;
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(read["base64"].as_str().unwrap())
                    .unwrap();
                std::fs::write(format!("{dir}/paper-credit.pdf"), &bytes).unwrap();
            }
        }
    }
}

// ---- Names that are taken, a record that was never made, and two callers at once ----

/// The number that the next invoice will get, read from the last one: `INV-0004` gives `INV-0005`.
async fn number_after(c: &chausar_kernel::Ctx, inv: &Value) -> String {
    let o = call(c, "objects.get", json!({"id": inv["id"]})).await;
    let n = o["fields"]["number"].as_str().unwrap().to_string();
    let digits = n.len() - n.trim_end_matches(|ch: char| ch.is_ascii_digit()).len();
    let (head, tail) = n.split_at(n.len() - digits);
    format!("{head}{:0width$}", tail.parse::<u64>().unwrap() + 1, width = digits).replace('/', "-")
}

async fn put(c: &chausar_kernel::Ctx, path: &str, text: &str) {
    call(c, "files.write", json!({"path": path, "text": text})).await;
}

async fn records_of(c: &chausar_kernel::Ctx, doc: &Value) -> Vec<Value> {
    let q = call(c, "objects.query", json!({"type": "document_file", "limit": 100})).await;
    q["rows"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|o| o["fields"]["document"] == *doc)
        .collect()
}

async fn invoices_folder(c: &chausar_kernel::Ctx) -> Vec<String> {
    let l = call(c, "files.list", json!({"path": "Invoices"})).await;
    l.as_array()
        .unwrap()
        .iter()
        .filter_map(|f| f["name"].as_str().map(str::to_string))
        .filter(|n| n.starts_with("Invoice"))
        .collect()
}

async fn within<T>(what: &str, f: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(std::time::Duration::from_secs(120), f)
        .await
        .unwrap_or_else(|_| panic!("{what} did not finish: it is looping"))
}

/// Somebody put another file where the invoice's paper goes before it was issued. That file is not ours,
/// whatever its bytes, so the paper takes the next free name and the stranger's file is left as it was.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_already_at_the_name_is_left_alone_and_the_paper_takes_the_next_name() {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let c = owner(&k);
    call(
        &c,
        "workspaces.update",
        json!({"id": c.workspace().unwrap(), "settings": {"address": "3 Mill Lane, Pune 411001"}}),
    )
    .await;
    let first = issued_invoice(&c, "Ravi", "Setup", 1).await;
    let next = number_after(&c, &first).await;
    for ext in ["pdf", "html"] {
        put(&c, &format!("Invoices/Invoice {next}.{ext}"), "not the paper").await;
    }
    let second = within("issuing", issued_invoice(&c, "Asha", "Setup", 1)).await;
    assert_eq!(
        next,
        call(&c, "objects.get", json!({"id": second["id"]})).await["fields"]["number"]
            .as_str()
            .unwrap()
            .replace('/', "-")
    );
    let f = within("the paper", c.call("money.document_file", json!({"id": second["id"]}))).await.unwrap();
    let path = f["path"].as_str().unwrap();
    assert!(path.contains(&format!("Invoice {next} (2).")), "{path}");
    let ext = f["format"].as_str().unwrap();
    // The stranger's file is as it was, and not named by any record.
    let theirs = call(
        &c,
        "files.read",
        json!({"path": format!("Invoices/Invoice {next}.{ext}"), "encoding": "base64"}),
    )
    .await;
    assert_eq!(theirs["base64"], "bm90IHRoZSBwYXBlcg==", "{theirs}");
    let rec = records_of(&c, &second["id"]).await;
    assert_eq!(rec.len(), 1, "{rec:?}");
    assert_eq!(rec[0]["fields"]["path"], f["path"]);
    // And it is the same file when asked again.
    let again = call(&c, "money.document_file", json!({"id": second["id"]})).await;
    assert_eq!(again["file_id"], f["file_id"]);
}

/// The engine stopped between writing the file and making the record: a file is there, no record names it.
/// It is not taken over (its bytes are not ours to vouch for); the paper goes under the next name.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_with_no_record_is_not_taken_over() {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let c = owner(&k);
    call(
        &c,
        "workspaces.update",
        json!({"id": c.workspace().unwrap(), "settings": {"address": "3 Mill Lane, Pune 411001"}}),
    )
    .await;
    let inv = issued_invoice(&c, "Ravi", "Setup", 1).await;
    let made = call(&c, "money.document_file", json!({"id": inv["id"]})).await;
    // The record is lost, as if the engine had stopped before it was made.
    let doc = inv["id"].clone();
    for r in records_of(&c, &doc).await {
        let id = r["id"].as_str().unwrap().to_string();
        c.write(|tx| Ok(tx.execute("DELETE FROM objects WHERE id=?1", [&id])?)).unwrap();
    }
    assert!(records_of(&c, &doc).await.is_empty());
    let f = within("the paper", c.call("money.document_file", json!({"id": inv["id"]}))).await.unwrap();
    assert_ne!(f["file_id"], made["file_id"], "the old file is not vouched for");
    assert!(f["path"].as_str().unwrap().contains(" (2)."), "{f}");
    assert_eq!(records_of(&c, &doc).await.len(), 1);
    // The old file is still there, untouched.
    assert!(invoices_folder(&c).await.len() >= 2);
}

/// Every name that could be used is taken: the answer is a clear error, not a loop.
#[tokio::test(flavor = "multi_thread")]
async fn when_every_name_is_taken_it_gives_up_in_words() {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let c = owner(&k);
    call(
        &c,
        "workspaces.update",
        json!({"id": c.workspace().unwrap(), "settings": {"address": "3 Mill Lane, Pune 411001"}}),
    )
    .await;
    let first = issued_invoice(&c, "Ravi", "Setup", 1).await;
    let next = number_after(&c, &first).await;
    for ext in ["pdf", "html"] {
        put(&c, &format!("Invoices/Invoice {next}.{ext}"), "x").await;
        for n in 2..=9 {
            put(&c, &format!("Invoices/Invoice {next} ({n}).{ext}"), "x").await;
        }
    }
    let second = issued_invoice(&c, "Asha", "Setup", 1).await;
    let e =
        within("the paper", c.call("money.document_file", json!({"id": second["id"]}))).await.unwrap_err();
    assert!(e.message.contains("every name"), "{}", e.message);
    assert!(records_of(&c, &second["id"]).await.is_empty());
}

/// Two callers at once, with nothing made yet: one record, one file of this invoice, and the loser's file gone.
#[tokio::test(flavor = "multi_thread")]
async fn two_callers_at_once_end_with_one_record_and_one_file() {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let c = owner(&k);
    call(
        &c,
        "workspaces.update",
        json!({"id": c.workspace().unwrap(), "settings": {"address": "3 Mill Lane, Pune 411001"}}),
    )
    .await;
    let inv = issued_invoice(&c, "Ravi", "Setup", 1).await;
    let doc = inv["id"].clone();
    let before = invoices_folder(&c).await.len();
    for r in records_of(&c, &doc).await {
        let id = r["id"].as_str().unwrap().to_string();
        c.write(|tx| Ok(tx.execute("DELETE FROM objects WHERE id=?1", [&id])?)).unwrap();
    }
    let (a, b) = (
        k.ctx(chausar_kernel::Actor::Owner, c.workspace().ok()),
        k.ctx(chausar_kernel::Actor::Owner, c.workspace().ok()),
    );
    let (x, y) = within("two callers", async {
        tokio::join!(
            a.call("money.document_file", json!({"id": doc})),
            b.call("money.document_file", json!({"id": doc}))
        )
    })
    .await;
    let (x, y) = (x.unwrap(), y.unwrap());
    let rec = records_of(&c, &doc).await;
    assert_eq!(rec.len(), 1, "{rec:?}");
    assert_eq!(x["file_id"], y["file_id"], "both got the same file");
    assert_eq!(x["file_id"], rec[0]["fields"]["file_id"]);
    // Before: the file of the lost record, which nobody takes over. After: that and one new one, not two.
    assert_eq!(invoices_folder(&c).await.len(), before + 1, "{:?}", invoices_folder(&c).await);
}

/// Which file is the paper of a document is the money module's word alone. Nobody else can make, change
/// or remove the record, whoever asks and whichever way (an agent, a workflow, a file read in, a merge).
#[tokio::test(flavor = "multi_thread")]
async fn nobody_but_money_can_make_change_or_remove_the_record_of_a_paper() {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let c = owner(&k);
    call(
        &c,
        "workspaces.update",
        json!({"id": c.workspace().unwrap(), "settings": {"address": "3 Mill Lane, Pune 411001"}}),
    )
    .await;
    let inv = issued_invoice(&c, "Ravi", "Setup", 1).await;
    let f = call(&c, "money.document_file", json!({"id": inv["id"]})).await;
    let rec = records_of(&c, &inv["id"]).await.remove(0);
    let rid = rec["id"].clone();
    // A stranger's file that someone would like to pass off as the paper, and the owner's file to call "kept".
    put(&c, "Notes/mine.txt", "mine").await;
    let mine = call(&c, "files.get", json!({"path": "Notes/mine.txt"})).await;
    let actors = [
        ("owner", k.ctx(chausar_kernel::Actor::Owner, c.workspace().ok())),
        ("agent", testkit::agent(&k, "agent_books")),
        ("workflow", k.ctx(chausar_kernel::Actor::system("workflows"), c.workspace().ok())),
    ];
    for (who, a) in &actors {
        let new = json!({"type": "document_file", "fields": {"title": "x", "document": inv["id"], "file_id": mine["id"], "path": "Notes/mine.txt", "sha256": "00", "format": "pdf"}});
        let e = a.call("objects.create", new).await.expect_err(&format!("{who} created one"));
        assert!(e.message.contains("kept by money") || who != &"owner", "{who}: {}", e.message);
        assert!(
            a.call(
                "objects.update",
                json!({"id": rid, "fields": {"file_id": mine["id"], "path": "Notes/mine.txt"}})
            )
            .await
            .is_err(),
            "{who} changed one"
        );
        assert!(a.call("objects.archive", json!({"id": rid})).await.is_err(), "{who} archived one");
        assert!(
            a.call("objects.merge", json!({"into": rid, "from": [rid]})).await.is_err(),
            "{who} merged one"
        );
        assert!(a.call("objects.move", json!({"id": rid, "event": "x"})).await.is_err(), "{who} moved one");
        assert!(
            a.call("objects.link", json!({"from": rid, "relation": "document", "to": inv["id"]}))
                .await
                .is_err(),
            "{who} linked one"
        );
        assert!(
            a.call("objects.unlink", json!({"from": rid, "relation": "document", "to": inv["id"]}))
                .await
                .is_err(),
            "{who} unlinked one"
        );
    }
    // A client's file read in as document files is refused, whoever reads it and whoever accepts.
    let rows = "title\tdocument\tfile_id\tpath\tsha256\nx\tY\tZ\tNotes/mine.txt\t00\n";
    let a = testkit::agent(&k, "agent_books");
    let lay = a.call("objects.layout_propose", json!({"name": "papers", "layout": {"type": "document_file", "columns": [
        {"name": "title", "field": "title"}, {"name": "document", "field": "document"}, {"name": "file_id", "field": "file_id"},
        {"name": "path", "field": "path"}, {"name": "sha256", "field": "sha256"}]}})).await;
    if let Ok(l) = lay {
        let id = l["layout"]["id"].as_str().unwrap().to_string();
        let _ = c.call("objects.layout_confirm", json!({"layout": id})).await;
        let r = a
            .call(
                "objects.import_file",
                json!({"layout": id, "source": {"text": rows, "name": "p.tsv"}, "set": {}}),
            )
            .await;
        if let Ok(r) = r
            && let Some(imp) = r["import"]["id"].as_str()
        {
            let _ = c.call("objects.import_accept", json!({"id": imp})).await;
        }
    }
    // After all that the record is as it was and the only one, and the other file is not "kept".
    let all = call(&c, "objects.query", json!({"type": "document_file", "limit": 100})).await;
    assert_eq!(all["rows"].as_array().unwrap().len(), 1, "{all}");
    let now = call(&c, "objects.get", json!({"id": rid})).await;
    assert_eq!(now["fields"]["file_id"], f["file_id"]);
    assert_eq!(now["version"], rec["version"]);
    call(&c, "files.remove", json!({"path": "Notes/mine.txt"})).await;
}

// ---- What goes with a message: a draft's paper and a voided document's paper are refused ----

fn mail(files: Value) -> Value {
    json!({
        "recipient": {"name": "Asha Rao", "address": "asha@example.com", "channel": "gmail"}, "purpose": "outreach",
        "steps": [{"subject": "Your invoice", "text": "Hello Asha, the invoice is attached.", "files": files, "after_days": 0}]
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn the_paper_of_a_draft_or_a_voided_document_is_not_sent_but_a_finished_one_is() {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let c = owner(&k);
    call(
        &c,
        "workspaces.update",
        json!({"id": c.workspace().unwrap(), "settings": {"address": "3 Mill Lane, Pune 411001"}}),
    )
    .await;
    call(&c, "consent.record", json!({"address": "asha@example.com", "about": {"type": "customer", "id": "x"}, "purpose": "outreach", "channel": "gmail", "granted": true, "evidence": {"source": "paper:2026-12-01", "text": "Asha said yes"}})).await;
    // A connected mailbox to send from (the account is a plain row: nothing here signs in anywhere).
    let ws = c.workspace().unwrap().to_string();
    c.write(|tx| {
        Ok(tx.execute(
            "INSERT INTO connections(id,workspace_id,connector,label,method,state,scopes,config,account,created_at,updated_at) VALUES('con_desk',?1,'gmail','Desk','none','ready','[]','{}',?2,?3,?3)",
            chausar_kernel::rusqlite::params![ws, json!({"id": "desk", "name": "Desk", "email": "desk@studio.example"}).to_string(), 0],
        )?)
    })
    .unwrap();
    // A draft without what the paper needs: its file is refused by name, with what is missing.
    let cust =
        call(&c, "objects.create", json!({"type": "customer", "fields": {"name": "Asha", "city": "Pune"}}))
            .await;
    let draft = call(&c, "money.invoice_create", json!({"customer": cust["id"], "lines": [{"description": "Setup", "unit_minor": 100_000, "tax_bps": 1800, "code": "998314"}], "tax_treatment": "cgst_sgst", "place_of_supply": "Maharashtra", "reverse_charge": false})).await;
    let d = call(&c, "money.document_file", json!({"id": draft["id"]})).await;
    assert_eq!(d["draft"], true);
    let got = call(&c, "files.get", json!({"id": d["file_id"]})).await;
    assert_eq!(got["draft"], true, "{got}");
    assert!(!got["missing"].as_array().unwrap().is_empty(), "{got}");
    let e = c.call("outreach.start", mail(json!([d["file_id"]]))).await.unwrap_err();
    let name = got["name"].as_str().unwrap();
    assert!(
        e.message.contains(name)
            && e.message.contains("draft")
            && e.message.contains(got["missing"][0].as_str().unwrap()),
        "{}",
        e.message
    );
    // The finished one goes.
    let inv = issued_invoice(&c, "Asha", "Setup", 1).await;
    let f = call(&c, "money.document_file", json!({"id": inv["id"]})).await;
    let ok = call(&c, "outreach.start", mail(json!([f["file_id"]]))).await;
    assert_eq!(
        ok["steps"][0]["files"][0]["name"],
        call(&c, "files.get", json!({"id": f["file_id"]})).await["name"]
    );
    // Voided: its file is not to be sent any more.
    let other = issued_invoice(&c, "Asha", "More setup", 1).await;
    let g = call(&c, "money.document_file", json!({"id": other["id"]})).await;
    call(&c, "money.invoice_void", json!({"id": other["id"], "reason": "Wrong customer"})).await;
    let e = c
        .call("outreach.start", {
            let mut m = mail(json!([g["file_id"]]));
            m["recipient"]["address"] = json!("asha2@example.com");
            m
        })
        .await
        .unwrap_err();
    assert!(e.message.contains("voided"), "{}", e.message);
    // An agent cannot mark or unmark.
    assert!(testkit::agent(&k, "agent_x").call("files.mark", json!({"id": g["file_id"]})).await.is_err());
}

fn draft_modules() -> Vec<Box<dyn chausar_kernel::Module>> {
    // The deterministic HTML fallback, with real Money, Files and workspace storage.
    vec![Box::new(chausar_business::Business), Box::new(chausar_files::FilesModule::default())]
}

async fn draft_buyer(c: &chausar_kernel::Ctx) -> Value {
    call(
        c,
        "objects.create",
        json!({"type":"customer", "fields":{"name":"Finch Instrument Works", "email":"finch@example.invalid",
            "address":"44 Alder Crescent", "city":"Bellhaven"}}),
    )
    .await["id"]
        .clone()
}

async fn draft_invoice(c: &chausar_kernel::Ctx, buyer: &Value, label: &str) -> Value {
    call(
        c,
        "money.invoice_create",
        json!({
            "customer":buyer, "lines":[{"description":label, "unit_minor":10000}]
        }),
    )
    .await
}

async fn preview_bytes(c: &chausar_kernel::Ctx, file: &Value, version: Option<u32>) -> String {
    call(c, "files.read", json!({"id":file, "version":version, "encoding":"base64"})).await["base64"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[tokio::test(flavor = "multi_thread")]
async fn buyer_erasure_removes_the_original_preview_and_its_revisions_after_restart() {
    let k = testkit::kernel(draft_modules()).await;
    let c = owner(&k);
    let buyer = draft_buyer(&c).await;
    let draft = draft_invoice(&c, &buyer, "First entry").await;
    let id = &draft["id"];
    let reserved = format!("Invoices/Drafts/Invoice DRAFT {}.html", id.as_str().unwrap());
    // Lookalike at the exact old destination, even carrying the old note.
    let theirs = call(
        &c,
        "files.write",
        json!({"path":reserved,"text":"Personal notes","note":"Draft, not to be sent"}),
    )
    .await;
    let first = call(&c, "money.document_file", json!({"id":id})).await;
    assert_ne!(first["file_id"], theirs["id"]);
    let file = &first["file_id"];
    let old = preview_bytes(&c, file, Some(1)).await;
    {
        use base64::Engine as _;
        let bytes = base64::engine::general_purpose::STANDARD.decode(&old).unwrap();
        let html = String::from_utf8(bytes).unwrap();
        assert!(html.contains("Finch Instrument Works") && html.contains("44 Alder Crescent"));
    }

    let revised = call(
        &c,
        "money.invoice_update",
        json!({
            "id":id,"version":draft["version"],"customer":buyer,
            "lines":[{"description":"Second entry","unit_minor":11000}]
        }),
    )
    .await;
    let second = call(&c, "money.document_file", json!({"id":revised["id"]})).await;
    assert_eq!(second["file_id"], *file);
    let now = preview_bytes(&c, file, Some(2)).await;
    assert_ne!(old, now);
    assert_eq!(preview_bytes(&c, file, Some(1)).await, old);

    let moved = "Invoices/Drafts/Working paper.html";
    call(&c, "files.move", json!({"from":second["path"],"to":moved})).await;
    let saved = call(&c, "files.copy", json!({"from":moved,"to":"Saved/Independent.html"})).await;
    let copy_id = &saved[0]["id"];
    assert_eq!(preview_bytes(&c, copy_id, None).await, now);
    let snap = call(&c, "files.snapshot", json!({"path":"Invoices/Drafts"})).await;
    assert_eq!(snap["files"], 2, "{snap}");
    let issued_doc = draft_invoice(&c, &buyer, "Issued entry").await;
    call(&c, "money.invoice_issue", json!({"id":issued_doc["id"]})).await;
    let issued = call(&c, "money.document_file", json!({"id":issued_doc["id"]})).await;
    let issued_bytes = preview_bytes(&c, &issued["file_id"], Some(1)).await;

    let store = chausar_files::Store::new(k.clone());
    let unique = store.blob_path(first["sha256"].as_str().unwrap()).unwrap();
    let shared = store.blob_path(second["sha256"].as_str().unwrap()).unwrap();
    let disk = store.locate(c.workspace().unwrap(), moved).unwrap().disk;
    assert!(unique.is_file() && shared.is_file() && disk.is_file());
    let preflight = call(&c, "privacy.forget_preview", json!({"subject":buyer})).await;
    assert_eq!(preflight["draft_files"], json!([moved]));
    call(&c, "privacy.forget", json!({"subject":buyer})).await;
    assert!(!disk.exists());
    assert!(!unique.exists());
    assert!(shared.is_file(), "the independent copy uses the same blob");
    assert!(
        c.call("files.write", json!({"path":moved,"text":"Stale editor","expect_version":2})).await.is_err()
    );
    assert!(
        c.call(
            "money.invoice_update",
            json!({
                "id":id,"version":revised["version"],"customer":buyer,
                "lines":[{"description":"Stale invoice editor","unit_minor":11000}]
            })
        )
        .await
        .is_err()
    );
    assert!(c.call("money.document_file", json!({"id":id})).await.is_err());

    let home = k.home().clone();
    k.shutdown().await;
    let k = testkit::open(home, chausar_kernel::Clock::manual(testkit::START), draft_modules());
    k.start().await.unwrap();
    let c = owner(&k);
    for (op, input) in [
        ("files.get", json!({"id":file})),
        ("files.read", json!({"id":file,"encoding":"base64"})),
        ("files.read", json!({"id":file,"version":1,"encoding":"base64"})),
        ("files.read", json!({"id":file,"version":2,"encoding":"base64"})),
        ("files.versions", json!({"id":file})),
        ("files.restore", json!({"id":file,"version":1})),
        ("files.get", json!({"path":moved})),
        ("objects.get", json!({"id":id})),
    ] {
        assert_eq!(c.call(op, input).await.unwrap_err().code, chausar_kernel::Code::NotFound, "{op}");
    }
    assert_eq!(preview_bytes(&c, &issued["file_id"], Some(1)).await, issued_bytes);
    assert_eq!(preview_bytes(&c, copy_id, None).await, now);
    assert_eq!(
        call(&c, "files.read", json!({"id":theirs["id"],"encoding":"text"})).await["text"],
        "Personal notes"
    );
    let restored = call(&c, "files.snapshot_restore", json!({"id":snap["id"]})).await;
    assert_eq!(restored["snapshot"]["files"], 1, "{restored}");
    assert!(c.call("files.get", json!({"path":moved})).await.is_err());
    put(&c, moved, "A different file").await;
    put(&c, moved, "The second version of that different file").await;
    let new = call(&c, "files.get", json!({"path":moved})).await;
    assert_eq!(new["version"], 2);
    assert_ne!(new["id"], *file);
    assert!(
        c.call(
            "files.write",
            json!({
                "path":moved, "expect_id":file, "expect_version":2, "text":"Stale editor with the old ID"
            })
        )
        .await
        .is_err()
    );
    assert_eq!(
        call(&c, "files.read", json!({"id":new["id"],"encoding":"text"})).await["text"],
        "The second version of that different file"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn legacy_preview_erasure_requires_trusted_origin_and_undivided_ownership() {
    let k = testkit::kernel(draft_modules()).await;
    let c = owner(&k);
    let money = k.ctx(chausar_kernel::Actor::system("money"), c.workspace().ok());
    let buyer = draft_buyer(&c).await;
    let proof = draft_invoice(&c, &buyer, "Verified older preview").await;
    let clash = draft_invoice(&c, &buyer, "Overlapping older preview").await;
    let watched = draft_invoice(&c, &buyer, "Preview first seen by the disk watcher").await;
    let path = |inv: &Value| format!("Invoices/Drafts/Invoice DRAFT {}.html", inv["id"].as_str().unwrap());
    let verified = call(
        &money,
        "files.write",
        json!({
            "path":path(&proof),"text":"Older draft", "note":"Draft, not to be sent"
        }),
    )
    .await;
    call(
        &money,
        "files.write",
        json!({
            "path":path(&proof),"text":"Revised older draft", "note":"Draft, not to be sent"
        }),
    )
    .await;
    call(&c, "files.remove", json!({"path":path(&proof)})).await;

    let theirs = call(&c, "files.write", json!({"path":path(&clash),"text":"My document"})).await;
    call(
        &money,
        "files.write",
        json!({
            "path":path(&clash),"text":"Older draft over a user file", "note":"Draft, not to be sent"
        }),
    )
    .await;
    let store = chausar_files::Store::new(k.clone());
    let ws = c.workspace().unwrap();
    let disk = store.locate(ws, &path(&watched)).unwrap().disk;
    std::fs::write(disk, "Watcher saw this first").unwrap();
    let outside = call(&c, "files.get", json!({"path":path(&watched)})).await;
    assert_eq!(outside["by"], "outside");
    call(&money, "files.mark", json!({"id":outside["id"],"draft":true})).await;

    let preflight = call(&c, "privacy.forget_preview", json!({"subject":buyer})).await;
    assert_eq!(preflight["draft_files"], json!([path(&proof)]));
    assert!(
        preflight["stays"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["what"] == path(&clash) && f["why"].as_str().unwrap().contains("could not verify"))
    );
    assert!(
        preflight["stays"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["what"] == path(&watched) && f["why"].as_str().unwrap().contains("could not verify"))
    );
    let done = call(&c, "privacy.forget", json!({"subject":buyer})).await;
    assert!(
        done["kept"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["what"] == path(&clash) && f["why"].as_str().unwrap().contains("could not verify"))
    );
    assert!(
        c.call("files.read", json!({"id":verified["id"],"version":1,"encoding":"base64"})).await.is_err()
    );
    assert_eq!(
        call(&c, "files.read", json!({"id":theirs["id"],"version":1,"encoding":"text"})).await["text"],
        "My document"
    );
    assert_eq!(
        call(&c, "files.read", json!({"id":outside["id"], "encoding":"text"})).await["text"],
        "Watcher saw this first"
    );
}

#[derive(Default)]
struct DraftPrintGate {
    started: tokio::sync::Notify,
    resume: tokio::sync::Notify,
}

struct PausedDraftPrinter(std::sync::Arc<DraftPrintGate>);

#[async_trait::async_trait]
impl chausar_kernel::Module for PausedDraftPrinter {
    fn name(&self) -> &'static str {
        "paused_draft_printer"
    }

    fn register(&self, s: &mut chausar_kernel::Setup) {
        let gate = self.0.clone();
        s.ops.add(
            chausar_kernel::Op::write("browser.pdf", "Pause a synthetic draft render"),
            move |_: chausar_kernel::Ctx, _: Value| {
                let gate = gate.clone();
                async move {
                    gate.started.notify_one();
                    gate.resume.notified().await;
                    Err::<chausar_kernel::Done, _>(chausar_kernel::Error::new(
                        chausar_kernel::Code::Unavailable,
                        "Use the HTML fallback in this test.",
                    ))
                }
            },
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_draft_render_already_in_progress_cannot_publish_after_buyer_erasure() {
    let gate = std::sync::Arc::new(DraftPrintGate::default());
    let mut modules = draft_modules();
    modules.push(Box::new(PausedDraftPrinter(gate.clone())));
    let k = testkit::kernel(modules).await;
    let c = owner(&k);
    let buyer = draft_buyer(&c).await;
    let draft = draft_invoice(&c, &buyer, "Paused preview").await;
    let input = json!({"id":draft["id"]});
    let rendering = tokio::spawn(async move { c.call("money.document_file", input).await });
    within("the render to start", gate.started.notified()).await;
    let c = owner(&k);
    call(&c, "privacy.forget", json!({"subject":buyer})).await;
    gate.resume.notify_one();
    let err = within("the render to finish", rendering).await.unwrap().unwrap_err();
    assert_eq!(err.code, chausar_kernel::Code::NotFound);
    assert!(call(&c, "files.list", json!({"path":"Invoices/Drafts"})).await.as_array().unwrap().is_empty());
}
