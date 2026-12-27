//! A plan is switched on with the whole engine: the real playbooks, dashboards, workflows, routines and
//! files. What the list said is there afterwards, and nothing that was said to wait has started.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use chausar_kernel::testkit::{self, START};
use chausar_kernel::{Actor, Clock, Kernel, Module};
use chausar_providers::testkit::{Scripted, Seen, answer, data};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const PLAYBOOK: &str = "overdue-payment-follow-up";

struct Desk {
    k: Kernel,
    clock: Clock,
    ws: String,
}
impl Desk {
    async fn new() -> Desk {
        let brain = Scripted::replying(|s: &Seen| {
            if s.output_schema.is_some() {
                return vec![data(
                    json!({"findings": [{"number": 1, "met": true, "evidence": "Twenty are listed."}]}),
                )];
            }
            vec![answer("Twenty firms, each with what to say.")]
        });
        let mut all: Vec<Box<dyn Module>> = chausar_engine::modules();
        all.retain(|m| m.name() != "providers");
        all.push(Box::new(chausar_providers::testkit::module(brain)));
        let clock = Clock::manual(START);
        let k = testkit::open(testkit::temp_home(), clock.clone(), all);
        k.start().await.expect("starts");
        let ws = testkit::first_workspace(&k);
        Desk { k, clock, ws }
    }
    async fn ok(&self, op: &str, i: Value) -> Value {
        let c = self.k.ctx(Actor::Owner, Some(&self.ws));
        c.call(op, i).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
    }
}

/// A whole plan as the person would leave it, with one of everything switching on can make.
fn whole(playbook: bool) -> Value {
    let step = |id: &str, kind: &str, title: &str, config: Value| json!({"id": id, "kind": kind, "title": title, "config": config});
    let flow = json!({
        "nodes": [
            step("start", "trigger", "Start", json!({"on": "manual"})),
            step("ask", "agent", "Ask the scout", json!({"agent_id": "agent:Scout", "prompt": "Put the list in order."}))
        ],
        "edges": [{"from": "start", "to": "ask"}]
    });
    let mut v = json!({
        "title": "Overdue invoices for small firms",
        "problem": "Small firms wait months for their money and have nobody to ask for it.",
        "offer": "Polite reminders every week, and a report of what came in.",
        "customers": {"who": "Firms with ten to fifty people", "found": "Two accountants nearby", "example": "A printer with forty open invoices"},
        "reach": ["Speak to two accountants"],
        "why_you": "You kept the books of two firms.",
        "delivery": ["Read the list of invoices", "Write the reminders", "Report on Friday"],
        "pricing": "Paid at the start of each month.",
        "figures": {
            "paid": "monthly", "currency": "INR",
            "price": {"amount": 4000}, "customers": {"number": 6}, "hours_each": {"number": 5},
            "costs_each": [{"what": "Telephone", "amount": 200}], "costs_monthly": [{"what": "Mailbox", "amount": 500}]
        },
        "milestones": [{"what": "Two firms pay", "by": "2026-03-01", "sign": "Two payments written down"}],
        "duties": [{"who": "you", "does": "Speaks with the firms"}, {"who": "scout", "does": "Keeps the list"}],
        "risks": [{"what": "Firms stop after a month", "sign": "Nobody opens the report", "then": "Ask them why"}],
        "quality": [{"what": "No reminder to somebody who has paid", "evidence": "The list of payments"}],
        "week": [{"what": "Firms spoken to", "target": 3}],
        "day": ["Speak to one firm"],
        "numbers": ["Firms that pay"],
        "first_task": {"title": "A list of twenty firms to ask", "brief": "List twenty firms.", "outcome": "A page with twenty firms", "agent": "Scout"},
        "parts": {
            "agents": [{"name": "Scout", "role": "Finds firms", "instructions": "Keep the list of firms. Ask before writing to anybody."}],
            "workflows": [{"title": "After a call", "does": "Puts the list in order.", "definition": flow}],
            "routines": [{"title": "Monday look ahead", "cron": "0 9 * * 1", "asks": "Say which firms to speak to.", "agent": "Scout"}],
            "dashboards": [{"title": "My firms", "template": "customers"}],
            "tasks": [{"title": "Ask the accountant", "brief": "Ask who waits for money.", "who": "you", "by": "2026-01-20"}]
        }
    });
    if playbook {
        v["playbook"] = json!(PLAYBOOK);
        v["answers"] = json!({
            "business_name": "Ledgerline Services", "owner_name": "Priya Nair", "city": "Pune", "monthly_fee": "4000",
            "accounts_kept_years": 8, "part_months": "by_days", "success_share": 5, "payment_details": "Ledgerline Services, UPI ledgerline@upi"
        });
    }
    v
}

