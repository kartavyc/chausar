//! `objects.erase_fields`: chosen fields on chosen records are emptied for good. The values leave
//! the records, their history, search and every copy the database keeps; that something changed,
//! when and by whom stays; other records, even of the same person, are not touched.
use chausar_business::Business;
use chausar_kernel::testkit::{self, agent, owner};
use chausar_kernel::{Autonomy, Code, Ctx, Kernel, Module, Setup};
use serde_json::{Value, json};

struct Careful;
#[async_trait::async_trait]
impl Module for Careful {
    fn name(&self) -> &'static str {
        "careful"
    }
    fn register(&self, s: &mut Setup) {
        s.autonomy(|_, _, _| Ok(Autonomy::Suggest));
    }
}

const NAME: &str = "Zephyrine Quillfeather";
const EMAIL: &str = "zephyrine.q@erasetest.example";
const PHONE: &str = "+919812398123";
const NOTE: &str = "Prefers calls after six, ask for Grandma Quillfeather";
const OTHER: &str = "Barnaby Wexcombe";

async fn ok(c: &Ctx, op: &str, v: Value) -> Value {
    c.call(op, v).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}
async fn refused(c: &Ctx, op: &str, v: Value) -> chausar_kernel::Error {
    c.call(op, v).await.expect_err(op)
}

/// Every (table, column) whose text holds `needle`, case ignored, shadow tables of search included.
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

/// A customer written to through several operations, by the owner and by an agent.
async fn lived_in(k: &Kernel) -> (String, String) {
    let (me, bot) = (owner(k), agent(k, "agt_books"));
    let a = ok(
        &bot,
        "objects.create",
        json!({"type": "customer", "fields": {"name": NAME, "email": EMAIL, "phone": PHONE, "city": "Pune"}}),
    )
    .await;
    let id = a["id"].as_str().unwrap().to_string();
    ok(&me, "objects.update", json!({"id": id, "fields": {"city": "Nashik", "notes": NOTE}})).await;
    ok(&me, "objects.update", json!({"id": id, "fields": {"phone": "+91 98123 98124"}})).await;
    let b = ok(
        &me,
        "objects.create",
        json!({"type": "customer", "fields": {"name": OTHER, "email": "barnaby.w@erasetest.example", "city": "Pune"}}),
    )
    .await;
    // Reading it back leaves copies in the logs, too.
    ok(&me, "objects.get", json!({"id": id})).await;
    ok(&me, "objects.query", json!({"type": "customer", "search": "quillfeather"})).await;
    (id, b["id"].as_str().unwrap().to_string())
}

