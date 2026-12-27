//! Every detector, three ways, on invented records: it raises what it should, it stays quiet when it
//! should, and once the owner puts it aside the same thing does not come back.

use chausar_business::Business;
use chausar_kernel::testkit::{self, owner};
use chausar_kernel::{Ctx, Kernel, Migration, Module, NewEvent, Setup};
use serde_json::{Value, json};

const DAY: i64 = 86_400_000;
const HOUR: i64 = 3_600_000;

/// The real tables of the agents module, so the stuck-work detector reads what it will read there.
struct AgentsTables;
#[async_trait::async_trait]
impl Module for AgentsTables {
    fn name(&self) -> &'static str {
        "standin_agents"
    }
    fn migrations(&self) -> Vec<Migration> {
        vec![Migration {
            module: "standin_agents",
            version: 1,
            sql: include_str!("../../agents/src/schema.sql"),
        }]
    }
    fn register(&self, _: &mut Setup) {}
}

async fn engine() -> (Kernel, Ctx) {
    let k = testkit::kernel(vec![Box::new(Business), Box::new(AgentsTables)]).await;
    let c = owner(&k);
    (k, c)
}
async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}
fn id(v: &Value) -> String {
    v["id"].as_str().unwrap().to_string()
}
async fn customer(c: &Ctx, name: &str, email: Option<&str>) -> String {
    let mut f = json!({"name": name});
    if let Some(e) = email {
        f["email"] = json!(e);
    }
    id(&call(c, "objects.create", json!({"type": "customer", "fields": f})).await)
}
/// Scan, then the open insights of one kind.
async fn found(c: &Ctx, kind: &str) -> Vec<Value> {
    call(c, "insights.scan", json!({})).await;
    call(c, "insights.list", json!({}))
        .await
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["kind"] == kind)
        .cloned()
        .collect()
}
/// The owner puts the first one aside; a new scan does not raise it again.
async fn put_aside_stays_aside(c: &Ctx, kind: &str) {
    let list = found(c, kind).await;
    let first = list.first().unwrap_or_else(|| panic!("{kind}: nothing to put aside"));
    call(c, "insights.dismiss", json!({"id": first["id"]})).await;
    let s = call(c, "insights.scan", json!({})).await;
    let again = found(c, kind).await;
    assert!(again.iter().all(|i| i["key"] != first["key"]), "{kind}: came back after it was put aside");
    let new: Vec<Value> = s["new"].as_array().unwrap().clone();
    for n in new {
        let i = call(c, "insights.list", json!({"states": ["open", "dismissed"]})).await;
        let i = i.as_array().unwrap().iter().find(|x| x["id"] == n).cloned().unwrap();
        assert_ne!(i["key"], first["key"], "{kind}: raised again");
    }
}
/// What every insight must carry: why it matters, what it rests on, and a step.
fn complete(i: &Value) {
    assert!(i["body"].as_str().unwrap().len() > 20, "says why it matters: {i}");
    assert!(!i["evidence"].as_array().unwrap().is_empty(), "rests on records: {i}");
    assert!(i["suggestion"]["op"].is_string(), "offers a step: {i}");
}

#[tokio::test]
async fn overdue_invoice() {
    let (_k, c) = engine().await;
    let cu = customer(&c, "Asha Rao", Some("asha@example.test")).await;
    let d = call(
        &c,
        "money.invoice_create",
        json!({"customer": cu, "lines": [{"description": "Logo", "unit_minor": 70_000}]}),
    )
    .await;
    call(&c, "money.invoice_issue", json!({"id": d["id"], "issue_date": "2025-12-01"})).await;
    // Quiet: an invoice issued today is not late.
    let fresh = call(
        &c,
        "money.invoice_create",
        json!({"customer": cu, "lines": [{"description": "Card", "unit_minor": 5_000}]}),
    )
    .await;
    call(&c, "money.invoice_issue", json!({"id": fresh["id"]})).await;
    let l = found(&c, "overdue_invoice").await;
    assert_eq!(l.len(), 1, "{l:?}");
    complete(&l[0]);
    assert_eq!(l[0]["worth"]["minor"], 70_000);
    // The step is a real draft: addressed, written, keyed.
    let s = &l[0]["suggestion"]["input"];
    assert_eq!(s["to"], "asha@example.test");
    assert!(s["text"].as_str().unwrap().contains("₹700"), "{s}");
    assert!(s["key"].as_str().unwrap().starts_with("insight:"));
    put_aside_stays_aside(&c, "overdue_invoice").await;
}

