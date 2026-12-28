//! The owner's own invoices, drafted by `playbooks.bill` from the small engine-test playbook:
//! the coordinator's billing points, each with a test.

use chausar_kernel::{Clock, Code, Ctx, Kernel, testkit};
use chausar_market::{Market, load};
use serde_json::{Value, json};
use std::path::PathBuf;

fn modules() -> Vec<Box<dyn chausar_kernel::Module>> {
    vec![
        Box::new(chausar_business::Business),
        Box::new(chausar_workflows::Workflows),
        Box::new(chausar_outreach::Outreach),
        Box::new(chausar_dashboards::Dashboards),
        Box::new(Market::new(modules)),
    ]
}

const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;

/// Milliseconds at a UTC day and hour.
fn at(day: &str, hour_utc: f64) -> i64 {
    let d = chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").unwrap();
    d.and_hms_opt(0, 0, 0).unwrap().and_utc().timestamp_millis() + (hour_utc * HOUR as f64) as i64
}

struct World {
    k: Kernel,
    c: Ctx,
    inst: String,
}

impl World {
    async fn new(answers: Value) -> World {
        let k = testkit::open(testkit::temp_home(), Clock::manual(at("2026-11-01", 4.0)), modules());
        k.start().await.unwrap();
        let c = testkit::owner(&k);
        let files =
            load::read_dir(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tidy-books"))
                .unwrap();
        let p = c.call("playbooks.preview", json!({"files": files, "answers": answers})).await.unwrap();
        let v = c
            .call(
                "playbooks.install",
                json!({"files": files, "answers": answers, "fingerprint": p["fingerprint"]}),
            )
            .await
            .unwrap();
        assert_eq!(v["state"], "installed", "{v:#}");
        let inst = v["installation"].as_str().unwrap().to_string();
        // The owner's business details, given once.
        c.call(
            "workspaces.update",
            json!({"id": c.workspace().unwrap(), "settings": {"address": "3 Mill Lane, Pune 411001"}}),
        )
        .await
        .unwrap();
        World { k, c, inst }
    }
    fn to(&self, ms: i64) {
        let now = self.k.clock().now();
        assert!(ms >= now, "the clock only goes forward");
        self.k.clock().advance(ms - now);
    }
    async fn client(&self, name: &str, plan: &str) -> String {
        let org = self
            .c
            .call("objects.create", json!({"type": "organisation", "fields": {"name": name, "address": "9 Market Road, Pune 411002", "region": "Maharashtra"}}))
            .await
            .unwrap();
        let v = self
            .c
            .call(
                "objects.create",
                json!({"type": "tb_client", "fields": {"name": name, "plan": plan, "customer": org["id"]}}),
            )
            .await
            .unwrap();
        v["id"].as_str().unwrap().to_string()
    }
    async fn mv(&self, id: &str, event: &str) {
        self.c
            .call("playbooks.move", json!({"installation": self.inst, "record": id, "event": event}))
            .await
            .unwrap();
    }
    async fn hours(&self, client: &str, hours: f64, on: &str) {
        self.c
            .call("objects.create", json!({"type": "tb_session", "fields": {"note": "Entered receipts", "client": client, "hours": hours, "on": on}}))
            .await
            .unwrap();
    }
    async fn paid(&self, client: &str, minor: i64, currency: &str, on: &str, reference: &str) -> String {
        let v = self
            .c
            .call("objects.create", json!({"type": "tb_payment", "fields": {"client": client, "amount": {"minor": minor, "currency": currency}, "received_on": on, "reference": reference}}))
            .await
            .unwrap();
        v["id"].as_str().unwrap().to_string()
    }
    async fn bill(&self, period: &str) -> chausar_kernel::Result<Value> {
        self.c
            .call("playbooks.bill", json!({"installation": self.inst, "period": period}))
            .await
            .map(|v| v["installations"][0].clone())
    }
    async fn planned_draft(&self, client: &str) -> Value {
        let result = self.c.call("playbooks.bill", json!({
            "installation": self.inst, "period": "2026-11", "rule": "monthly", "record": client, "dry_run": true,
        })).await.unwrap();
        result["installations"][0]["drafts"][0]["would_draft"].clone()
    }
    async fn invoices(&self, client: &str) -> Vec<Value> {
        let rec = self.c.call("objects.get", json!({"id": client})).await.unwrap();
        let customer = rec["fields"]["customer"]
            .as_str()
            .map(str::to_string)
            .unwrap_or_else(|| rec["fields"]["customer"]["id"].as_str().unwrap().to_string());
        let v = self
            .c
            .call("objects.query", json!({"type": "invoice", "where": [{"field": "customer", "op": "eq", "value": customer}], "limit": 100}))
            .await
            .unwrap();
        v["rows"].as_array().cloned().unwrap_or_default()
    }
    /// The organisation a client is billed as.
    async fn org(&self, client: &str) -> String {
        let rec = self.c.call("objects.get", json!({"id": client})).await.unwrap();
        rec["fields"]["customer"]
            .as_str()
            .map(str::to_string)
            .unwrap_or_else(|| rec["fields"]["customer"]["id"].as_str().unwrap().to_string())
    }
    async fn set_business(&self, settings: Value) {
        self.c
            .call("workspaces.update", json!({"id": self.c.workspace().unwrap(), "settings": settings}))
            .await
            .unwrap();
    }
    async fn insights(&self) -> String {
        self.c.call("insights.list", json!({})).await.map(|v| v.to_string()).unwrap_or_default()
    }
}

fn answers() -> Value {
    json!({"business_name": "Tidy Books Test", "monthly_fee": "3000", "setup_fee": "1000", "hourly_rate": "800",
           "success_share": "5", "tax_rate": "18", "desk_mailbox": "con_desk", "part_months": "full"})
}

fn drafts(out: &Value) -> Vec<Value> {
    out["drafts"].as_array().cloned().unwrap_or_default()
}

/// Each rule, client and month is drafted once, with fractions of an hour billed and the share
/// right to the paisa; drafts say "No tax added" when there is none.
#[tokio::test(flavor = "multi_thread")]
async fn a_month_is_billed_once_and_right() {
    let w = World::new(answers()).await;
    let asha = w.client("Asha Stores", "monthly").await;
    w.mv(&asha, "start").await;
    w.hours(&asha, 2.5, "2026-11-10").await;
    w.paid(&asha, 1_234_567, "INR", "2026-11-12", "UTR001").await;
    w.to(at("2026-12-02", 4.0));

    let out = w.bill("2026-11").await.unwrap();
    assert!(out["problems"].as_array().unwrap().is_empty(), "{out:#}");
    let d = drafts(&out);
    let by = |rule: &str| {
        d.iter().find(|x| x["rule"] == rule).unwrap_or_else(|| panic!("{rule}: {out:#}")).clone()
    };
    assert_eq!(by("monthly")["amount_minor"], 300_000);
    // 2.5 hours at 800 is 2,000, not 1,600 or 2,400.
    assert_eq!(by("hours")["amount_minor"], 200_000);
    // 5% of 12,345.67 is 617.28 (617.2835 rounded to the paisa).
    assert_eq!(by("share")["amount_minor"], 61_728);
    assert!(d.iter().all(|x| x["rule"] != "setup"), "a monthly client pays no setup fee");

    let inv = w.invoices(&asha).await;
    assert_eq!(inv.len(), 3, "{inv:#?}");
    assert!(inv.iter().all(|i| i.to_string().contains("No tax added.")), "{inv:#?}");

    // Again, and twice at once: nothing new.
    let again = w.bill("2026-11").await.unwrap();
    assert!(drafts(&again).iter().all(|x| x["already"] == true), "{again:#}");
    let (a, b) = tokio::join!(w.bill("2026-11"), w.bill("2026-11"));
    a.unwrap();
    b.unwrap();
    assert_eq!(w.invoices(&asha).await.len(), 3);
    w.k.shutdown().await;
}

/// A month that has not ended in the workspace's time zone is refused, to the minute.
#[tokio::test(flavor = "multi_thread")]
async fn a_month_that_has_not_ended_is_refused() {
    let w = World::new(answers()).await;
    // 23:30 on 30 November in India.
    w.to(at("2026-11-30", 18.0));
    let e = w.bill("2026-11").await.unwrap_err();
    assert_eq!(e.code, Code::InvalidInput, "{}", e.message);
    assert!(e.message.contains("has not ended"), "{}", e.message);
    // 00:01 on 1 December in India.
    w.to(at("2026-11-30", 18.6));
    w.bill("2026-11").await.unwrap();

    // In New York it is still 30 November.
    w.c.call("workspaces.update", json!({"id": w.c.workspace().unwrap(), "timezone": "America/New_York"}))
        .await
        .unwrap();
    let e = w.bill("2026-11").await.unwrap_err();
    assert!(e.message.contains("has not ended"), "{}", e.message);
    w.k.shutdown().await;
}

/// The rule is judged over the month as the record was then: a client who left on 28 November
/// is billed for November, one who joined in December is not, and the edges of the month are
/// the workspace's own midnight.
#[tokio::test(flavor = "multi_thread")]
async fn the_rule_is_judged_over_the_month() {
    let w = World::new(answers()).await;
    let left = w.client("Left Early", "monthly").await;
    let late = w.client("Ended At Midnight", "monthly").await;
    let joined = w.client("Joined In December", "monthly").await;
    let early = w.client("Started Just After Midnight", "monthly").await;
    w.mv(&left, "start").await;
    w.mv(&late, "start").await;
    w.to(at("2026-11-28", 6.0));
    w.mv(&left, "end").await;
    // 23:30 on 30 November in India: still November.
    w.to(at("2026-11-30", 18.0));
    w.mv(&late, "end").await;
    // 00:30 on 1 December in India: December.
    w.to(at("2026-11-30", 19.0));
    w.mv(&early, "start").await;
    w.to(at("2026-12-03", 4.0));
    w.mv(&joined, "start").await;

    let out = w.bill("2026-11").await.unwrap();
    let billed: Vec<String> = drafts(&out)
        .iter()
        .filter(|d| d["rule"] == "monthly")
        .map(|d| d["record"].as_str().unwrap().to_string())
        .collect();
    assert!(billed.contains(&left), "{out:#}");
    assert!(billed.contains(&late), "{out:#}");
    assert!(!billed.contains(&joined), "{out:#}");
    assert!(!billed.contains(&early), "{out:#}");
    w.k.shutdown().await;
}

/// A payment at 23:30 on the last day of the month in India counts in that month.
#[tokio::test(flavor = "multi_thread")]
async fn the_last_half_hour_of_the_month_counts() {
    let w = World::new(answers()).await;
    let asha = w.client("Asha Stores", "monthly").await;
    w.mv(&asha, "start").await;
    w.to(at("2026-11-30", 18.0));
    // Recorded at 23:30 IST, with the day the owner's bank shows.
    w.paid(&asha, 100_000, "INR", "2026-11-30", "UTR-LATE").await;
    w.to(at("2026-12-01", 4.0));
    let out = w.bill("2026-11").await.unwrap();
    let share = drafts(&out).into_iter().find(|d| d["rule"] == "share").expect("share billed");
    assert_eq!(share["amount_minor"], 5_000);
    w.k.shutdown().await;
}

/// Tax comes from the owner's answers.
#[tokio::test(flavor = "multi_thread")]
async fn tax_comes_from_the_owners_answers() {
    let mut a = answers();
    a["tax_treatment"] = json!("igst");
    a["service_code"] = json!("998221");
    let w = World::new(a).await;
    w.set_business(json!({"address": "3 Mill Lane, Bengaluru 560001", "gstin": "29ZZZZZ9999Z1Z4"})).await;
    let asha = w.client("Asha Stores", "monthly").await;
    w.mv(&asha, "start").await;
    w.to(at("2026-12-02", 4.0));
    let out = w.bill("2026-11").await.unwrap();
    assert!(out["problems"].as_array().unwrap().is_empty(), "{out:#}");
    let inv = w.invoices(&asha).await;
    let s = inv[0].to_string();
    assert!(!s.contains("No tax added."), "{s}");
    assert!(s.contains("igst") || s.contains("1800"), "{s}");
    w.k.shutdown().await;
}

/// Money in another currency is refused and shown to the owner; every other client is billed.
#[tokio::test(flavor = "multi_thread")]
async fn another_currency_is_refused_and_the_rest_are_billed() {
    let w = World::new(answers()).await;
    let asha = w.client("Asha Stores", "monthly").await;
    let bina = w.client("Bina Traders", "monthly").await;
    w.mv(&asha, "start").await;
    w.mv(&bina, "start").await;
    w.paid(&asha, 10_000, "USD", "2026-11-05", "SWIFT1").await;
    w.paid(&bina, 100_000, "INR", "2026-11-05", "UTR2").await;
    w.to(at("2026-12-02", 4.0));
    let out = w.bill("2026-11").await.unwrap();
    let problems = out["problems"].to_string();
    assert!(problems.contains(&asha) && problems.contains("USD"), "{out:#}");
    assert!(drafts(&out).iter().any(|d| d["record"] == bina && d["rule"] == "share"), "{out:#}");
    assert!(drafts(&out).iter().any(|d| d["record"] == asha && d["rule"] == "monthly"), "{out:#}");
    assert!(w.insights().await.contains("was not billed"), "the owner is told");
    w.k.shutdown().await;
}

/// A price with no readable answer is a problem the owner sees, never a skipped line.
#[tokio::test(flavor = "multi_thread")]
async fn an_unreadable_price_is_shown_to_the_owner() {
    let w = World::new(answers()).await;
    let asha = w.client("Asha Stores", "monthly").await;
    w.mv(&asha, "start").await;
    w.to(at("2026-12-02", 4.0));
    let inst = w.inst.clone();
    w.k.db()
        .write(|tx| {
            tx.execute("UPDATE market_installations SET answers=json_set(answers, '$.monthly_fee', 'three thousand') WHERE id=?1", [&inst])?;
            Ok(())
        })
        .unwrap();
    let out = w.bill("2026-11").await.unwrap();
    assert!(out["problems"].to_string().contains("monthly_fee"), "{out:#}");
    assert!(w.invoices(&asha).await.is_empty());
    w.k.shutdown().await;
}

/// A payment recorded or refunded after its month was billed is compared again, and the owner
/// is shown the difference with the adjustment ready. A draft is corrected; a bill that would
/// go negative is refused with the reason, never dropped.
#[tokio::test(flavor = "multi_thread")]
async fn late_payments_are_compared_with_billed_months() {
    let w = World::new(answers()).await;
    let asha = w.client("Asha Stores", "monthly").await;
    w.mv(&asha, "start").await;
    w.paid(&asha, 100_000, "INR", "2026-11-05", "UTR1").await;
    w.to(at("2026-12-02", 4.0));
    let out = w.bill("2026-11").await.unwrap();
    let share = drafts(&out).into_iter().find(|d| d["rule"] == "share").unwrap();
    assert_eq!(share["amount_minor"], 5_000);

    // A November payment recorded on 5 December.
    w.to(at("2026-12-05", 4.0));
    w.paid(&asha, 200_000, "INR", "2026-11-25", "UTR2").await;
    let r = w.c.call("playbooks.bill_review", json!({})).await.unwrap();
    assert_eq!(r["changed"][0]["now_minor"], 15_000, "{r:#}");
    assert!(w.insights().await.contains("changed after it was billed"));

    let adj = w.c
        .call("playbooks.bill", json!({"installation": w.inst, "period": "2026-11", "record": asha, "rule": "share", "adjust": true}))
        .await
        .unwrap();
    assert_eq!(adj["installations"][0]["outcome"], "draft_corrected", "{adj:#}");
    let r = w.c.call("playbooks.bill_review", json!({})).await.unwrap();
    assert!(r["changed"].as_array().unwrap().is_empty(), "{r:#}");

    // A refund larger than everything counted: a negative share is refused, not dropped.
    w.paid(&asha, -400_000, "INR", "2026-11-28", "REFUND1").await;
    let out = w.c
        .call("playbooks.bill", json!({"installation": w.inst, "period": "2026-11", "record": asha, "rule": "share", "adjust": true}))
        .await
        .unwrap_err();
    assert!(out.message.contains("negative"), "{}", out.message);
    w.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_issued_bills_adjustment_is_counted_once() {
    let w = World::new(answers()).await;
    let asha = w.client("Asha Stores", "monthly").await;
    w.mv(&asha, "start").await;
    w.paid(&asha, 100_000, "INR", "2026-11-05", "UTR1").await;
    w.to(at("2026-12-02", 4.0));
    let out = w.bill("2026-11").await.unwrap();
    let share = drafts(&out).into_iter().find(|d| d["rule"] == "share").unwrap();
    w.c.call("money.invoice_issue", json!({"id": share["invoice"]})).await.unwrap();
    w.paid(&asha, 200_000, "INR", "2026-11-25", "UTR2").await;

    let input =
        json!({"installation": w.inst, "period": "2026-11", "record": asha, "rule": "share", "adjust": true});
    let first = w.c.call("playbooks.bill", input.clone()).await.unwrap();
    let result = &first["installations"][0];
    assert_eq!(result["outcome"], "adjustment_drafted");
    assert_eq!(result["adjustment"]["amount_minor"], 10_000);
    let second = w.c.call("playbooks.bill", input).await.unwrap();
    assert_eq!(second["installations"][0]["outcome"], "unchanged");
    assert_eq!(w.invoices(&asha).await.len(), 3);
    w.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_interrupted_bill_is_finished_once() {
    let w = World::new(answers()).await;
    let asha = w.client("Asha Stores", "monthly").await;
    w.mv(&asha, "start").await;
    w.to(at("2026-12-02", 4.0));
    let planned = w.planned_draft(&asha).await;
    let other = w.c.call("money.invoice_create", json!({
        "customer": planned["customer"], "notes": planned["notes"], "currency": "USD", "tax_treatment": "single",
        "lines": [{"description": "Other work", "unit_minor": 99, "qty": 1, "tax_bps": 500}],
    })).await.unwrap();

    // Fail the link write after the invoice has been drafted inside the transaction.
    w.k.db()
        .write(|tx| {
            tx.execute_batch(
                "CREATE TRIGGER interrupted_bill BEFORE UPDATE OF invoice ON market_bills
                WHEN NEW.invoice<>'' BEGIN SELECT RAISE(ABORT, 'synthetic interruption'); END;",
            )?;
            Ok(())
        })
        .unwrap();
    let stopped = w.bill("2026-11").await.unwrap();
    assert_eq!(stopped["problems"].as_array().unwrap().len(), 1, "{stopped:#}");
    assert!(drafts(&stopped).is_empty());
    assert_eq!(w.invoices(&asha).await.len(), 1, "the draft transaction rolled back");

    w.k.db()
        .write(|tx| {
            tx.execute_batch("DROP TRIGGER interrupted_bill;")?;
            Ok(())
        })
        .unwrap();
    let (left, right) = tokio::join!(w.bill("2026-11"), w.bill("2026-11"));
    let left = left.unwrap();
    let right = right.unwrap();
    for out in [&left, &right] {
        assert!(out["problems"].as_array().unwrap().is_empty(), "{out:#}");
        assert_eq!(drafts(out).len(), 1, "{out:#}");
    }
    let id = &left["drafts"][0]["invoice"];
    assert_eq!(*id, right["drafts"][0]["invoice"]);
    assert_ne!(*id, other["id"]);
    assert_eq!(w.invoices(&asha).await.len(), 2);
    let own = w.c.call("objects.get", json!({"id": id})).await.unwrap();
    assert_eq!(own["fields"]["currency"], "INR");
    assert_eq!(own["fields"]["taxable"]["minor"], 300_000);
    assert_eq!(own["fields"]["tax"]["minor"], 0);
    assert_eq!(own["fields"]["lines"][0]["description"], planned["lines"][0]["description"]);
    w.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_old_unlinked_claim_does_not_adopt_a_matching_note() {
    let w = World::new(answers()).await;
    let asha = w.client("Asha Stores", "monthly").await;
    w.mv(&asha, "start").await;
    w.to(at("2026-12-02", 4.0));
    let first = w.bill("2026-11").await.unwrap();
    assert_eq!(drafts(&first).len(), 1);
    w.k.db()
        .write(|tx| {
            tx.execute("UPDATE market_bills SET invoice='', invoice_terms=NULL, claimed_at=0", [])?;
            Ok(())
        })
        .unwrap();

    let repeat = w.bill("2026-11").await.unwrap();
    assert!(drafts(&repeat).is_empty(), "{repeat:#}");
    assert_eq!(repeat["problems"].as_array().unwrap().len(), 1);
    assert_eq!(w.invoices(&asha).await.len(), 1);
    w.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_edited_bill_is_blocked_both_on_reuse_and_at_issue() {
    let w = World::new(answers()).await;
    let asha = w.client("Asha Stores", "monthly").await;
    w.mv(&asha, "start").await;
    w.to(at("2026-12-02", 4.0));
    let first = w.bill("2026-11").await.unwrap();
    let id = &first["drafts"][0]["invoice"];
    let mut changed = w.planned_draft(&asha).await;
    changed["id"] = id.clone();
    changed["lines"][0]["description"] = json!("Different work at the same price");
    w.c.call("money.invoice_update", changed).await.unwrap();

    let repeat = w.bill("2026-11").await.unwrap();
    assert!(drafts(&repeat).is_empty(), "{repeat:#}");
    assert!(repeat["to_go_on"].as_array().unwrap().is_empty());
    assert_eq!(repeat["problems"].as_array().unwrap().len(), 1);
    let issue = w.c.call("money.invoice_issue", json!({"id": id})).await.unwrap_err();
    assert_eq!(issue.code, Code::Conflict, "{}", issue.message);
    let actual = w.c.call("objects.get", json!({"id": id})).await.unwrap();
    assert_eq!(actual["state"], "draft");
    assert_eq!(w.invoices(&asha).await.len(), 1);
    w.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn two_legacy_bills_cannot_reuse_or_issue_the_same_draft() {
    let w = World::new(answers()).await;
    let asha = w.client("Asha Stores", "monthly").await;
    w.mv(&asha, "start").await;
    w.to(at("2026-12-02", 4.0));
    let first = w.bill("2026-11").await.unwrap();
    let id = &first["drafts"][0]["invoice"];
    w.k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO market_bills(key,workspace_id,installation,invoice,created_at)
            SELECT key || ':duplicate',workspace_id,installation,invoice,created_at FROM market_bills",
                [],
            )?;
            Ok(())
        })
        .unwrap();

    let repeat = w.bill("2026-11").await.unwrap();
    assert!(repeat["to_go_on"].as_array().unwrap().is_empty());
    assert_eq!(repeat["problems"].as_array().unwrap().len(), 1);
    let issue = w.c.call("money.invoice_issue", json!({"id": id})).await.unwrap_err();
    assert_eq!(issue.code, Code::Conflict, "{}", issue.message);
    assert_eq!(w.invoices(&asha).await.len(), 1);
    w.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_linked_legacy_draft_can_be_checked_and_then_issued() {
    let w = World::new(answers()).await;
    let asha = w.client("Asha Stores", "monthly").await;
    w.mv(&asha, "start").await;
    w.to(at("2026-12-02", 4.0));
    let first = w.bill("2026-11").await.unwrap();
    let id = &first["drafts"][0]["invoice"];
    w.k.db()
        .write(|tx| {
            tx.execute("UPDATE market_bills SET invoice_terms=NULL", [])?;
            Ok(())
        })
        .unwrap();

    let issue = w.c.call("money.invoice_issue", json!({"id": id})).await.unwrap_err();
    assert_eq!(issue.code, Code::Conflict, "{}", issue.message);
    let repeat = w.bill("2026-11").await.unwrap();
    assert_eq!(*id, repeat["to_go_on"][0]["invoice"], "{repeat:#}");
    let issued = w.c.call("money.invoice_issue", json!({"id": id})).await.unwrap();
    assert_eq!(issued["state"], "issued");
    assert_eq!(w.invoices(&asha).await.len(), 1);
    w.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn two_historical_claims_to_one_issued_invoice_leave_no_letter_to_queue() {
    let w = World::new(answers()).await;
    let asha = w.client("Asha Stores", "monthly").await;
    let bela = w.client("Bela Works", "monthly").await;
    for client in [&asha, &bela] {
        w.mv(client, "start").await;
    }
    w.to(at("2026-12-02", 4.0));
    let first = w.bill("2026-11").await.unwrap();
    let invoices = drafts(&first);
    assert_eq!(invoices.len(), 2, "{first:#}");
    let id = &invoices.iter().find(|d| d["record"] == asha.as_str()).unwrap()["invoice"];
    let issued = w.c.call("money.invoice_issue", json!({"id": id})).await.unwrap();
    assert_eq!(issued["state"], "issued");

    // The older ledger recorded the link without an exact terms fingerprint. Both rows still
    // have their own client and period, but only Asha's customer belongs to this invoice.
    w.k.db()
        .write(|tx| {
            assert_eq!(
                tx.execute(
                    "UPDATE market_bills SET invoice=?1, invoice_terms=NULL WHERE installation=?2",
                    rusqlite::params![id.as_str().unwrap(), w.inst],
                )?,
                2
            );
            Ok(())
        })
        .unwrap();

    let repeat = w.bill("2026-11").await.unwrap();
    for field in ["drafts", "issued", "to_go_on"] {
        assert_eq!(repeat[field], json!([]), "{repeat:#}");
    }
    let problems = repeat["problems"].as_array().unwrap();
    assert_eq!(problems.len(), 2, "{repeat:#}");
    for client in [&asha, &bela] {
        assert!(problems.iter().any(|p| p["record"].as_str() == Some(client.as_str())
            && p["problem"].as_str().unwrap().contains("Review the customer's invoices in Money")));
    }
    assert!(w.insights().await.contains("Review the customer's invoices in Money"));
    let queued: i64 =
        w.k.db()
            .read(|db| Ok(db.query_row("SELECT count(*) FROM outreach_steps", [], |r| r.get(0))?))
            .unwrap();
    assert_eq!(queued, 0);
    assert_eq!(w.invoices(&asha).await.len(), 1);
    assert_eq!(w.invoices(&bela).await.len(), 1);
    w.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_unique_issued_legacy_claim_recovers_only_with_its_original_terms_and_buyer() {
    let w = World::new(answers()).await;
    let asha = w.client("Asha Stores", "monthly").await;
    let bela = w.client("Bela Works", "monthly").await;
    w.mv(&asha, "start").await;
    w.to(at("2026-12-02", 4.0));
    let first = w.bill("2026-11").await.unwrap();
    let id = &first["drafts"][0]["invoice"];
    let issued = w.c.call("money.invoice_issue", json!({"id": id})).await.unwrap();
    assert_eq!(issued["fields"]["issue_date"], issued["fields"]["supply_date"]);
    w.k.db()
        .write(|tx| {
            tx.execute(
                "UPDATE market_bills SET invoice_terms=NULL WHERE invoice=?1",
                [id.as_str().unwrap()],
            )?;
            Ok(())
        })
        .unwrap();

    let recovered = w.bill("2026-11").await.unwrap();
    assert_eq!(recovered["problems"], json!([]), "{recovered:#}");
    assert_eq!(recovered["issued"][0]["invoice"], *id);
    assert_eq!(recovered["to_go_on"][0]["invoice"], *id);
    let terms: String =
        w.k.db()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT invoice_terms FROM market_bills WHERE invoice=?1",
                    [id.as_str().unwrap()],
                    |r| r.get(0),
                )?)
            })
            .unwrap();
    assert!(!terms.is_empty());

    let other_buyer = w.org(&bela).await;
    w.c.call("objects.update", json!({"id": asha, "fields": {"customer": other_buyer}})).await.unwrap();
    let changed = w.bill("2026-11").await.unwrap();
    assert_eq!(changed["issued"], json!([]), "{changed:#}");
    assert_eq!(changed["to_go_on"], json!([]), "{changed:#}");
    assert_eq!(changed["problems"].as_array().unwrap().len(), 1);
    w.k.shutdown().await;
}

/// More records than one page are all billed.
#[tokio::test(flavor = "multi_thread")]
async fn every_page_is_read() {
    let w = World::new(answers()).await;
    let mut ids = vec![];
    for n in 0..1005 {
        let id = w.client(&format!("Shop {n}"), "monthly").await;
        w.mv(&id, "start").await;
        ids.push(id);
    }
    w.to(at("2026-12-02", 4.0));
    let out =
        w.c.call(
            "playbooks.bill",
            json!({"installation": w.inst, "period": "2026-11", "rule": "monthly", "dry_run": true}),
        )
        .await
        .unwrap();
    assert_eq!(out["installations"][0]["drafts"].as_array().unwrap().len(), 1005);
    w.k.shutdown().await;
}

/// A payment moved to another client totals both again.
#[tokio::test(flavor = "multi_thread")]
async fn a_moved_payment_totals_both_clients() {
    let w = World::new(answers()).await;
    let asha = w.client("Asha Stores", "monthly").await;
    let bina = w.client("Bina Traders", "monthly").await;
    let p = w.paid(&asha, 50_000, "INR", "2026-11-05", "UTR1").await;
    let total = |v: Value| v["fields"]["paid_total"].clone();
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(total(w.c.call("objects.get", json!({"id": asha})).await.unwrap())["minor"], 50_000);
    w.c.call("objects.update", json!({"id": p, "fields": {"client": bina}})).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let a = total(w.c.call("objects.get", json!({"id": asha})).await.unwrap());
    assert!(a.is_null() || a["minor"] == 0, "{a}");
    assert_eq!(total(w.c.call("objects.get", json!({"id": bina})).await.unwrap())["minor"], 50_000);
    w.k.shutdown().await;
}

/// Onboarding answers are stored only from the owner, a person, or a workflow after a choice.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_cannot_store_onboarding_answers() {
    let w = World::new(answers()).await;
    let asha = w.client("Asha Stores", "monthly").await;
    let a = testkit::agent(&w.k, "agt_helper");
    let e = a
        .call("playbooks.form_apply", json!({"installation": w.inst, "record": asha, "answers": {"name": "Someone Else", "email": "x@example.invalid", "plan": "pilot", "mailbox": "con_desk"}}))
        .await
        .unwrap_err();
    assert!(matches!(e.code, Code::Denied | Code::ApprovalRequired), "{e:?}");
    let still = w.c.call("objects.get", json!({"id": asha})).await.unwrap();
    assert_eq!(still["fields"]["name"], "Asha Stores");
    let _ = DAY;
    w.k.shutdown().await;
}

/// A payment is recorded without its bank reference only on the owner's own word.
#[tokio::test(flavor = "multi_thread")]
async fn a_payment_needs_a_reference_unless_the_owner_says_so() {
    let w = World::new(answers()).await;
    let asha = w.client("Asha Stores", "monthly").await;
    let fields =
        json!({"client": asha, "amount": {"minor": 1000, "currency": "INR"}, "received_on": "2026-11-05"});
    // Anyone but the owner: here Chausar itself, which skips permissions, so only the field's
    // own rule can refuse it.
    let sys = w.k.ctx(chausar_kernel::Actor::system("test"), Some(w.c.workspace().unwrap()));
    let e = sys.call("objects.create", json!({"type": "tb_payment", "fields": fields})).await.unwrap_err();
    assert_eq!(e.code, Code::InvalidInput, "{e:?}");
    w.c.call("objects.create", json!({"type": "tb_payment", "fields": fields})).await.unwrap();
    // Nobody but the engine writes the total, the owner included.
    let e =
        w.c.call(
            "objects.update",
            json!({"id": asha, "fields": {"paid_total": {"minor": 1, "currency": "INR"}}}),
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, Code::Denied, "{}", e.message);
    w.k.shutdown().await;
}

/// A month a client starts or leaves partway through is charged as the owner answered: by the
/// days they were with us, or in full.
#[tokio::test(flavor = "multi_thread")]
async fn part_months_follow_the_owners_answer() {
    let mut a = answers();
    a["part_months"] = json!("by_days");
    let w = World::new(a).await;
    let asha = w.client("Asha Stores", "monthly").await;
    // Starts at 10:00 in India on 18 November: 13 of 30 days.
    w.to(at("2026-11-18", 4.5));
    w.mv(&asha, "start").await;
    // Leaves at 15:00 in India on 10 December: 10 of 31 days.
    w.to(at("2026-12-10", 9.5));
    w.mv(&asha, "end").await;
    w.to(at("2027-01-02", 4.0));
    let nov = w.bill("2026-11").await.unwrap();
    let line = |out: &Value| {
        drafts(out).into_iter().find(|d| d["rule"] == "monthly").unwrap_or_else(|| panic!("{out:#}"))
    };
    assert_eq!(line(&nov)["amount_minor"], 130_000, "{nov:#}");
    assert!(
        line(&nov).to_string().contains("13 of 30 days (18 November 2026 to 30 November 2026)"),
        "{nov:#}"
    );
    let dec = w.bill("2026-12").await.unwrap();
    // 3,000 x 10 / 31 = 967.74.
    assert_eq!(line(&dec)["amount_minor"], 96_774, "{dec:#}");
    w.k.shutdown().await;

    // In full: the whole fee for both months.
    let w = World::new(answers()).await;
    let asha = w.client("Asha Stores", "monthly").await;
    w.to(at("2026-11-18", 4.5));
    w.mv(&asha, "start").await;
    w.to(at("2026-12-02", 4.0));
    let nov = w.bill("2026-11").await.unwrap();
    assert_eq!(line(&nov)["amount_minor"], 300_000, "{nov:#}");
    w.k.shutdown().await;
}

/// Switched on, the playbook's own routines do their work by themselves: what a package brought is
/// held to what its author may do (safety finding 69), and drafting invoices is within that.
#[tokio::test(flavor = "multi_thread")]
async fn switched_on_its_own_routines_work_without_a_question() {
    let w = World::new(answers()).await;
    let asha = w.client("Asha Stores", "monthly").await;
    w.mv(&asha, "start").await;
    w.hours(&asha, 2.5, "2026-11-10").await;
    w.c.call("playbooks.activate", json!({"installation": w.inst})).await.unwrap();
    let routines = || async { w.c.call("routines.list", json!({})).await.unwrap() };
    let own = |all: &Value| -> Vec<Value> {
        let is = |r: &&Value| r["do"]["op"].as_str().is_some_and(|o| o.starts_with("playbooks."));
        all.as_array().unwrap().iter().filter(is).cloned().collect()
    };
    let on = own(&routines().await);
    assert_eq!(on.len(), 2, "{on:#?}");
    assert!(on.iter().all(|r| r["hands"].to_string().contains("playbook:")), "{on:#?}");

    w.to(at("2026-12-01", 5.0));
    let mut now = own(&routines().await);
    for _ in 0..200 {
        if now.iter().all(|r| r["last"].is_object() && r["last"]["outcome"] != "started") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        now = own(&routines().await);
    }
    assert_eq!(w.invoices(&asha).await.len(), 2, "the fee and the hours are drafted: {now:#?}");
    for r in &now {
        assert_eq!(r["last"]["outcome"], "done", "{r:#}");
        assert_eq!(r["failures"], 0, "{r:#}");
    }
    let asked = w.c.call("approvals.list", json!({})).await.unwrap();
    assert!(asked.as_array().unwrap().iter().all(|q| q["state"] != "pending"), "{asked:#}");
    w.k.shutdown().await;
}

// ---- What an Indian invoice must carry, filled from where the owner gave it ----

const SELLER: &str = "29ZZZZZ9999Z1Z4"; // Karnataka
const BUYER_FAR: &str = "27AAPFU0939F1ZV"; // Maharashtra

fn taxed(treatment: &str) -> Value {
    let mut a = answers();
    a["tax_treatment"] = json!(treatment);
    a["service_code"] = json!("998221");
    a["reverse_charge"] = json!(false);
    a
}

async fn one_draft(w: &World, client: &str) -> Value {
    w.to(at("2026-12-02", 4.0));
    let out = w.bill("2026-11").await.unwrap();
    assert!(out["problems"].as_array().unwrap().is_empty(), "{out:#}");
    let inv = w.invoices(client).await;
    assert_eq!(inv.len(), 1, "{inv:#?}");
    inv[0].clone()
}

async fn lacks(w: &World, invoice: &Value) -> Vec<String> {
    let c = w.c.call("money.document_check", json!({"id": invoice["id"]})).await.unwrap();
    // A draft has no number or date of issue yet: they are given when the owner issues it.
    c["missing"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m.as_str().unwrap().to_string())
        .filter(|m| m != "An invoice number" && m != "The date of issue")
        .collect()
}

/// A registered business bills a client in another state: everything is filled from where it was
/// given, and the paper lacks nothing.
#[tokio::test(flavor = "multi_thread")]
async fn a_registered_business_bills_another_state_with_everything_on_the_invoice() {
    let w = World::new(taxed("igst")).await;
    w.set_business(json!({"address": "3 Mill Lane, Bengaluru 560001", "gstin": SELLER})).await;
    let asha = w.client("Asha Stores", "monthly").await;
    let org = w.org(&asha).await;
    w.c.call("objects.update", json!({"id": org, "fields": {"tax_id": BUYER_FAR}})).await.unwrap();
    w.mv(&asha, "start").await;
    let inv = one_draft(&w, &asha).await;
    let f = &inv["fields"];
    assert_eq!(f["seller_tax_id"], SELLER);
    assert_eq!(f["buyer_tax_id"], BUYER_FAR);
    assert_eq!(f["place_of_supply"], "27");
    assert_eq!(f["reverse_charge"], false);
    assert!(f["lines"].to_string().contains("998221"), "{f}");
    assert_eq!(lacks(&w, &inv).await, Vec::<String>::new());
    w.k.shutdown().await;
}

/// The same state: CGST and SGST, with the place of supply the state of the client's GSTIN.
#[tokio::test(flavor = "multi_thread")]
async fn a_client_in_the_same_state_is_billed_cgst_and_sgst() {
    let w = World::new(taxed("cgst_sgst")).await;
    w.set_business(json!({"address": "3 Mill Lane, Mumbai 400001", "gstin": "27AAPFU0939F1ZV"})).await;
    let asha = w.client("Asha Stores", "monthly").await;
    let org = w.org(&asha).await;
    w.c.call("objects.update", json!({"id": org, "fields": {"tax_id": "27AAPFU0939F1ZV"}})).await.unwrap();
    w.mv(&asha, "start").await;
    let inv = one_draft(&w, &asha).await;
    assert_eq!(inv["fields"]["place_of_supply"], "27");
    assert_eq!(inv["fields"]["tax_treatment"], "cgst_sgst");
    assert_eq!(lacks(&w, &inv).await, Vec::<String>::new());
    w.k.shutdown().await;
}

/// A tax answer that does not fit the client's state is said, not billed.
#[tokio::test(flavor = "multi_thread")]
async fn tax_that_does_not_fit_the_clients_state_is_not_billed() {
    let w = World::new(taxed("igst")).await;
    w.set_business(json!({"address": "3 Mill Lane, Mumbai 400001", "gstin": "27AAPFU0939F1ZV"})).await;
    let asha = w.client("Asha Stores", "monthly").await;
    let org = w.org(&asha).await;
    w.c.call("objects.update", json!({"id": org, "fields": {"tax_id": "27AAPFU0939F1ZV"}})).await.unwrap();
    w.mv(&asha, "start").await;
    w.to(at("2026-12-02", 4.0));
    let out = w.bill("2026-11").await.unwrap();
    assert!(out["problems"].to_string().contains("same state as you"), "{out:#}");
    assert!(w.invoices(&asha).await.is_empty());
    w.k.shutdown().await;
}

/// A business that is not registered adds no GST: no GSTIN, place of supply, code or reverse-charge
/// answer is asked for, and the invoice lacks nothing.
#[tokio::test(flavor = "multi_thread")]
async fn an_unregistered_business_bills_without_a_gstin_and_nothing_is_missing() {
    let w = World::new(answers()).await;
    let asha = w.client("Asha Stores", "monthly").await;
    w.mv(&asha, "start").await;
    let inv = one_draft(&w, &asha).await;
    assert!(inv["fields"]["seller_tax_id"].is_null() && inv["fields"]["reverse_charge"].is_null(), "{inv:#}");
    assert_eq!(lacks(&w, &inv).await, Vec::<String>::new());
    w.k.shutdown().await;
}

/// A registered business that has not given its GSTIN, code or reverse-charge answer is asked once, in
/// words, before the first bill, and nothing is drafted until it has.
#[tokio::test(flavor = "multi_thread")]
async fn a_business_is_asked_once_for_its_details_before_the_first_bill() {
    let mut a = taxed("cgst_sgst");
    a.as_object_mut().unwrap().remove("service_code");
    let w = World::new(a).await;
    let asha = w.client("Asha Stores", "monthly").await;
    w.mv(&asha, "start").await;
    w.to(at("2026-12-02", 4.0));
    let out = w.bill("2026-11").await.unwrap();
    let said = out["problems"].to_string();
    assert!(said.contains("GSTIN") && said.contains("SAC"), "{out:#}");
    assert!(w.invoices(&asha).await.is_empty(), "nothing is drafted without them");
    let again = w.bill("2026-11").await.unwrap();
    assert!(again["problems"].to_string().contains("GSTIN"));
    let n = w.insights().await.matches("Your details are needed before the first bill").count();
    assert_eq!(n, 1, "told once, not per run: {}", w.insights().await);
    w.k.shutdown().await;
}

/// A business with no address at all is asked too, even when it adds no tax.
#[tokio::test(flavor = "multi_thread")]
async fn a_business_without_an_address_is_asked_for_it() {
    let w = World::new(answers()).await;
    w.set_business(json!({"address": ""})).await;
    let asha = w.client("Asha Stores", "monthly").await;
    w.mv(&asha, "start").await;
    w.to(at("2026-12-02", 4.0));
    let out = w.bill("2026-11").await.unwrap();
    assert!(out["problems"].to_string().contains("business address"), "{out:#}");
    assert!(w.invoices(&asha).await.is_empty());
    w.k.shutdown().await;
}

/// A client without an address is not billed and is named; everyone else is billed.
#[tokio::test(flavor = "multi_thread")]
async fn a_client_without_an_address_is_named_and_the_rest_are_billed() {
    let w = World::new(answers()).await;
    let asha = w.client("Asha Stores", "monthly").await;
    let bina = w.client("Bina Traders", "monthly").await;
    let org = w.org(&bina).await;
    w.c.call("objects.update", json!({"id": org, "fields": {"address": ""}})).await.ok();
    let blank =
        w.c.call("objects.create", json!({"type": "organisation", "fields": {"name": "Chitra Works"}}))
            .await
            .unwrap();
    let chitra = w.client("Chitra Works", "monthly").await;
    w.c.call("objects.update", json!({"id": chitra, "fields": {"customer": blank["id"]}})).await.unwrap();
    for c in [&asha, &bina, &chitra] {
        w.mv(c, "start").await;
    }
    w.to(at("2026-12-02", 4.0));
    let out = w.bill("2026-11").await.unwrap();
    let problems = out["problems"].to_string();
    assert!(problems.contains(&chitra) && problems.contains("address"), "{out:#}");
    assert!(!w.invoices(&asha).await.is_empty());
    assert!(w.invoices(&chitra).await.is_empty());
    assert!(w.insights().await.contains("Chitra Works was not billed"), "the owner is told");
    w.k.shutdown().await;
}

// ---- A second run neither fails nor sends twice ----

/// Run twice: a bill still a draft comes back as a draft to go on with. Issued, it is named apart,
/// with its number and date and whether its letter was written; one issued whose letter was never
/// written (a run stopped between issuing and the letter) is still left to do, and the next run
/// is not handed an invoice it can only fail to issue.
#[tokio::test(flavor = "multi_thread")]
async fn a_second_run_is_handed_drafts_and_the_issued_are_named_apart() {
    let w = World::new(answers()).await;
    let asha = w.client("Asha Stores", "monthly").await;
    w.mv(&asha, "start").await;
    w.to(at("2026-12-02", 4.0));
    let first = w.bill("2026-11").await.unwrap();
    assert_eq!(drafts(&first).len(), 1, "{first:#}");
    assert!(first["issued"].as_array().unwrap().is_empty());
    let id = drafts(&first)[0]["invoice"].as_str().unwrap().to_string();

    // Run again with the draft untouched: the same draft, to go on with, once.
    let again = w.bill("2026-11").await.unwrap();
    assert_eq!(drafts(&again).len(), 1, "{again:#}");
    assert_eq!(again["to_go_on"].as_array().unwrap().len(), 1);
    assert_eq!(drafts(&again)[0]["invoice"], id.as_str());

    // The owner issues it; the run stops before the letter is written. The next run does not hand it
    // back as a draft, names it apart, and still has its letter to do.
    w.c.call("money.invoice_issue", json!({"id": id})).await.unwrap();
    let after = w.bill("2026-11").await.unwrap();
    assert!(drafts(&after).is_empty(), "{after:#}");
    let issued = after["issued"].as_array().unwrap();
    assert_eq!(issued.len(), 1, "{after:#}");
    assert_eq!(issued[0]["invoice"], id.as_str());
    assert!(!issued[0]["number"].as_str().unwrap().is_empty());
    assert!(issued[0]["issue_date"].is_string());
    assert_eq!(issued[0]["letter"], "none");
    let left = after["to_go_on"].as_array().unwrap();
    assert_eq!(left.len(), 1, "the letter is still to be written: {after:#}");
    assert_eq!(left[0]["invoice"], id.as_str());
    w.k.shutdown().await;
}