#[tokio::test]
async fn the_values_are_nowhere_in_the_database_afterwards() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let me = owner(&k);
    let (id, other) = lived_in(&k).await;
    for v in [EMAIL, "+919812398123", "9812398124", NOTE, "Grandma"] {
        assert!(!find_everywhere(&k, v).is_empty(), "{v} should be somewhere before");
    }

    let out =
        ok(&me, "objects.erase_fields", json!({"ids": [id], "fields": ["email", "phone", "notes"]})).await;

    // Nothing is left of the three values, in any table or in the file's bytes.
    for v in [EMAIL, "98123", "9812398123", NOTE, "Grandma", "erasetest.example"] {
        let other_has = v == "erasetest.example";
        let hits = find_everywhere(&k, v);
        if other_has {
            // The other customer's own address is still there, and only there.
            assert!(
                hits.iter().all(|h| h.starts_with("objects")
                    || h.starts_with("object_changes")
                    || h.starts_with("events")
                    || h.starts_with("receipts")
                    || h.starts_with("objects_fts")),
                "{hits:?}"
            );
            continue;
        }
        assert!(hits.is_empty(), "{v}: {hits:?}");
        assert!(!in_file(&k, v), "{v} is in the file");
    }
    // What is kept: the name, the city, and that each change happened.
    let got = ok(&me, "objects.get", json!({"id": id})).await;
    assert_eq!(got["fields"], json!({"name": NAME, "city": "Nashik"}));
    let h = ok(&me, "objects.history", json!({"id": id})).await;
    let kinds: Vec<&str> = h.as_array().unwrap().iter().map(|c| c["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["erased", "updated", "updated", "created"], "{h}");
    assert!(h.as_array().unwrap().iter().all(|c| c["actor"].as_str().is_some() && c["at"].is_number()));
    assert_eq!(h[0]["changes"], json!({"fields": ["email", "notes", "phone"]}));
    assert_eq!(h[1]["changes"]["phone"], json!({"from": "[erased]", "to": "[erased]"}));
    // Search no longer finds it by what was erased, and still by what stays.
    for q in ["zephyrine.q@erasetest.example", "98123", "grandma"] {
        assert_eq!(
            ok(&me, "objects.query", json!({"type": "customer", "search": q})).await["total"],
            0,
            "{q}"
        );
    }
    assert_eq!(
        ok(&me, "objects.query", json!({"type": "customer", "search": "quillfeather"})).await["total"],
        1
    );

    // The answer says what was emptied, per record and field, and never what the values were.
    assert_eq!(out["erased"][0]["id"], id);
    assert_eq!(out["erased"][0]["name"], NAME);
    let f = &out["erased"][0]["fields"];
    assert_eq!(
        (f[0]["field"].as_str(), f[0]["had_value"].as_bool(), f[0]["history_entries"].as_u64()),
        (Some("email"), Some(true), Some(1))
    );
    assert_eq!((f[1]["field"].as_str(), f[1]["history_entries"].as_u64()), (Some("phone"), Some(2)));
    assert_eq!((f[2]["field"].as_str(), f[2]["history_entries"].as_u64()), (Some("notes"), Some(1)));
    assert_eq!(out["cleared"]["records"], 1);
    assert!(out["cleared"]["history_entries"].as_u64().unwrap() >= 3);
    assert!(out["kept"].to_string().contains("when, and who"));
    assert!(
        out["not_reached"].to_string().contains("Messages")
            && out["not_reached"].to_string().contains("Files")
    );
    for v in [EMAIL, "98123", NOTE] {
        assert!(!out.to_string().contains(v), "the answer repeats {v}");
    }
    // The other customer is as it was.
    assert_eq!(
        ok(&me, "objects.get", json!({"id": other})).await["fields"]["email"],
        "barnaby.w@erasetest.example"
    );
}

#[tokio::test]
async fn a_second_record_with_the_same_person_is_untouched() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let me = owner(&k);
    let make = |name: &str| json!({"type": "customer", "fields": {"name": name, "email": "same.person@erasetest.example", "phone": PHONE}});
    let a = ok(&me, "objects.create", make("Riya at Alpha Traders")).await;
    let b = ok(&me, "objects.create", make("Riya at Beta Stores")).await;
    ok(&me, "objects.update", json!({"id": b["id"], "fields": {"phone": "+91 98123 98123"}})).await;
    let before = (
        ok(&me, "objects.get", json!({"id": b["id"]})).await,
        ok(&me, "objects.history", json!({"id": b["id"]})).await,
    );

    ok(&me, "objects.erase_fields", json!({"ids": [a["id"]], "fields": ["phone", "email"]})).await;

    let after = (
        ok(&me, "objects.get", json!({"id": b["id"]})).await,
        ok(&me, "objects.history", json!({"id": b["id"]})).await,
    );
    assert_eq!(before, after, "the other record and its history are as they were");
    assert_eq!(after.0["fields"]["email"], "same.person@erasetest.example");
    assert!(after.1.to_string().contains("98123"));
    // Search finds only the record that still has it.
    let found = ok(&me, "objects.query", json!({"type": "customer", "search": "same.person"})).await;
    assert_eq!((found["total"].as_u64(), found["rows"][0]["id"].as_str()), (Some(1), b["id"].as_str()));
    // Nobody is forgotten: the address is not marked, and the record is not a stub.
    assert_eq!(
        k.is_forgotten(b["workspace_id"].as_str().unwrap(), &["same.person@erasetest.example".into()], None)
            .unwrap(),
        [false]
    );
    let gone = ok(&me, "objects.get", json!({"id": a["id"]})).await;
    assert_eq!(gone["fields"], json!({"name": "Riya at Alpha Traders"}));
    let n: i64 =
        k.db().read(|c| Ok(c.query_row("SELECT count(*) FROM suppressions", [], |r| r.get(0))?)).unwrap();
    assert_eq!(n, 0);
}