#[tokio::test]
async fn overdue_step_without_an_email_account_says_what_is_missing() {
    let (_k, c) = engine().await;
    let cu = customer(&c, "Asha Rao", Some("asha@example.test")).await;
    let d = call(
        &c,
        "money.invoice_create",
        json!({"customer": cu, "lines": [{"description": "Logo", "unit_minor": 70_000}]}),
    )
    .await;
    call(&c, "money.invoice_issue", json!({"id": d["id"], "issue_date": "2025-12-01"})).await;
    let i = found(&c, "overdue_invoice").await.remove(0);
    let e = c.call("insights.act", json!({"id": i["id"]})).await.unwrap_err();
    assert!(e.message.contains("email account"), "{e:?}");
    assert!(e.recovery.unwrap().contains("Connections"));
    // Nothing was started, so it is still open.
    assert_eq!(found(&c, "overdue_invoice").await.len(), 1);
}

#[tokio::test]
async fn unanswered() {
    let (k, c) = engine().await;
    let ws = testkit::first_workspace(&k);
    // The listener starts from the events that exist when it starts; let it start first.
    let listening = || {
        k.db()
            .read(|c| {
                Ok(c.query_row("SELECT count(*) FROM event_cursors WHERE name='business.watch'", [], |r| {
                    r.get::<_, i64>(0)
                })?)
            })
            .unwrap()
            == 1
    };
    testkit::eventually("the listener started", listening).await;
    let say = |kind: &'static str, thread: &'static str| {
        let ws = ws.clone();
        k.db().write(move |tx| {
            tx.emit(NewEvent::new(
                &ws,
                "inbox",
                kind,
                thread,
                json!({"thread_id": thread, "subject": "Quote for a website"}),
            ))
            .map(|_| ())
        })
    };
    say("received", "thr_waiting").unwrap();
    say("received", "thr_answered").unwrap();
    say("sent", "thr_answered").unwrap();
    let rows = || {
        k.db()
            .read(|c| Ok(c.query_row("SELECT count(*) FROM insight_threads", [], |r| r.get::<_, i64>(0))?))
            .unwrap()
    };
    testkit::eventually("threads noted", || rows() == 2).await;
    // Quiet: an hour is not long.
    assert!(found(&c, "unanswered").await.is_empty());
    k.clock().advance(2 * DAY);
    let l = found(&c, "unanswered").await;
    assert_eq!(l.len(), 1, "only the one nobody answered: {l:?}");
    assert!(l[0]["evidence"].as_array().unwrap().contains(&json!("thr_waiting")));
    complete(&l[0]);
    let s = &l[0]["suggestion"]["input"];
    assert_eq!(s["thread_id"], "thr_waiting");
    assert!(s["text"].is_string() && s["key"].is_string(), "a draft that can be made: {s}");
    put_aside_stays_aside(&c, "unanswered").await;
}

#[tokio::test]
async fn commitment_due() {
    let (_k, c) = engine().await;
    call(
        &c,
        "objects.create",
        json!({"type": "commitment", "fields": {"title": "Send the brand guide", "due_on": "2026-01-05"}}),
    )
    .await;
    call(
        &c,
        "objects.create",
        json!({"type": "commitment", "fields": {"title": "Call back next month", "due_on": "2026-02-10"}}),
    )
    .await;
    call(&c, "objects.create", json!({"type": "commitment", "fields": {"title": "Their logo files", "due_on": "2026-01-05", "waiting_on": "customer"}})).await;
    let l = found(&c, "commitment_due").await;
    assert_eq!(l.len(), 1, "not next month's, not one we wait for: {l:?}");
    assert!(l[0]["title"].as_str().unwrap().contains("brand guide"));
    complete(&l[0]);
    put_aside_stays_aside(&c, "commitment_due").await;
}

