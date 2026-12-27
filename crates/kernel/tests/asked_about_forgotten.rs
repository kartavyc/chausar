//! A question about somebody who was forgotten since: it still opens, it names nobody, and one that
//! was waiting is taken back, so nobody waits for it and a late yes does nothing.

use chausar_kernel::forget::{Forget, Kept};
use chausar_kernel::testkit::{self, agent, eventually, first_workspace, owner, seen};
use chausar_kernel::{Code, Ctx, Effect, Facts, Kernel, Migration, Module, Op, Result, Setup, Tx};
use serde_json::{Value, json};

struct People;
impl Module for People {
    fn name(&self) -> &'static str {
        "people"
    }
    fn migrations(&self) -> Vec<Migration> {
        vec![Migration {
            module: "people",
            version: 1,
            sql: "CREATE TABLE people(id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, name TEXT, email TEXT, phone TEXT, version INTEGER NOT NULL DEFAULT 1);
                  CREATE TABLE people_sent(to_ TEXT, text TEXT);",
        }]
    }
    fn register(&self, s: &mut Setup) {
        let about = |v: &Value, what: &str| Facts {
            object_id: v["id"].as_str().map(Into::into),
            recipient: v["to"].as_str().map(Into::into),
            recipient_name: v["name"].as_str().map(Into::into),
            summary: Some(format!("{what} {}", v["name"].as_str().unwrap_or("somebody"))),
            ..Default::default()
        };
        s.ops.add(
            Op::new(Effect::Delete, "people.erase", "Erase a person").facts(move |v| about(v, "Erase")),
            |c: Ctx, v: Value| async move {
                let who = known(&c, v["id"].as_str().unwrap_or_default())?;
                c.k.forget(&c.actor.to_string(), &who)?;
                Ok(json!({"erased": true}))
            },
        );
        s.ops.add(
            Op::new(Effect::Send, "people.write", "Write to a person").facts(move |v| about(v, "Write to")),
            |c: Ctx, v: Value| async move {
                c.write(|tx| {
                    tx.execute(
                        "INSERT INTO people_sent VALUES(?,?)",
                        [v["to"].as_str().unwrap_or_default(), v["text"].as_str().unwrap_or_default()],
                    )?;
                    Ok(())
                })?;
                Ok(json!({"sent": true}))
            },
        );
    }
    fn forget(&self, tx: &Tx, f: &Forget) -> Result<Option<Vec<Kept>>> {
        tx.execute("DELETE FROM people WHERE id=?", [&f.record_id])?;
        Ok(Some(vec![]))
    }
}
fn known(c: &Ctx, id: &str) -> Result<Forget> {
    let ws = c.workspace()?.to_string();
    c.read(|db| {
        Ok(db.query_row("SELECT name, email, phone FROM people WHERE id=?", [id], |r| {
            Ok(Forget {
                workspace_id: ws,
                record_id: id.into(),
                names: vec![r.get(0)?],
                addresses: vec![r.get(1)?, r.get(2)?],
                ..Default::default()
            })
        })?)
    })
}
const RIYA: &str = "people_riya01";
const HERS: [&str; 5] = ["quartermaine", "riya", "riya.q@post.example", "7700900311", RIYA];

