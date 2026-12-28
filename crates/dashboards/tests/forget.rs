//! Forgetting a person removes them. A distinctive name, email and phone number go through many
//! operations; after forgetting, every table of the database file is searched for them, and so
//! are the file's raw bytes.
use chausar_business::Business;
use chausar_dashboards::Dashboards;
use chausar_kernel::approval::{self, ApprovalState};
use chausar_kernel::testkit::{self, agent, owner};
use chausar_kernel::{Code, Ctx, DAY, Kernel};
use serde_json::{Value, json};

const NAME: &str = "Zephyrine Quillfeather";
const EMAIL: &str = "zephyrine.q@forgetme.test";
const PHONE: &str = "+919812398123";
const OTHER: &str = "Barnaby Wexcombe";
const OTHER_EMAIL: &str = "barnaby.w@forgetme.test";

async fn ok(c: &Ctx, op: &str, v: Value) -> Value {
    c.call(op, v).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

/// Every (table, column, rowid) whose text holds `needle`, case ignored. FTS shadow tables are
/// included: they are where deleted search terms would linger.
fn find_everywhere(k: &Kernel, needle: &str) -> Vec<String> {
    k.db()
        .read(|c| {
            let tables: Vec<String> = c
                .prepare("SELECT name FROM sqlite_master WHERE type='table'")?
                .query_map([], |r| r.get(0))?
                .collect::<chausar_kernel::rusqlite::Result<_>>()?;
            let mut hits = Vec::new();
            for t in tables {
                let cols: Vec<String> = c
                    .prepare(&format!("SELECT name FROM pragma_table_info('{t}')"))?
                    .query_map([], |r| r.get(0))?
                    .collect::<chausar_kernel::rusqlite::Result<_>>()?;
                for col in cols {
                    let sql = format!("SELECT count(*) FROM \"{t}\" WHERE instr(lower(CAST(\"{col}\" AS TEXT)), lower(?1)) > 0");
                    let n: i64 = c.query_row(&sql, [needle], |r| r.get(0)).unwrap_or(0);
                    if n > 0 {
                        hits.push(format!("{t}.{col} ({n})"));
                    }
                }
            }
            Ok(hits)
        })
        .unwrap()
}

fn in_file(k: &Kernel, needle: &str) -> bool {
    let base = k.db().path().to_path_buf();
    let mut files = vec![base.clone()];
    for ext in ["-wal", "-journal"] {
        files.push(std::path::PathBuf::from(format!("{}{ext}", base.display())));
    }
    files
        .iter()
        .filter_map(|p| std::fs::read(p).ok())
        .any(|b| b.windows(needle.len()).any(|w| w == needle.as_bytes()))
}

#[tokio::test]
async fn forgetting_removes_a_person_from_every_table() {
    let k = testkit::kernel(vec![Box::new(Business), Box::new(Dashboards)]).await;
    let (me, bot) = (owner(&k), agent(&k, "agt_books"));

    // Written through many operations, by the owner and by an agent.
    let input =
        json!({"type": "customer", "fields": {"name": NAME, "email": EMAIL, "phone": PHONE, "city": "Pune"}});
    let request = bot.call("objects.customer_create", input).await.unwrap_err();
    assert_eq!(request.code, Code::ApprovalRequired);
    let detail = request.data.unwrap();
    let create_id = detail["approval_id"].as_str().unwrap();
    let creation = || k.db().read(|db| approval::get(db, create_id)).unwrap();
    ok(&me, "approvals.answer", json!({"id": create_id, "approve": true, "seen": creation().facts.bound}))
        .await;
    testkit::eventually("customer review to finish", || {
        matches!(creation().state, ApprovalState::Done | ApprovalState::Failed)
    })
    .await;
    assert_eq!(creation().state, ApprovalState::Done, "{:?}", creation().result);
    let c = creation().result.unwrap();
    let id = c["id"].as_str().unwrap().to_string();
    ok(
        &me,
        "objects.update",
        json!({"id": id, "fields": {"city": "Nashik", "notes": "Prefers calls on 98123 98123 after six".to_string()}}),
    )
    .await;
    // Linking a note changes the customer as well. Only the owner can do that directly.
    let note = json!({"type": "note", "fields": {"title": format!("Call with {NAME}"), "body": format!("Write to {EMAIL}"), "about": [id]}});
    assert_eq!(bot.call("objects.create", note.clone()).await.unwrap_err().code, Code::Denied);
    ok(&me, "objects.create", note).await;
    let opp = ok(
        &me,
        "objects.create",
        json!({"type": "opportunity", "fields": {"title": format!("Fit-out for {NAME}"), "customer": id}}),
    )
    .await;
    let inv = ok(&bot, "money.invoice_create", json!({"customer": id, "lines": [{"description": format!("Work for {NAME}"), "unit_minor": 250_000}]})).await;
    // The agent asks; the approval carries the summary. Then the owner issues it.
    assert!(bot.call("money.invoice_issue", json!({"id": inv["id"]})).await.is_err());
    ok(&me, "money.invoice_issue", json!({"id": inv["id"]})).await;
    let imported = ok(
        &me,
        "money.bank_import",
        json!({
            "csv": "Txn Date,Narration,Ref No,Debit,Credit\n06/01/2026,Synthetic transfer,TEST1,,1000.00\n",
        }),
    )
    .await;
    let payment = bot
        .call(
            "money.payment_record",
            json!({
                "invoice": inv["id"],
                "amount_minor": 100_000,
                "bank_line": imported["lines"][0]["id"],
                "reference": format!("UPI from {PHONE}"),
            }),
        )
        .await
        .unwrap_err();
    assert_eq!(payment.code, Code::ApprovalRequired);
    let data = payment.data.unwrap();
    let approval_id = data["approval_id"].as_str().unwrap();
    let get = || k.db().read(|db| approval::get(db, approval_id)).unwrap();
    ok(&me, "approvals.answer", json!({"id": approval_id, "approve": true, "seen": get().facts.bound})).await;
    testkit::eventually("payment review to finish", || {
        matches!(get().state, ApprovalState::Done | ApprovalState::Failed)
    })
    .await;
    assert_eq!(get().state, ApprovalState::Done, "{:?}", get());
    let draft = ok(
        &me,
        "money.invoice_create",
        json!({"customer": id, "lines": [{"description": "Later", "unit_minor": 1}]}),
    )
    .await;
    ok(&me, "insights.raise", json!({"kind": "note", "key": "zq", "fingerprint": "1", "title": format!("{NAME} has not replied"), "body": format!("Last wrote from {EMAIL}"), "severity": "info", "evidence": [id]})).await;
    k.clock().advance(60 * DAY);
    ok(&me, "insights.scan", json!({})).await;
    let d = ok(&me, "dashboards.from_template", json!({"template": "money"})).await;
    ok(&me, "dashboards.comment", json!({"id": d["id"], "text": format!("Chase {NAME} first")})).await;
    ok(&me, "dashboards.snapshot", json!({"id": d["id"]})).await;
    ok(&me, "objects.query", json!({"type": "customer", "search": "Zephyrine", "include_archived": true}))
        .await;

    // Someone else with no invoices, who must leave nothing at all.
    let b =
        ok(&me, "objects.create", json!({"type": "person", "fields": {"name": OTHER, "email": OTHER_EMAIL}}))
            .await;
    ok(
        &me,
        "objects.create",
        json!({"type": "note", "fields": {"title": format!("Met {OTHER}"), "about": [b["id"]]}}),
    )
    .await;

    assert!(!find_everywhere(&k, EMAIL).is_empty(), "the test wrote them somewhere");

    // An agent may not forget on its own.
    assert!(bot.call("privacy.forget", json!({"subject": EMAIL})).await.is_err());
    let out = ok(&me, "privacy.forget", json!({"subject": EMAIL})).await;
    let kept = out["kept"].as_array().unwrap();
    assert!(kept.iter().any(|k| k["why"].as_str().unwrap().contains("section 36")), "{out}");
    assert!(out["backups"].as_str().unwrap().contains("seven days"), "{out}");
    ok(&me, "privacy.forget", json!({"subject": OTHER_EMAIL})).await;

    // Email and phone are nowhere, in any table or in the file itself.
    for needle in [EMAIL, PHONE, "9812398123", "98123 98123", OTHER_EMAIL, OTHER, "Barnaby"] {
        assert_eq!(find_everywhere(&k, needle), Vec::<String>::new(), "{needle} is still stored");
    }
    // The name stays only where the law needs it: the record issued invoices point at, and the
    // issued invoice itself with its history. Nowhere else.
    let rows: Vec<String> = k
        .db()
        .read(|c| {
            let mut q = c.prepare(
                "SELECT id FROM objects WHERE instr(title || fields, ?1) > 0
                 UNION SELECT object_id FROM object_changes WHERE instr(changes, ?1) > 0 ORDER BY 1",
            )?;
            Ok(q.query_map([NAME], |r| r.get(0))?.collect::<chausar_kernel::rusqlite::Result<_>>()?)
        })
        .unwrap();
    let mut want = vec![id.clone(), inv["id"].as_str().unwrap().to_string()];
    want.sort();
    assert_eq!(rows, want, "{NAME}");
    // The billing name on the issued invoice is frozen independently of later
    // customer edits. Neither the draft nor the payment gets another copy.
    let buyer_document: String = k
        .db()
        .read(|db| {
            Ok(db.query_row("SELECT document_id FROM money_buyers WHERE name=?", [NAME], |r| r.get(0))?)
        })
        .unwrap();
    assert_eq!(buyer_document, inv["id"].as_str().unwrap());
    let mut hits = find_everywhere(&k, NAME);
    hits.sort();
    assert_eq!(
        hits,
        vec![
            "money_buyers.name (1)",
            "object_changes.changes (1)",
            "objects.fields (2)",
            "objects.title (1)"
        ],
        "{NAME}"
    );
    assert!(
        find_everywhere(&k, "Zephyrine").iter().all(|h| h.starts_with("objects.")
            || h.starts_with("object_changes.")
            || h == "money_buyers.name (1)"),
        "{:?}",
        find_everywhere(&k, "Zephyrine")
    );
    // A retained billing stub must be invisible even to a direct lookup by id.
    assert_eq!(me.call("objects.get", json!({"id": id})).await.unwrap_err().code, Code::NotFound);
    let fields: String = k
        .db()
        .read(|db| Ok(db.query_row("SELECT fields FROM objects WHERE id=?", [&id], |row| row.get(0))?))
        .unwrap();
    assert_eq!(serde_json::from_str::<Value>(&fields).unwrap(), json!({"name": NAME}));
    assert!(k.db().checkpoint().unwrap(), "the log empties once nothing reads");
    for needle in [EMAIL, PHONE, OTHER_EMAIL] {
        if in_file(&k, needle) {
            let b = std::fs::read(k.db().path()).unwrap();
            let at = b.windows(needle.len()).position(|w| w == needle.as_bytes()).unwrap();
            let page = at / 4096;
            let around =
                String::from_utf8_lossy(&b[at.saturating_sub(300)..(at + 200).min(b.len())]).to_string();
            panic!("{needle} is in the database file's bytes, page {page}: {around:?}");
        }
    }

    // Their own records lost what they said; that something happened stays.
    let events: i64 = k
        .db()
        .read(|c| Ok(c.query_row("SELECT count(*) FROM events WHERE entity_id=?", [&id], |r| r.get(0))?))
        .unwrap();
    assert!(events > 0);
    // The issued invoice is whole; the draft and the opportunity's link are gone.
    assert_eq!(ok(&me, "objects.get", json!({"id": inv["id"]})).await["state"], "part_paid");
    assert!(me.call("objects.get", json!({"id": draft["id"]})).await.is_err());
    let o = ok(&me, "objects.get", json!({"id": opp["id"]})).await;
    assert_eq!(o["fields"]["title"], "Fit-out for [forgotten]");
    // Search no longer finds them.
    let found = ok(
        &me,
        "objects.query",
        json!({"type": "customer", "search": "Zephyrine", "include_archived": true}),
    )
    .await;
    assert_eq!(found["total"], 0, "{found}");
}