#[tokio::test]
async fn stalled_deal() {
    let (k, c) = engine().await;
    let cu = customer(&c, "Vikram Shah", Some("vikram@example.test")).await;
    call(&c, "objects.create", json!({"type": "opportunity", "fields": {"title": "Shop redesign", "customer": cu, "value": {"minor": 9_000_000, "currency": "INR"}}})).await;
    assert!(found(&c, "stalled_deal").await.is_empty(), "a new deal has not stalled");
    k.clock().advance(16 * DAY);
    let fresh =
        call(&c, "objects.create", json!({"type": "opportunity", "fields": {"title": "Menu cards"}})).await;
    let l = found(&c, "stalled_deal").await;
    assert_eq!(l.len(), 1, "{l:?}");
    assert!(l[0]["evidence"].as_array().unwrap().iter().all(|e| *e != fresh["id"]));
    assert_eq!(l[0]["worth"]["minor"], 9_000_000);
    assert_eq!(l[0]["suggestion"]["input"]["to"], "vikram@example.test");
    complete(&l[0]);
    put_aside_stays_aside(&c, "stalled_deal").await;
}

async fn issued(c: &Ctx, cu: &str, minor: i64, supplied: &str) {
    let d = call(c, "money.invoice_create", json!({"customer": cu, "supply_date": supplied, "lines": [{"description": "Work", "unit_minor": minor}]})).await;
    call(c, "money.invoice_issue", json!({"id": d["id"]})).await;
}

#[tokio::test]
async fn revenue_drop() {
    let (_k, c) = engine().await;
    let cu = customer(&c, "Meera Iyer", None).await;
    for m in ["2025-09-15", "2025-10-15", "2025-11-15"] {
        issued(&c, &cu, 100_000, m).await;
    }
    issued(&c, &cu, 10_000, "2025-12-15").await;
    let l = found(&c, "revenue_drop").await;
    assert_eq!(l.len(), 1, "{l:?}");
    assert_eq!(l[0]["worth"]["minor"], 90_000, "the shortfall against the usual month");
    complete(&l[0]);
    put_aside_stays_aside(&c, "revenue_drop").await;
}

#[tokio::test]
async fn revenue_steady_is_quiet() {
    let (_k, c) = engine().await;
    let cu = customer(&c, "Meera Iyer", None).await;
    for m in ["2025-09-15", "2025-10-15", "2025-11-15", "2025-12-15"] {
        issued(&c, &cu, 100_000, m).await;
    }
    assert!(found(&c, "revenue_drop").await.is_empty());
}

#[tokio::test]
async fn unusual_spending() {
    let (_k, c) = engine().await;
    call(&c, "money.expense_record", json!({"description": "Flights", "amount_minor": 450_000, "spent_on": "2026-01-02", "category": "travel"})).await;
    assert!(found(&c, "unusual_spending").await.is_empty(), "nothing to compare with yet is quiet");
    call(&c, "money.expense_record", json!({"description": "Paper", "amount_minor": 60_000, "spent_on": "2025-11-10", "category": "office"})).await;
    call(&c, "money.expense_record", json!({"description": "Taxi", "amount_minor": 30_000, "spent_on": "2025-12-02", "category": "travel"})).await;
    call(
        &c,
        "money.expense_record",
        json!({"description": "Taxi", "amount_minor": 30_000, "spent_on": "2026-01-02", "category": "fees"}),
    )
    .await;
    assert!(
        found(&c, "unusual_spending").await.iter().all(|i| !i["key"].as_str().unwrap().contains("fees")),
        "small spending is quiet"
    );
    let l = found(&c, "unusual_spending").await;
    assert_eq!(l.len(), 1, "{l:?}");
    assert_eq!(l[0]["evidence"].as_array().unwrap().len(), 1);
    assert!(l[0]["body"].as_str().unwrap().contains("against a usual ₹100 a month"), "{l:?}");
    complete(&l[0]);
    put_aside_stays_aside(&c, "unusual_spending").await;
}

#[tokio::test]
async fn missing_information() {
    let (_k, c) = engine().await;
    customer(&c, "Reachable", Some("r@example.test")).await;
    assert!(found(&c, "missing_information").await.is_empty());
    let lost = customer(&c, "No Contact", None).await;
    let l = found(&c, "missing_information").await;
    assert_eq!(l.len(), 1);
    assert_eq!(l[0]["evidence"], json!([lost]));
    complete(&l[0]);
    put_aside_stays_aside(&c, "missing_information").await;
}

#[tokio::test]
async fn expiring() {
    let (_k, c) = engine().await;
    let cu = customer(&c, "Kabir Das", None).await;
    let lines = json!([{"description": "Shoot", "unit_minor": 50_000}]);
    call(&c, "money.offer_save", json!({"customer": cu, "lines": lines, "valid_until": "2026-03-30"})).await;
    assert!(found(&c, "expiring").await.is_empty(), "far off is quiet");
    call(&c, "money.offer_save", json!({"customer": cu, "lines": lines, "valid_until": "2026-01-10"})).await;
    let l = found(&c, "expiring").await;
    assert_eq!(l.len(), 1, "{l:?}");
    complete(&l[0]);
    put_aside_stays_aside(&c, "expiring").await;
}

