//! Local rows only. No account, provider, SMTP, IMAP or real key store.
mod common;
#[path = "mail_recovery/continuity.rs"]
mod continuity;

use chausar_connect::{Connect, Inbound, connection, inbox};
use chausar_kernel::{Actor, Autonomy, Clock, Code, Ctx, Kernel, Module, Role, Setup, testkit};
use serde_json::{Value, json};

struct Level(Autonomy);
#[async_trait::async_trait]
impl Module for Level {
    fn name(&self) -> &'static str {
        "recovery_policy"
    }
    fn register(&self, s: &mut Setup) {
        let level = self.0;
        s.autonomy(move |_, _, _| Ok(level));
    }
}

fn modules(level: Autonomy) -> Vec<Box<dyn Module>> {
    vec![Box::new(Connect::default()), Box::new(Level(level))]
}

fn arrive(k: &Kernel, account: &str, topic: &str, id: &str) -> String {
    let ws = testkit::first_workspace(k);
    k.db()
        .write(|tx| {
            let row = connection::get(tx, &ws, account)?;
            let arrivals = inbox::ingest::file(
                tx,
                &row,
                &[Inbound {
                    thread: topic.into(),
                    external_id: id.into(),
                    from: "buyer@example.test".into(),
                    text: id.into(),
                    subject: Some("Quote".into()),
                    sent_at: tx.now,
                    ..Default::default()
                }],
            )?;
            Ok(inbox::message(tx, &ws, &arrivals.new_messages[0])?.thread_id)
        })
        .unwrap()
}

async fn view(c: &Ctx, id: &str) -> Value {
    c.call("inbox.thread", json!({"id":id})).await.unwrap()
}
fn editor(v: &Value) -> Value {
    assert!(v["mail_edit"].is_string());
    json!({"thread_id":v["thread"]["id"],"login":"a".repeat(64),"mail_edit":v["mail_edit"],"reply_revision":v["reply_revision"]})
}
async fn read(c: &Ctx, e: &Value) -> Value {
    c.call("inbox.mail_recovery", e.clone()).await.unwrap()
}
fn write(e: &Value, version: &Value, key: &str) -> Value {
    json!({"editor":e,"version":version,"reply":{"text":"मेरी निजी कीमत","key":key,"revision":e["reply_revision"]}})
}
async fn fixture(level: Autonomy) -> (Kernel, Ctx, String, String, Value) {
    let k = testkit::open(testkit::temp_home(), Clock::manual(testkit::START), modules(level));
    let c = testkit::owner(&k);
    let account = common::ready_connection(&k, "mail", "desk@example.test");
    c.write(|tx|Ok(tx.execute("UPDATE connections SET method='password',config=json_object('address','desk@example.test','smtp_host','smtp.example.test') WHERE id=?",[&account])?)).unwrap();
    let id = arrive(&k, &account, "quote", "first");
    let v = view(&c, &id).await;
    (k, c, account, id, v)
}
const KEEP: &str = "inbox.keep_mail_reply";

#[tokio::test]
async fn power_loss_preserves_only_a_sealed_working_copy_and_the_exact_file_identity() {
    let (k, c, _, id, v) = fixture(Autonomy::Suggest).await;
    let e = editor(&v);
    let initial = read(&c, &e).await;
    let mut input = write(&e, &initial["version"], "first-edit");
    input["reply"]["files"] =
        json!([{"id":"file","name":"quote.csv","path":"old/quote.csv","sha256":"b".repeat(64),"version":7}]);
    let result = c.call(KEEP, input.clone()).await.unwrap();
    assert!(result.get("reply").is_none());
    assert_eq!(view(&c, &id).await["messages"], v["messages"]);
    assert!(!c.call("inbox.threads", json!({})).await.unwrap().to_string().contains("निजी"));
    c.read(|db| {
        let sealed: Vec<u8> =
            db.query_row("SELECT sealed FROM secrets WHERE name LIKE 'mail-reply:%'", [], |r| r.get(0))?;
        assert!(!String::from_utf8_lossy(&sealed).contains("quote.csv"));
        for table in ["inbox_outbox", "receipts"] {
            assert_eq!(
                db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get::<_, i64>(0))?,
                0
            );
        }
        Ok(())
    })
    .unwrap();
    let home = testkit::power_cut(&k).home(&k).await;
    let reopened = testkit::open(home, Clock::manual(testkit::START), modules(Autonomy::Suggest));
    let c = testkit::owner(&reopened);
    let again = read(&c, &editor(&view(&c, &id).await)).await;
    assert_eq!(again["reply"], input["reply"]);
    assert_eq!(again["version"], result["version"]);
    reopened.shutdown().await;
}

