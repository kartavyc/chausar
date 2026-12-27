//! A report "since the last one" covers everything recorded after the last report of the same
//! message for the same record was really prepared, by when it was recorded, whatever day the
//! money arrived: recorded late, recorded on report day after the report, a week skipped, and the
//! same report run twice. A report that was rendered but never prepared moves nothing.

use chausar_kernel::{Ctx, Kernel, testkit};
use chausar_market::{Market, Modules, load};
use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;

fn modules() -> Vec<Box<dyn chausar_kernel::Module>> {
    vec![
        Box::new(chausar_business::Business),
        Box::new(chausar_workflows::Workflows),
        Box::new(chausar_outreach::Outreach),
        Box::new(chausar_dashboards::Dashboards),
        Box::new(chausar_agents::Agents),
        Box::new(Market::new(modules)),
    ]
}

const DAY: i64 = 86_400_000;

const MESSAGE: &str = r#"---
id: client-report
title: Report to a client
channel: email
audience: client
purpose: What was recorded for the client since their last report.
subject: "Your report"
approval: always
variables: [fields, params, metrics, listed, report]
---
Hello,

{{#if report.first}}First report, to {{ date(report.to) }}.{{else}}Since your last report on {{ date(report.last_on) }}, to {{ date(report.to) }}.{{/if}}

Recorded: {{ money(coalesce(metrics.paid_in_month, 0)) }}.
{{#each listed.paid_in_month}}- {{ item.fields.reference }}: {{ money(item.fields.amount) }}, paid on {{ date(item.fields.received_on) }}.
{{/each}}
Regards,
{{ params.business_name }}
"#;

struct World {
    k: Kernel,
    c: Ctx,
    inst: String,
    client: String,
    home: PathBuf,
}

impl World {
    async fn new() -> World {
        let m: Modules = Arc::new(modules);
        let (k, home) = chausar_market::scratch_engine(&m).await;
        let c = testkit::owner(&k);
        let mut files =
            load::read_dir(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tidy-books"))
                .unwrap();
        files.insert("messages/client-report.md".into(), MESSAGE.into());
        let answers = json!({"business_name": "Tidy Books Test", "monthly_fee": "3000", "setup_fee": "1000", "hourly_rate": "800",
            "success_share": "5", "tax_rate": "18", "desk_mailbox": "con_desk", "part_months": "full"});
        c.call("sandbox.connect", json!({"ids": ["con_desk"]})).await.unwrap();
        let p = c.call("playbooks.preview", json!({"files": files, "answers": answers})).await.unwrap();
        let v = c
            .call(
                "playbooks.install",
                json!({"files": files, "answers": answers, "fingerprint": p["fingerprint"]}),
            )
            .await
            .unwrap();
        let inst = v["installation"].as_str().unwrap().to_string();
        let client = c
            .call("objects.create", json!({"type": "tb_client", "fields": {"name": "Asha Stores", "email": "asha@example.invalid", "plan": "monthly"}}))
            .await
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();
        World { k, c, inst, client, home }
    }
    fn later(&self, ms: i64) {
        self.k.clock().advance(ms);
    }
    async fn paid(&self, minor: i64, on: &str, reference: &str) {
        self.c
            .call("objects.create", json!({"type": "tb_payment", "fields": {"client": self.client, "amount": {"minor": minor, "currency": "INR"}, "received_on": on, "reference": reference}}))
            .await
            .unwrap();
    }
    async fn render(&self) -> String {
        let v = self
            .c
            .call("playbooks.render", json!({"installation": self.inst, "message": "client-report", "record": self.client, "since_last_report": true}))
            .await
            .unwrap();
        v["body"].as_str().unwrap().to_string()
    }
    /// Render and hand the text to outreach, as a workflow's next step does. Returns the text and
    /// whether outreach made a new sequence of it (a report still waiting is not replaced).
    async fn prepare(&self) -> (String, bool) {
        let text = self.render().await;
        let out = self
            .c
            .call(
                "outreach.start",
                json!({
                "recipient": {"address": "asha@example.invalid", "name": "Asha", "channel": "email"},
                "from": {"connection_id": "con_desk"},
                "about": {"type": "tb_client", "id": self.client},
                "purpose": "service",
                "basis": {"type": "tb_client", "id": self.client},
                "steps": [{"subject": "Your report", "text": text}],
                "approval": "each"}),
            )
            .await;
        // While the last report still waits, another one is refused, not dropped without a word.
        let new = match out {
            Ok(v) => v["existing"] != json!(true),
            Err(e) => {
                assert_eq!(
                    e.message,
                    "A message to them about this is still open, so this one was not made."
                );
                false
            }
        };
        (text, new)
    }
    /// The report is dealt with (sent, or stopped by the owner), so the next one is a new sequence.
    async fn settle(&self) {
        let a = self.c.call("outreach.about", json!({"type": "tb_client", "id": self.client})).await.unwrap();
        for s in a["sequences"].as_array().cloned().unwrap_or_default() {
            if s["state"] != "stopped" && s["state"] != "done" {
                let _ = self.c.call("outreach.stop", json!({"id": s["id"]})).await;
            }
        }
    }
    async fn end(self) {
        self.k.shutdown().await;
        let _ = std::fs::remove_dir_all(self.home);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_report_covers_everything_recorded_since_the_last_one_was_prepared() {
    let w = World::new().await;
    w.paid(100_000, "2026-12-10", "UTR-A").await;
    w.later(60_000);

    // The first report covers everything so far.
    let (first, new) = w.prepare().await;
    assert!(new && first.contains("First report") && first.contains("UTR-A"), "{first}");

    // The same report run twice while the first still waits: outreach keeps the first, so the
    // second was never prepared and moves nothing.
    w.later(60_000);
    let (_, new) = w.prepare().await;
    assert!(!new, "outreach made a second sequence");
    w.settle().await;

    // Report day itself: recorded after the report, so in the next one.
    w.later(60_000);
    w.paid(200_000, "2026-12-16", "UTR-B").await;

    // Rendered but never prepared: moves nothing.
    w.later(7 * DAY);
    let looked = w.render().await;
    assert!(looked.contains("UTR-B") && !looked.contains("UTR-A"), "{looked}");
    assert!(looked.contains("Since your last report on 16 December 2026"), "{looked}");

    // A week skipped, and money that arrived long ago recorded late: both in the next report.
    w.later(7 * DAY);
    w.paid(300_000, "2026-11-28", "UTR-C").await;
    w.later(60_000);
    let (late, new) = w.prepare().await;
    assert!(new);
    assert!(late.contains("UTR-B") && late.contains("UTR-C") && !late.contains("UTR-A"), "{late}");
    assert!(late.contains("paid on 28 November 2026"), "{late}");
    assert!(late.contains("Since your last report on 16 December 2026, to 30 December 2026"), "{late}");
    assert!(late.contains("Recorded: ₹5,000"), "{late}");
    w.settle().await;

    // Run again the same day: nothing is counted twice, and it says since when.
    w.later(60_000);
    let (again, new) = w.prepare().await;
    assert!(new);
    assert!(!again.contains("UTR-B") && !again.contains("UTR-C"), "{again}");
    assert!(
        again.contains("Since your last report on 30 December 2026") && again.contains("Recorded: ₹0"),
        "{again}"
    );
    w.end().await;
}