async fn two() -> (Kernel, Ctx, Ctx) {
    let k = testkit::kernel(vec![Box::new(People)]).await;
    let ws = first_workspace(&k);
    k.db()
        .write(|tx| {
            for (id, name, email, phone) in [
                (RIYA, "Riya Quartermaine", "riya.q@post.example", "+447700900311"),
                ("people_omar01", "Omar Siddiqui", "omar@post.example", "+447700900312"),
            ] {
                tx.execute(
                    "INSERT INTO people(id, workspace_id, name, email, phone) VALUES(?,?,?,?,?)",
                    [id, &ws, name, email, phone],
                )?;
            }
            Ok(())
        })
        .unwrap();
    let (c, a) = (owner(&k), agent(&k, "ag_1"));
    (k, c, a)
}
async fn ok(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {} {:?}", e.message, e.detail))
}
/// The agent asks; the id of the question.
async fn asks(a: &Ctx, op: &str, input: Value) -> String {
    let e = a.call(op, input).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");
    e.data.unwrap()["approval_id"].as_str().unwrap().into()
}
/// Every text of the row, in small letters.
fn row(k: &Kernel, id: &str) -> String {
    k.db()
        .read(|c| {
            let mut q = c.prepare("SELECT * FROM approvals WHERE id=?")?;
            let n = q.column_count();
            Ok(q.query_row([id], |r| {
                let all = (0..n).map(|i| r.get::<_, chausar_kernel::rusqlite::types::Value>(i));
                Ok(all.map(|v| format!("{v:?}\n")).collect::<String>())
            })?)
        })
        .unwrap()
        .to_lowercase()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_question_that_let_them_be_erased_still_opens_and_names_nobody() {
    let (k, c, a) = two().await;
    let other = asks(
        &a,
        "people.write",
        json!({"id": "people_omar01", "name": "Omar Siddiqui", "to": "omar@post.example", "text": "Hello"}),
    )
    .await;
    let id = asks(&a, "people.erase", json!({"id": RIYA, "name": "Riya Quartermaine"})).await;
    let before = row(&k, &id);
    assert!(before.contains("stamps") && before.contains("quartermaine") && before.contains("7700900311"));
    ok(&c, "approvals.answer", json!({"id": id, "approve": true, "seen": seen(&id)})).await;
    eventually("the erasing is done", || {
        let state = k.db().read(|c| Ok(chausar_kernel::approval::get(c, &id)?.state));
        state.is_ok_and(|s| s != chausar_kernel::approval::ApprovalState::Approved)
    })
    .await;

    let one = ok(&c, "approvals.get", json!({ "id": id })).await;
    assert_eq!((&one["state"], &one["result"]), (&json!("done"), &json!({"erased": true})), "{one}");
    let all = ok(&c, "approvals.list", json!({})).await;
    assert_eq!(all.as_array().unwrap().len(), 2, "{all}");
    let left = row(&k, &id);
    for x in HERS {
        assert!(!left.contains(x), "{x} is left: {left}");
    }
    // Somebody else's question is as it was, and can be answered.
    assert!(row(&k, &other).contains("omar@post.example"));
    ok(&c, "approvals.answer", json!({"id": other, "approve": true, "seen": seen(&other)})).await;
    eventually("the letter to the other", || sent(&k) == ["omar@post.example"]).await;
}
fn sent(k: &Kernel) -> Vec<String> {
    k.db()
        .read(|c| {
            let mut q = c.prepare("SELECT to_ FROM people_sent")?;
            Ok(q.query_map([], |r| r.get(0))?.collect::<chausar_kernel::rusqlite::Result<_>>()?)
        })
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_question_spoiled_by_an_earlier_version_opens_again_and_can_not_run() {
    let (k, c, a) = two().await;
    let id = asks(
        &a,
        "people.write",
        json!({"id": RIYA, "name": "Riya Quartermaine", "to": "riya.q@post.example", "text": "Hello"}),
    )
    .await;
    let fine =
        asks(&a, "people.write", json!({"id": "people_omar01", "to": "omar@post.example", "text": "Hi"}))
            .await;
    // As it was left behind: a mark where the stamp of their record stood.
    k.db()
        .write(|tx| {
            let n = tx.execute("UPDATE approvals SET facts=json_set(facts, '$.stamps', json('[{\"forgotten\":true}]')) WHERE id=?", [&id])?;
            assert_eq!(n, 1);
            Ok(())
        })
        .unwrap();
    let all = ok(&c, "approvals.list", json!({})).await;
    assert_eq!(all.as_array().unwrap().len(), 2, "{all}");
    let one = ok(&c, "approvals.get", json!({ "id": id })).await;
    assert_eq!((&one["facts"]["bound"], &one["facts"]["stamps"]), (&Value::Null, &Value::Null), "{one}");
    assert_eq!(one["facts"]["summary"], "Write to Riya Quartermaine", "the rest is as it was");
    assert!(c.call("approvals.answer", json!({"id": id, "approve": true})).await.is_err());
    assert_eq!(ok(&c, "approvals.get", json!({ "id": fine })).await["state"], "pending");
    assert!(sent(&k).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_question_still_waiting_about_them_is_taken_back_and_a_late_yes_does_nothing() {
    let (k, c, a) = two().await;
    let hers = asks(
        &a,
        "people.write",
        json!({"id": RIYA, "name": "Riya Quartermaine", "to": "riya.q@post.example", "text": "Hello"}),
    )
    .await;
    let names_her = asks(
        &a,
        "people.write",
        json!({"id": "people_omar01", "to": "omar@post.example", "text": "Ask Riya Quartermaine."}),
    )
    .await;
    let his = asks(
        &a,
        "people.write",
        json!({"id": "people_omar01", "to": "omar@post.example", "text": "Hello Omar"}),
    )
    .await;
    let read = seen(&hers);
    k.forget("owner", &known(&c, RIYA).unwrap()).unwrap();
    for id in [&hers, &names_her] {
        let q = ok(&c, "approvals.get", json!({ "id": id })).await;
        assert_eq!(q["state"], "withdrawn", "{q}");
        assert!(q["answer_note"].as_str().unwrap().contains("has been forgotten"), "{q}");
        let e =
            c.call("approvals.answer", json!({"id": id, "approve": true, "seen": read})).await.unwrap_err();
        assert_eq!(e.code, Code::NotAllowedNow, "{e:?}");
        let left = row(&k, id);
        assert!(HERS.iter().all(|x| !left.contains(x)), "{left}");
    }
    assert_eq!(ok(&c, "approvals.get", json!({ "id": his })).await["state"], "pending");
    assert!(sent(&k).is_empty());
}