impl Desk {
    async fn plan(&self, playbook: bool) -> String {
        let p = self.ok("plans.save", json!({"changes": whole(playbook), "why": "Written by hand"})).await;
        assert_eq!(p["plan"]["state"], "ready", "{:#}", p["plan"]);
        p["plan"]["id"].as_str().expect("an id").into()
    }
    /// Switch it on with what the list says, and wait for the end of it.
    async fn switch_on(&self, plan: &str) -> Value {
        let seen = self.ok("plans.preview", json!({ "id": plan })).await;
        assert_eq!(seen["can"], true, "{:#}", seen["unsettled"]);
        self.ok("plans.activate", json!({"id": plan, "fingerprint": seen["fingerprint"]})).await;
        let start = Instant::now();
        loop {
            let p = self.ok("plans.get", json!({ "id": plan })).await;
            if matches!(p["switching"]["state"].as_str(), Some("done" | "undone")) {
                assert_eq!(
                    (&p["state"], &p["switching"]["state"]),
                    (&json!("active"), &json!("done")),
                    "{p:#}"
                );
                return p;
            }
            assert!(start.elapsed() < Duration::from_secs(120), "it did not end: {:#}", p["switching"]);
            self.clock.advance(5_000);
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}
fn called<'a>(all: &'a Value, title: &str) -> &'a Value {
    let found = all.as_array().into_iter().flatten().find(|x| x["title"] == title || x["name"] == title);
    found.unwrap_or_else(|| panic!("no {title} in {all:#}"))
}
fn shown<'a>(seen: &'a Value, title: &str, label: &str) -> &'a str {
    let lines = called(&seen["items"], title)["shown"].as_array().expect("lines");
    let l = lines.iter().find(|s| s["label"] == label).unwrap_or_else(|| panic!("no {label} for {title}"));
    l["text"].as_str().expect("words")
}

#[tokio::test(flavor = "multi_thread")]
async fn what_the_list_said_is_there_and_what_was_to_wait_waits() {
    let d = Desk::new().await;
    let plan = d.plan(false).await;
    let seen = d.ok("plans.preview", json!({ "id": plan })).await;
    // What the real dashboard shows, the real workflow's steps, and the real agent's settings.
    assert!(shown(&seen, "My firms", "Shows").lines().count() > 1, "{seen:#}");
    assert!(shown(&seen, "After a call", "Steps").contains("Put the list in order."), "{seen:#}");
    assert!(shown(&seen, "Scout", "Level").starts_with("Prepare"), "{seen:#}");
    assert!(
        d.ok("dashboards.list", json!({}))
            .await
            .as_array()
            .expect("a list")
            .iter()
            .all(|x| x["title"] != "My firms"),
        "looking makes nothing"
    );

    d.switch_on(&plan).await;
    called(&d.ok("dashboards.list", json!({})).await, "My firms");
    let flow = called(&d.ok("workflows.list", json!({})).await["workflows"], "After a call").clone();
    assert_eq!(flow["live_version"], json!(null), "a draft: {flow:#}");
    let routine = called(&d.ok("routines.list", json!({})).await, "Monday look ahead").clone();
    assert_eq!(routine["state"], "active", "{routine:#}");
    let scout = called(&d.ok("agents.list", json!({})).await, "Scout").clone();
    assert_eq!((&routine["do"]["agent_id"], &scout["autonomy"]), (&scout["id"], &json!("prepare")));
    called(&d.ok("tasks.list", json!({})).await, "Ask the accountant");
    // Nothing left this computer and nothing waits for a yes.
    assert_eq!(d.ok("approvals.list", json!({})).await, json!([]));
}