#[tokio::test]
async fn concurrent_edits_discard_and_late_writes_are_versioned_even_at_one_clock_tick() {
    let (k, c, _, _, v) = fixture(Autonomy::Autonomous).await;
    let e = editor(&v);
    let first = read(&c, &e).await;
    let a = write(&e, &first["version"], "a");
    let b = write(&e, &first["version"], "b");
    let (one, two) = tokio::join!(c.call(KEEP, a.clone()), c.call(KEEP, b.clone()));
    assert_ne!(one.is_ok(), two.is_ok());
    let now = read(&c, &e).await;
    assert_eq!(now["reply"]["key"], if one.is_ok() { "a" } else { "b" });
    let erase = json!({"editor":e,"version":now["version"]});
    let updated = c.call(KEEP, write(&e, &now["version"], "new")).await.unwrap();
    assert_eq!(c.call(KEEP, erase).await.unwrap_err().code, Code::Conflict);
    assert_eq!(read(&c, &e).await["reply"]["key"], "new");
    c.call(KEEP, json!({"editor":e,"version":updated["version"]})).await.unwrap();
    assert!(read(&c, &e).await.get("reply").is_none());
    assert_eq!(c.call(KEEP, b).await.unwrap_err().code, Code::Conflict);
    k.shutdown().await;
}

#[tokio::test]
async fn manual_save_is_atomic_a_competing_draft_survives_and_discard_cannot_revive_a_copy() {
    let (k, c, _, id, v) = fixture(Autonomy::Suggest).await;
    let e = editor(&v);
    let initial = read(&c, &e).await;
    let saved = c.call(KEEP, write(&e, &initial["version"], "local")).await.unwrap();
    let mut input = json!({"thread_id":id,"route":v["route"],"reply_revision":v["reply_revision"],"text":"Other window","key":"other"});
    let other = c.call("inbox.draft", input.clone()).await.unwrap();
    input["text"] = json!("मेरी निजी कीमत");
    input["key"] = json!("edited");
    input["mail_recovery"] = json!({"version":saved["version"],"login":e["login"]});
    assert_eq!(c.call("inbox.draft", input.clone()).await.unwrap_err().code, Code::Conflict);
    let current = read(&c, &e).await;
    assert_eq!(current["reply"]["key"], "local");
    input["mail_recovery"]["version"] = current["version"].clone();
    let mine = c.call("inbox.draft", input).await.unwrap();
    assert_eq!(mine["delivery"], "draft");
    let empty = read(&c, &e).await;
    assert!(empty.get("reply").is_none());
    let mut copy = write(&e, &empty["version"], "copy");
    copy["reply"]["source_draft"] = mine["id"].clone();
    c.call(KEEP, copy.clone()).await.unwrap();
    c.call("inbox.discard", json!({"id":mine["id"]})).await.unwrap();
    let gone = read(&c, &e).await;
    assert!(gone.get("reply").is_none());
    copy["version"] = gone["version"].clone();
    c.call(KEEP, copy).await.unwrap_err();
    assert_eq!(
        c.read(|db| inbox::message(db, c.workspace()?, other["id"].as_str().unwrap())).unwrap().text,
        "Other window"
    );
    k.shutdown().await;
}