#[tokio::test]
async fn it_is_refused_before_anything_changes_and_names_the_field() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let me = owner(&k);
    let (id, other) = lived_in(&k).await;
    let snapshot = |me: &Ctx| {
        let (me, id, other) = (me.clone(), id.clone(), other.clone());
        async move {
            (
                ok(&me, "objects.get", json!({"id": id})).await,
                ok(&me, "objects.history", json!({"id": id})).await,
                ok(&me, "objects.get", json!({"id": other})).await,
            )
        }
    };
    let before = snapshot(&me).await;

    // A field the type requires, one it does not have, and a record that is not here.
    let e =
        refused(&me, "objects.erase_fields", json!({"ids": [id, other], "fields": ["email", "name"]})).await;
    assert_eq!(e.code, Code::InvalidInput);
    assert!(e.message.contains("Name") && e.data.unwrap()["field"] == "name", "{}", e.message);
    let e =
        refused(&me, "objects.erase_fields", json!({"ids": [id], "fields": ["email", "shoe_size"]})).await;
    assert!(e.code == Code::InvalidInput && e.message.contains("shoe_size"), "{e:?}");
    let e =
        refused(&me, "objects.erase_fields", json!({"ids": [id, "obj_missing"], "fields": ["email"]})).await;
    assert_eq!(e.code, Code::NotFound);
    for bad in [json!({"ids": [], "fields": ["email"]}), json!({"ids": [id], "fields": []})] {
        assert_eq!(refused(&me, "objects.erase_fields", bad).await.code, Code::InvalidInput);
    }
    assert_eq!(snapshot(&me).await, before, "a refusal leaves everything as it was");

    // Money documents are kept by the money tools.
    let inv = ok(
        &me,
        "money.invoice_create",
        json!({"customer": id, "lines": [{"description": "Work", "unit_minor": 1000}]}),
    )
    .await;
    let e = refused(&me, "objects.erase_fields", json!({"ids": [inv["id"]], "fields": ["notes"]})).await;
    assert!(e.code == Code::NotAllowedNow || e.code == Code::InvalidInput, "{e:?}");
}

async fn settled(me: &Ctx, approval: &Value) -> Value {
    for _ in 0..400 {
        let a = ok(me, "approvals.get", json!({"id": approval})).await;
        if !["pending", "approved", "running"].contains(&a["state"].as_str().unwrap()) {
            return a;
        }
        tokio::time::sleep(std::time::Duration::from_millis(15)).await;
    }
    panic!("the approval never settled");
}

#[tokio::test]
async fn an_agent_needs_the_owner_to_agree_to_exactly_these_records_and_fields() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let (me, bot) = (owner(&k), agent(&k, "agt_books"));
    let (id, other) = lived_in(&k).await;
    let ask = json!({"ids": [id], "fields": ["email", "phone"]});

    // Without a yes, nothing happens, and the owner is shown the records and fields, not values.
    let e = refused(&bot, "objects.erase_fields", ask.clone()).await;
    assert_eq!(e.code, Code::ApprovalRequired);
    let first = e.data.unwrap()["approval_id"].clone();
    assert_eq!(ok(&me, "objects.get", json!({"id": id})).await["fields"]["email"], EMAIL);
    let seen = ok(&me, "approvals.get", json!({"id": first})).await;
    let said = seen["summary"].as_str().unwrap();
    assert!(said.contains("1 record") && said.contains(NAME) && said.contains("email and phone"), "{said}");
    assert!(!said.contains(EMAIL) && !said.contains("98123"), "the approval shows no values: {said}");
    assert_eq!(seen["effect"], "delete");

    // A different set of records, or of fields, is a new request, not covered by that one.
    for other_ask in [
        json!({"ids": [id, other], "fields": ["email", "phone"]}),
        json!({"ids": [id], "fields": ["email", "phone", "notes"]}),
        json!({"ids": [id], "fields": ["email"]}),
    ] {
        let e = refused(&bot, "objects.erase_fields", other_ask).await;
        assert_eq!(e.code, Code::ApprovalRequired);
        assert_ne!(e.data.unwrap()["approval_id"], first);
    }

    // The record changes before the owner says yes: what they were shown is not what would run.
    // The yes is refused at once and says what changed; nothing is erased.
    let screen = chausar_kernel::testkit::seen(&first);
    ok(&me, "objects.update", json!({"id": id, "fields": {"city": "Mumbai"}})).await;
    let e = refused(&me, "approvals.answer", json!({"id": first, "seen": screen, "approve": true})).await;
    assert_eq!(e.code, Code::Conflict, "{e:?}");
    let changes = e.data.unwrap()["changes"].to_string();
    assert!(changes.contains("Nashik") && changes.contains("Mumbai"), "{changes}");
    assert_eq!(ok(&me, "objects.get", json!({"id": id})).await["fields"]["email"], EMAIL);

    // Read again as it stands and agreed to, it runs, once.
    let second = first.clone();
    ok(
        &me,
        "approvals.answer",
        json!({"id": second, "seen": chausar_kernel::testkit::seen(&second), "approve": true}),
    )
    .await;
    assert_eq!(settled(&me, &second).await["state"], "done");
    assert!(ok(&me, "objects.get", json!({"id": id})).await["fields"].get("email").is_none());
    assert!(find_everywhere(&k, EMAIL).is_empty(), "{:?}", find_everywhere(&k, EMAIL));
    // The yes is used up: the same call from the agent asks again.
    assert_eq!(refused(&bot, "objects.erase_fields", ask).await.code, Code::ApprovalRequired);
}