/// The playbooks that come with Chausar ask for a mailbox of one's own. The person is shown what can be
/// chosen, a wrong answer is asked again, and the playbook is added switched off.
#[tokio::test(flavor = "multi_thread")]
async fn a_real_playbook_is_answered_added_and_left_switched_off() {
    let d = Desk::new().await;
    let plan = d.plan(true).await;
    let asked = |seen: &Value| -> Vec<Value> {
        seen["unsettled"]
            .as_array()
            .expect("a list")
            .iter()
            .filter(|u| u["kind"] == "question")
            .cloned()
            .collect()
    };
    let seen = d.ok("plans.preview", json!({ "id": plan })).await;
    let q = asked(&seen);
    assert_eq!(
        (q.len(), &q[0]["name"], &q[0]["ask"]["kind"]),
        (1, &json!("desk_mailbox"), &json!("connection"))
    );
    assert_eq!((&q[0]["ask"]["choices"], &seen["can"]), (&json!([]), &json!(false)));

    // A mailbox is connected, and something is answered wrongly.
    d.k.db()
        .write(|tx| {
            tx.execute("INSERT INTO connections(id,workspace_id,connector,label,method,state,scopes,config,created_at,updated_at) VALUES('con_priya',?,'mail','Priya','password','ready','[]','{}',0,0)", [&d.ws])?;
            Ok(())
        })
        .expect("a mailbox");
    let mut answers = whole(true)["answers"].clone();
    answers["monthly_fee"] = json!("a lot");
    d.ok("plans.save", json!({"id": plan, "changes": {"answers": answers}})).await;
    let seen = d.ok("plans.preview", json!({ "id": plan })).await;
    let q = asked(&seen);
    let mailbox = q.iter().find(|q| q["name"] == "desk_mailbox").expect("still asked");
    assert_eq!(mailbox["ask"]["choices"][0]["connection_id"], "con_priya");
    let fee = q.iter().find(|q| q["name"] == "monthly_fee").expect("asked again");
    assert_eq!((&fee["wrong"], &fee["ask"]["kind"]), (&json!("a lot"), &json!("money")));

    answers["monthly_fee"] = json!("4000");
    answers["desk_mailbox"] = json!("con_priya");
    d.ok("plans.save", json!({"id": plan, "changes": {"answers": answers}})).await;
    let seen = d.ok("plans.preview", json!({ "id": plan })).await;
    let lines = seen["playbook"]["shown"].as_array().expect("lines");
    assert!(lines.iter().any(|s| s["label"] == "Allows without asking you"), "{:#}", seen["playbook"]);

    d.switch_on(&plan).await;
    let all = d.ok("playbooks.installed", json!({})).await["installations"].clone();
    let desk = called(&all, "Overdue invoice follow-up desk");
    assert_ne!(desk["state"], "active", "{desk:#}");
    let routines = d.ok("routines.list", json!({})).await;
    let on: Vec<&str> = routines
        .as_array()
        .expect("a list")
        .iter()
        .filter(|r| r["state"] == "active")
        .filter_map(|r| r["title"].as_str())
        .collect();
    assert_eq!(on, ["Monday look ahead"], "only the plan's own routine runs");
    assert_eq!(d.ok("approvals.list", json!({})).await, json!([]));
}

/// The plan on paper, in its forms and both languages, kept as files of the workspace. With
/// `CHAUSAR_PAPER` set to a folder they are put there too, to be looked at.
#[tokio::test(flavor = "multi_thread")]
async fn a_plan_on_paper_says_what_the_screen_says() {
    let d = Desk::new().await;
    let plan = d.plan(false).await;
    for (format, language) in [("md", "en"), ("md", "hi"), ("docx", "en"), ("pdf", "en"), ("pdf", "hi")] {
        let f = d.ok("plans.print", json!({"id": plan, "format": format, "language": language})).await;
        assert!(
            f["path"].as_str().is_some_and(|p| p.starts_with("Plans/Overdue invoices for small firms v1.")),
            "{f:#}"
        );
        let file = d.ok("files.read", json!({"id": f["id"], "encoding": "base64"})).await;
        let bytes =
            file["base64"].as_str().or(file["text"].as_str()).map(|b| STANDARD.decode(b).expect("base64"));
        let bytes = bytes.unwrap_or_else(|| panic!("no bytes in {file:#}"));
        if let Ok(out) = std::env::var("CHAUSAR_PAPER") {
            std::fs::write(format!("{out}/plan-{language}.{format}"), &bytes).expect("kept");
        }
        if format != "md" {
            let begins: &[u8] = if format == "pdf" { b"%PDF" } else { b"PK" };
            assert!(bytes.starts_with(begins), "{format} {language}");
            continue;
        }
        let text = String::from_utf8(bytes).expect("words");
        let said = if language == "hi" {
            ["यह मानी हुई बातों का हिसाब है, कमाई का वादा नहीं।", "1 मार्च 2026", "हमारा अनुमान", "₹743 |"]
        } else {
            [
                "These are sums over assumptions, not a promise of income.",
                "1 Mar 2026",
                "our estimate",
                "₹743 |",
            ]
        };
        for s in said {
            assert!(text.contains(s), "{s} in {text}");
        }
    }
}