#[tokio::test]
async fn a_lost_response_can_only_confirm_the_submitted_edit_in_its_own_thread() {
    let (k, c, account, id, v) = fixture(Autonomy::Suggest).await;
    let mut e = editor(&v);
    e["check_key"] = json!("one-edit");
    let before = read(&c, &e).await;
    assert!(before.get("submitted_key").is_none());
    let input = json!({"thread_id":id,"route":v["route"],"reply_revision":v["reply_revision"],
        "text":"A new quote","key":"one-edit","mail_recovery":{"version":before["version"],"login":e["login"]}});
    // Sending first commits an ordinary draft. Dispatch may still fail afterwards.
    let draft = c.call("inbox.draft", input).await.unwrap();
    assert_eq!(draft["delivery"], "draft");
    let current = read(&c, &e).await;
    assert_eq!(current["submitted_key"], "one-edit");
    assert!(current.get("reply").is_none());
    let second = arrive(&k, &account, "return", "second");
    let mut other = editor(&view(&c, &second).await);
    other["check_key"] = json!("one-edit");
    assert!(read(&c, &other).await.get("submitted_key").is_none());
    c.call("inbox.discard", json!({"id":draft["id"]})).await.unwrap();
    assert_eq!(read(&c, &e).await["submitted_key"], "one-edit");
    e["check_key"] = json!("new-edit");
    assert!(read(&c, &e).await.get("submitted_key").is_none());
    k.shutdown().await;
}

#[tokio::test]
async fn login_account_workspace_thread_and_arrival_boundaries() {
    let (k, c, account, id, v) = fixture(Autonomy::Prepare).await;
    let e = editor(&v);
    let initial = read(&c, &e).await;
    let saved = c.call(KEEP, write(&e, &initial["version"], "mine")).await.unwrap();
    let mut another = e.clone();
    another["login"] = json!("b".repeat(64));
    assert!(read(&c, &another).await.get("reply").is_none());
    c.call(KEEP, write(&another, &saved["version"], "wrong-login")).await.unwrap_err();
    let second = arrive(&k, &account, "return", "second");
    let mut wrong = e.clone();
    wrong["thread_id"] = json!(second);
    c.call("inbox.mail_recovery", wrong).await.unwrap_err();
    assert!(read(&c, &editor(&view(&c, &second).await)).await.get("reply").is_none());
    k.ctx(Actor::Owner, Some("another")).call("inbox.mail_recovery", e.clone()).await.unwrap_err();
    assert_eq!(arrive(&k, &account, "quote", "latest"), id);
    c.call(KEEP, write(&e, &saved["version"], "stale")).await.unwrap_err();
    let latest = editor(&view(&c, &id).await);
    let recovered = read(&c, &latest).await;
    assert_ne!(recovered["reply"]["revision"], latest["reply_revision"]);
    c.write(|tx|{
        tx.execute("UPDATE connections SET config=json_set(config,'$.smtp_host','different.example.test') WHERE id=?",[&account])?;
        Ok(())
    }).unwrap();
    c.call("inbox.mail_recovery", latest).await.unwrap_err();
    assert!(read(&c, &editor(&view(&c, &id).await)).await.get("reply").is_none());
    assert_eq!(
        c.read(|db| Ok(db.query_row(
            "SELECT count(*) FROM secrets WHERE name LIKE 'mail-reply:%'",
            [],
            |r| r.get::<_, i64>(0)
        )?))
        .unwrap(),
        0
    );
    k.shutdown().await;
}

#[tokio::test]
async fn private_at_every_autonomy_level_even_with_an_exact_request() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let (k, c, _, id, v) = fixture(level).await;
        let original = editor(&v);
        let first = read(&c, &original).await;
        let base = c.call(KEEP, write(&original, &first["version"], "first")).await.unwrap();
        let e = named(&v, "c");
        let initial = read(&c, &e).await;
        let saved = c.call(KEEP, variant(&e, &initial["version"], "Local terms", "private")).await.unwrap();
        for other in [
            testkit::agent(&k, "agent"),
            c.clone().with_remote_origin(true),
            c.clone().with_paired(true),
            c.clone().with_local_script(),
            c.clone().with_actor(Actor::Person { device_id: "other".into(), role: Role::Member }),
            c.clone().with_actor(Actor::Workflow {
                workflow_id: "flow".into(),
                run_id: "run".into(),
                step: None,
                reach: None,
            }),
        ] {
            other.call("inbox.mail_recovery", original.clone()).await.unwrap_err();
            other.call(KEEP, write(&original, &base["version"], "overwrite")).await.unwrap_err();
            other.call("inbox.mail_recovery", e.clone()).await.unwrap_err();
            other.call(KEEP, variant(&e, &saved["version"], "Local terms", "overwrite")).await.unwrap_err();
            if let Ok(v) = other.call("inbox.thread", json!({"id":id})).await {
                assert!(v.get("mail_edit").is_none());
                assert!(v.get("mail_sender").is_none());
                assert!(!v.to_string().contains("निजी"));
            }
        }
        assert_eq!(read(&c, &e).await["reply"]["key"], "private");
        k.shutdown().await;
    }
}