#[tokio::test]
async fn undoing_and_restoring_bring_nothing_back() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let me = owner(&k);
    let (id, _) = lived_in(&k).await;
    ok(&me, "objects.erase_fields", json!({"ids": [id], "fields": ["email", "phone", "notes"]})).await;

    // Archive and restore, or an old version's change shown again, have nothing to bring back.
    ok(&me, "objects.archive", json!({"id": id})).await;
    let back = ok(&me, "objects.restore", json!({"id": id})).await;
    assert_eq!(back["fields"], json!({"name": NAME, "city": "Nashik"}));
    let h = ok(&me, "objects.history", json!({"id": id})).await;
    for v in [EMAIL, "98123", NOTE, "Pune"] {
        assert!(!h.to_string().contains(v) || v == "Pune", "history still has {v}: {h}");
    }
    assert!(find_everywhere(&k, EMAIL).is_empty());
    // Doing it twice, or with nothing left to empty, is harmless.
    let again =
        ok(&me, "objects.erase_fields", json!({"ids": [id], "fields": ["email", "phone", "notes"]})).await;
    assert_eq!(again["cleared"]["records"], 0);
    assert_eq!(again["erased"][0]["fields"][0]["had_value"], false);
}

#[tokio::test]
async fn what_the_approvals_and_logs_quoted_goes_too() {
    // An agent that must ask first leaves the values in the owner's approval, its answer and the
    // job that ran it.
    let k = testkit::kernel(vec![Box::new(Business), Box::new(Careful)]).await;
    let (me, bot) = (owner(&k), agent(&k, "agt_books"));
    let e = refused(
        &bot,
        "objects.create",
        json!({"type": "customer", "fields": {"name": NAME, "email": EMAIL, "phone": PHONE, "notes": NOTE}}),
    )
    .await;
    assert_eq!(e.code, Code::ApprovalRequired);
    let approval = e.data.unwrap()["approval_id"].clone();
    ok(
        &me,
        "approvals.answer",
        json!({"id": approval, "seen": chausar_kernel::testkit::seen(&approval), "approve": true}),
    )
    .await;
    let done = settled(&me, &approval).await;
    let id = done["result"]["id"].as_str().expect("created").to_string();
    for v in [EMAIL, "9812398123", NOTE] {
        let hits = find_everywhere(&k, v);
        assert!(hits.iter().any(|h| h.starts_with("approvals.")), "{v} should be in the approval: {hits:?}");
    }

    let out =
        ok(&me, "objects.erase_fields", json!({"ids": [id], "fields": ["email", "phone", "notes"]})).await;

    for v in [EMAIL, "9812398123", NOTE, "Grandma"] {
        assert!(find_everywhere(&k, v).is_empty(), "{v}: {:?}", find_everywhere(&k, v));
        assert!(!in_file(&k, v), "{v} is in the file");
    }
    assert!(out["cleared"]["logs"].as_u64().unwrap() >= 1, "{out}");
    // The approval itself stays: that it was asked, by whom, and its answer.
    let kept = ok(&me, "approvals.get", json!({"id": approval})).await;
    assert_eq!(kept["state"], "done");
    assert_eq!(kept["result"]["fields"]["name"], NAME);
    assert_eq!(kept["result"]["fields"]["email"], "[forgotten]");
}