async fn service(c: &Ctx, name: &str) -> String {
    id(&call(c, "objects.create", json!({"type": "service", "fields": {"name": name}})).await)
}
async fn order(c: &Ctx, cu: &str, service: Option<&str>, on: &str) -> String {
    let mut i =
        json!({"customer": cu, "ordered_on": on, "lines": [{"description": "Work", "unit_minor": 20_000}]});
    if let Some(s) = service {
        i["service"] = json!(s);
    }
    id(&call(c, "money.order_create", i).await)
}

#[tokio::test]
async fn unused_service() {
    let (_k, c) = engine().await;
    let cu = customer(&c, "Zoya Khan", None).await;
    let old = service(&c, "Wedding album").await;
    let busy = service(&c, "Portraits").await;
    service(&c, "Never sold").await;
    order(&c, &cu, Some(&old), "2025-08-01").await;
    order(&c, &cu, Some(&busy), "2025-12-20").await;
    let l = found(&c, "unused_service").await;
    assert_eq!(l.len(), 1, "only the one that sold before and not lately: {l:?}");
    assert_eq!(l[0]["evidence"], json!([old]));
    complete(&l[0]);
    put_aside_stays_aside(&c, "unused_service").await;
}

#[tokio::test]
async fn repeat_buyer_due() {
    let (_k, c) = engine().await;
    let due = customer(&c, "Regular Rita", Some("rita@example.test")).await;
    let recent = customer(&c, "Recent Ravi", None).await;
    order(&c, &due, None, "2025-10-01").await;
    order(&c, &due, None, "2025-11-01").await;
    order(&c, &recent, None, "2025-12-01").await;
    order(&c, &recent, None, "2026-01-01").await;
    let l = found(&c, "repeat_buyer_due").await;
    assert_eq!(l.len(), 1, "{l:?}");
    assert_eq!(l[0]["evidence"][0], json!(due));
    assert_eq!(l[0]["suggestion"]["input"]["to"], "rita@example.test");
    complete(&l[0]);
    put_aside_stays_aside(&c, "repeat_buyer_due").await;
}

#[tokio::test]
async fn unbilled_work() {
    let (_k, c) = engine().await;
    let cu = customer(&c, "Dev Patel", None).await;
    let billed = order(&c, &cu, None, "2025-12-01").await;
    call(&c, "money.invoice_create", json!({"order": billed, "part": {"kind": "final"}})).await;
    call(&c, "money.order_step", json!({"id": billed, "event": "deliver"})).await;
    let open = order(&c, &cu, None, "2025-12-05").await;
    assert!(found(&c, "unbilled_work").await.is_empty(), "billed in full, or not done yet: quiet");
    let done = order(&c, &cu, None, "2025-12-10").await;
    call(&c, "money.order_step", json!({"id": done, "event": "deliver"})).await;
    // A deliverable approved on an open order is work done too.
    let d = call(
        &c,
        "objects.create",
        json!({"type": "deliverable", "fields": {"title": "Mockups", "order": open}}),
    )
    .await;
    for ev in ["start", "submit", "approve"] {
        call(&c, "objects.move", json!({"id": d["id"], "event": ev})).await;
    }
    let l = found(&c, "unbilled_work").await;
    assert_eq!(l.len(), 2, "{l:?}");
    for i in &l {
        complete(i);
        assert_eq!(i["worth"]["minor"], 20_000);
        assert_eq!(i["suggestion"]["op"], "money.invoice_create");
    }
    // The step really drafts the invoice, and then it is billed.
    let first = l.iter().find(|i| i["evidence"][0] == json!(done)).unwrap();
    call(&c, "insights.act", json!({"id": first["id"]})).await;
    let o = call(&c, "objects.get", json!({"id": done})).await;
    assert_eq!(o["fields"]["invoiced"]["minor"], 20_000);
    assert!(found(&c, "unbilled_work").await.iter().all(|i| i["evidence"][0] != json!(done)));
    put_aside_stays_aside(&c, "unbilled_work").await;
}