#[tokio::test]
async fn a_failed_write_preserves_the_previous_version_and_no_content_reaches_events() {
    let (k, c, _, _, v) = fixture(Autonomy::Prepare).await;
    let e = editor(&v);
    let first = read(&c, &e).await;
    let saved = c.call(KEEP, write(&e, &first["version"], "first")).await.unwrap();
    let mut edit = write(&e, &saved["version"], "second");
    edit["reply"]["text"] = json!("new wording");
    for (field, value) in [
        ("parent", json!("missing")),
        ("files", json!([{"id":"f","name":"quote","sha256":"a".repeat(64)}])),
        ("cc", json!({"source":"guessed","added":[],"updated":1,"value":"reader@example.test"})),
        ("text", json!("a".repeat(256 * 1024))),
    ] {
        let mut invalid = edit.clone();
        invalid["reply"][field] = value;
        c.call(KEEP, invalid).await.unwrap_err();
    }
    // Abort after the vault write to prove it shares the editor transaction.
    c.write(|tx| {
        tx.execute_batch(
            "CREATE TRIGGER refuse_change BEFORE UPDATE ON inbox_mail_recovery
            BEGIN SELECT RAISE(ABORT,'fixture failure'); END;",
        )?;
        Ok(())
    })
    .unwrap();
    c.call(KEEP, edit).await.unwrap_err();
    let previous = read(&c, &e).await;
    assert_eq!(previous["version"], saved["version"]);
    assert_eq!(previous["reply"]["key"], "first");
    c.read(|db| {
        let leaked: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM events WHERE instr(data,'निजी') OR instr(data,'new wording'))",
            [],
            |row| row.get(0),
        )?;
        assert!(!leaked);
        Ok(())
    })
    .unwrap();
    k.shutdown().await;
}

#[tokio::test]
async fn changing_recipient_and_returning_cannot_revive_the_previous_edit() {
    let (k, c, _, id, v) = fixture(Autonomy::Suggest).await;
    let e = editor(&v);
    let initial = read(&c, &e).await;
    let kept = c.call(KEEP, write(&e, &initial["version"], "original")).await.unwrap();
    for address in ["another@example.test", "buyer@example.test"] {
        c.write(|tx| {
            tx.execute("UPDATE inbox_identities SET address=? WHERE id=(SELECT reply_identity FROM inbox_threads WHERE id=?)",[address,&id])?;
            Ok(())
        }).unwrap();
        let fresh = editor(&view(&c, &id).await);
        assert!(read(&c, &fresh).await.get("reply").is_none());
        c.call(KEEP, write(&e, &kept["version"], "late")).await.unwrap_err();
    }
    k.shutdown().await;
}

#[tokio::test]
async fn a_copied_draft_leaving_for_delivery_erases_only_its_own_recovery() {
    let (k, c, _, id, v) = fixture(Autonomy::Suggest).await;
    let e = editor(&v);
    let draft=c.call("inbox.draft",json!({"thread_id":id,"route":v["route"],"reply_revision":v["reply_revision"],"text":"Original","key":"letter"})).await.unwrap();
    let first = read(&c, &e).await;
    let mut copy = write(&e, &first["version"], "copy");
    copy["reply"]["source_draft"] = draft["id"].clone();
    c.call(KEEP, copy).await.unwrap();
    let mut another = e.clone();
    another["login"] = json!("d".repeat(64));
    let initial = read(&c, &another).await;
    c.call(KEEP, write(&another, &initial["version"], "independent")).await.unwrap();
    // Model only the recorded outbox transitions. No dispatch, adapters or network.
    c.write(|tx| {
        let id = draft["id"].as_str().unwrap();
        tx.advance::<inbox::OutboxMachine>(id, inbox::OutboxEvent::Send, None)?;
        tx.advance::<inbox::OutboxMachine>(id, inbox::OutboxEvent::Accept, None)?;
        Ok(())
    })
    .unwrap();
    let latest = editor(&view(&c, &id).await);
    assert!(read(&c, &latest).await.get("reply").is_none());
    another["reply_revision"] = latest["reply_revision"].clone();
    assert_eq!(read(&c, &another).await["reply"]["key"], "independent");
    k.shutdown().await;
}

fn named(v: &Value, digit: &str) -> Value {
    let mut e = editor(v);
    e["local_id"] = json!(digit.repeat(32));
    e
}

fn variant(editor: &Value, version: &Value, name: &str, key: &str) -> Value {
    let mut request = write(editor, version, key);
    request["reply"]["name"] = json!(name);
    request["reply"]["files"] = json!([]);
    request
}

#[tokio::test]
async fn named_replies_survive_restart_with_independent_versions_files_and_private_previews() {
    let (k, c, _, id, v) = fixture(Autonomy::Suggest).await;
    let a = editor(&v);
    let b = named(&v, "b");
    let va = read(&c, &a).await;
    let vb = read(&c, &b).await;
    let mut original = variant(&a, &va["version"], "Wholesale", "one");
    original["reply"]["files"] =
        json!([{"id":"file","name":"quote.csv","path":"old/quote.csv","sha256":"c".repeat(64),"version":4}]);
    let first = c.call(KEEP, original.clone()).await.unwrap();
    let mut next = variant(&b, &vb["version"], "दूसरी कीमत", "two");
    next["reply"]["text"] = json!("₹".repeat(140));
    let second = c.call(KEEP, next.clone()).await.unwrap();
    assert_ne!(second["version"], first["version"]);
    assert!(!view(&c, &id).await.to_string().contains("Wholesale"));
    c.read(|db| {
        for table in ["inbox_mail_recovery", "events"] {
            let sql = format!(
                "SELECT count(*) FROM {table} WHERE instr({},'Wholesale')",
                if table == "events" { "data" } else { "id || version" }
            );
            assert_eq!(db.query_row(&sql, [], |r| r.get::<_, i64>(0))?, 0);
        }
        Ok(())
    })
    .unwrap();
    let home = testkit::power_cut(&k).home(&k).await;
    let k = testkit::open(home, Clock::manual(testkit::START), modules(Autonomy::Suggest));
    let c = testkit::owner(&k);
    let mut resume = a.clone();
    resume["resume"] = json!(true);
    let latest = read(&c, &resume).await;
    assert_eq!(latest["reply"], next["reply"]);
    assert_eq!(latest["local_id"], b["local_id"]);
    let rows = latest["choices"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["preview"], "₹".repeat(120));
    assert_eq!(rows[0]["updated_at"], testkit::START);
    assert_eq!(rows[1]["name"], "Wholesale");
    assert_eq!(rows[1]["files"], 1);
    assert!(!latest.to_string().contains("quote.csv"));
    assert_eq!(read(&c, &a).await["reply"], original["reply"]);
    let updated = c.call(KEEP, variant(&b, &second["version"], "Saturday", "three")).await.unwrap();
    assert_eq!(read(&c, &a).await["version"], first["version"]);
    for stale in [&first["version"], &second["version"]] {
        let erase = json!({"editor":b,"version":stale});
        assert_eq!(c.call(KEEP, erase).await.unwrap_err().code, Code::Conflict);
    }
    c.call(KEEP, json!({"editor":b,"version":updated["version"]})).await.unwrap();
    assert!(c.call(KEEP, next).await.is_err());
    assert_eq!(read(&c, &resume).await["reply"], original["reply"]);
    assert_eq!(read(&c, &b).await["choices"].as_array().unwrap().len(), 1);
    k.shutdown().await;
}