fn task(k: &Kernel, id: &str, agent: &str, state: &str, created: i64, updated: i64, ended: Option<i64>) {
    let ws = testkit::first_workspace(k);
    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO tasks(id, workspace_id, title, brief, criteria, agent_id, priority, position, budget, state, origin, created_at, ended_at, updated_at)
                 VALUES(?1,?2,?3,'','[]',?4,0,0,'{}',?5,'test',?6,?7,?8)",
                rusqlite::params![id, ws, format!("Task {id}"), agent, state, created, ended, updated],
            )?;
            Ok(())
        })
        .unwrap();
}

#[tokio::test]
async fn stuck_work() {
    let (k, c) = engine().await;
    let now = k.now();
    // This agent's tasks usually take an hour.
    for (i, at) in [10, 9, 8].iter().enumerate() {
        let start = now - at * DAY;
        task(&k, &format!("tsk_done{i}"), "agt_writer", "done", start, start + HOUR, Some(start + HOUR));
    }
    task(&k, "tsk_fine", "agt_writer", "working", now - 2 * HOUR, now - HOUR, None);
    assert!(found(&c, "stuck_work").await.is_empty(), "two hours is within three times the usual");
    task(&k, "tsk_long", "agt_writer", "working", now - 5 * HOUR, now - HOUR, None);
    // Nothing to compare with: six hours is the limit.
    task(&k, "tsk_new_kind", "agt_new", "working", now - 5 * HOUR, now - HOUR, None);
    let l = found(&c, "stuck_work").await;
    assert_eq!(l.len(), 1, "{l:?}");
    assert_eq!(l[0]["evidence"], json!(["tsk_long"]));
    assert!(l[0]["body"].as_str().unwrap().contains("usually takes about 1 hours"), "{}", l[0]["body"]);
    complete(&l[0]);
    put_aside_stays_aside(&c, "stuck_work").await;
}

#[tokio::test]
async fn approval_expiring() {
    let (k, c) = engine().await;
    let ws = testkit::first_workspace(&k);
    let now = k.now();
    let add = |id: &str, created: i64, expires: i64| {
        k.db()
            .write(|tx| {
                tx.execute(
                    "INSERT INTO approvals(id, workspace_id, tool, title, summary, effect, input, facts, because, actor, digest, state, expires_at, created_at, updated_at)
                     VALUES(?1,?2,'money.invoice_issue','Issue an invoice','Issue invoice INV/0007 to Asha Rao','publish','{}','{}','asks','{}',?1,'pending',?3,?4,?4)",
                    rusqlite::params![id, ws, expires, created],
                )?;
                Ok(())
            })
            .unwrap()
    };
    add("apr_fresh", now - HOUR, now + 7 * DAY);
    add("apr_soon_but_new", now - HOUR, now + 3 * HOUR);
    assert!(found(&c, "approval_expiring").await.is_empty(), "fresh or barely waited: quiet");
    add("apr_old", now - 6 * DAY, now + 2 * HOUR);
    let l = found(&c, "approval_expiring").await;
    assert_eq!(l.len(), 1, "{l:?}");
    assert_eq!(l[0]["evidence"], json!(["apr_old"]));
    assert_eq!(l[0]["severity"], "high");
    complete(&l[0]);
    put_aside_stays_aside(&c, "approval_expiring").await;
}

#[tokio::test]
async fn home_order_is_most_serious_then_most_money() {
    let (_k, c) = engine().await;
    let cu = customer(&c, "Asha Rao", None).await;
    for (minor, issued_on) in [(10_000, "2025-12-20"), (90_000, "2025-12-22")] {
        let d = call(
            &c,
            "money.invoice_create",
            json!({"customer": cu, "lines": [{"description": "Work", "unit_minor": minor}]}),
        )
        .await;
        call(&c, "money.invoice_issue", json!({"id": d["id"], "issue_date": issued_on})).await;
    }
    customer(&c, "No Contact", None).await;
    call(&c, "insights.scan", json!({})).await;
    let l = call(&c, "insights.list", json!({})).await;
    let kinds: Vec<(String, i64)> = l
        .as_array()
        .unwrap()
        .iter()
        .map(|i| (i["kind"].as_str().unwrap().to_string(), i["worth"]["minor"].as_i64().unwrap_or(0)))
        .collect();
    assert_eq!(kinds[0], ("overdue_invoice".into(), 90_000), "{kinds:?}");
    assert_eq!(kinds[1], ("overdue_invoice".into(), 10_000));
    assert_eq!(kinds.last().unwrap().0, "missing_information", "low comes last");
}