#[tokio::test]
async fn duplicates_stale_copies_hidden_recipients_and_foreign_slots_cannot_replace_a_draft() {
    let (k, c, account, id, v) = fixture(Autonomy::Autonomous).await;
    let a = named(&v, "1");
    let b = named(&v, "2");
    let va = read(&c, &a).await;
    let vb = read(&c, &b).await;
    let input = variant(&a, &va["version"], "Offer", "one");
    let other = variant(&b, &vb["version"], "offer", "two");
    let (one, two) = tokio::join!(c.call(KEEP, input), c.call(KEEP, other));
    assert_ne!(one.is_ok(), two.is_ok());
    let (a, b) = if one.is_ok() { (a, b) } else { (b, a) };
    let va = read(&c, &a).await;
    let vb = read(&c, &b).await;
    for name in ["", "  ", "a\nb", "no\u{202e}", " trailing", &"a".repeat(61)] {
        assert!(c.call(KEEP, variant(&b, &vb["version"], name, "third")).await.is_err());
    }
    let request = variant(&b, &vb["version"], "Separate", "third");
    for field in ["bcc", "owner_bcc", "to", "from", "attachments"] {
        let mut invalid = request.clone();
        invalid["reply"][field] = json!("hidden@example.test");
        assert!(c.call(KEEP, invalid).await.is_err());
    }
    let mut wrong = a.clone();
    wrong["login"] = json!("b".repeat(64));
    assert!(read(&c, &wrong).await.get("choices").is_none());
    wrong["local_id"] = json!("*");
    assert!(c.call("inbox.mail_recovery", wrong).await.is_err());
    k.ctx(Actor::Owner, Some("another")).call("inbox.mail_recovery", a.clone()).await.unwrap_err();
    assert_eq!(arrive(&k, &account, "quote", "latest"), id);
    assert!(c.call(KEEP, request).await.is_err());
    let mut current = editor(&view(&c, &id).await);
    current["local_id"] = a["local_id"].clone();
    assert_eq!(read(&c, &current).await["reply"], va["reply"]);
    c.write(|tx| {
        tx.execute("UPDATE inbox_identities SET address='other@example.test' WHERE id=(SELECT reply_identity FROM inbox_threads WHERE id=?)",[&id])?;
        assert_eq!(tx.query_row("SELECT count(*) FROM secrets WHERE name GLOB 'mail-reply:*'",[],|r|r.get::<_,i64>(0))?,0);
        Ok(())
    }).unwrap();
    k.shutdown().await;
}

#[tokio::test]
async fn outbox_handoff_consumes_only_the_selected_draft_and_pending_delivery_blocks_changes() {
    let (k, c, _, id, v) = fixture(Autonomy::Prepare).await;
    let a = named(&v, "a");
    let b = named(&v, "b");
    let one = c.call(KEEP, variant(&a, &read(&c, &a).await["version"], "First", "one")).await.unwrap();
    let two = c.call(KEEP, variant(&b, &read(&c, &b).await["version"], "Second", "two")).await.unwrap();
    let mut input = json!({"thread_id":id,"route":v["route"],"reply_revision":v["reply_revision"],
        "text":"मेरी निजी कीमत","key":"one","mail_recovery":{"version":one["version"],"login":a["login"],"local_id":b["local_id"]}});
    assert_eq!(c.call("inbox.draft", input.clone()).await.unwrap_err().code, Code::Conflict);
    input["mail_recovery"]["local_id"] = a["local_id"].clone();
    let out = c.call("inbox.draft", input).await.unwrap();
    let message = out["id"].as_str().unwrap();
    let mut check = a.clone();
    check["check_key"] = json!("one");
    assert_eq!(read(&c, &check).await["submitted_key"], "one");
    assert!(read(&c, &a).await.get("reply").is_none());
    let before = read(&c, &b).await;
    assert_ne!(before["version"], two["version"]);
    for event in [inbox::OutboxEvent::Queue, inbox::OutboxEvent::Send, inbox::OutboxEvent::LoseTrack] {
        c.write(|tx| {
            tx.advance::<inbox::OutboxMachine>(message, event, None)?;
            Ok(())
        })
        .unwrap();
        assert!(c.call("inbox.mail_recovery", b.clone()).await.is_err());
        assert!(c.call(KEEP, json!({"editor":b,"version":before["version"]})).await.is_err());
    }
    c.write(|tx| {
        tx.advance::<inbox::OutboxMachine>(message, inbox::OutboxEvent::FoundNotSent, None)?;
        Ok(())
    })
    .unwrap();
    let updated = named(&view(&c, &id).await, "b");
    assert_eq!(read(&c, &updated).await["reply"], before["reply"]);
    assert_eq!(read(&c, &check).await["submitted_key"], "one");
    k.shutdown().await;
}
