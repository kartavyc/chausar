//! Every shipped package, installed and used the way an owner would use it.

use super::common::*;
use chausar_providers::testkit::{Scripted, answer, call};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

async fn listed(d: &Desk, kind: &str) -> Vec<String> {
    let found = d.ok("market.search", json!({"kind": kind})).await;
    found["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["source"]["id"] == "chausar")
        .map(|i| i["id"].as_str().unwrap().to_string())
        .collect()
}

fn day(d: &Desk, offset: i64) -> String {
    let ms = d.k.now() + offset * 86_400_000;
    chrono::DateTime::from_timestamp_millis(ms).unwrap().format("%Y-%m-%d").to_string()
}

async fn seed(d: &Desk) {
    let spent = day(d, -3);
    let c = d.ok("objects.create", json!({"type": "customer", "fields": {"name": "Meera Textiles", "email": "accounts@meera.example"}})).await;
    let inv = d
        .ok("money.invoice_create", json!({"customer": c["id"], "currency": "INR", "lines": [{"description": "Shop fit-out design", "unit_minor": 4_500_000}]}))
        .await;
    d.ok("money.invoice_issue", json!({"id": inv["id"]})).await;
    d.ok("money.expense_record", json!({"description": "Drawing paper", "amount_minor": 120_000, "spent_on": spent, "category": "office", "vendor": "Paper House"})).await;
    // Two months on, the invoice is late.
    d.k.clock().advance(60 * 86_400_000);
    d.ok("objects.create", json!({"type": "lead", "fields": {"name": "Ravi Kumar", "email": "ravi@example.com", "source": "website"}})).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn every_agent_installs_with_its_skills_and_does_its_work() {
    // Every shipped agent can look records up; the model does that, then answers from it.
    let brain = Scripted::replying(|s| {
        if s.text().contains("needs doing today") && s.tools.iter().any(|t| t == "objects.query") {
            vec![call("objects.query", json!({"type": "invoice", "limit": 5}))]
        } else {
            vec![answer("Done from the records.")]
        }
    });
    let d = Desk::with(brain).await;
    seed(&d).await;
    let agents = listed(&d, "agent").await;
    assert_eq!(agents.len(), 5, "{agents:?}");
    for id in agents {
        let inst = d.install("agent", &id, None, json!({})).await;
        let agent = inst["items"][0]["id"].as_str().unwrap().to_string();
        let a = d.ok("agents.get", json!({"id": agent})).await;
        assert_eq!(a["autonomy"], "prepare", "{id}");
        let page = d.get("agent", &id, None).await;
        let own: Vec<String> = page["needs"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|n| n["kind"] == "package")
            .map(|n| n["id"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(a["skills"].as_array().unwrap().len(), own.len(), "{id}: its skills are given to it");
        let before = d.brain.seen().len();
        let out = match d.c.call("agents.ask", json!({"agent_id": agent, "prompt": "Go through what needs doing today.", "tools": ["objects.query"]})).await {
            Ok(v) => v,
            Err(e) => panic!("{id}: {} {:?}", e.message, d.brain.seen()[before..].iter().map(|s| (s.tools.clone(), s.results.iter().map(|r| r.as_ref().map(|_| ()).map_err(|e| e.message.clone())).collect::<Vec<_>>())).collect::<Vec<_>>()),
        };
        assert_eq!(
            out["text"],
            "Done from the records.",
            "{id}: {out} {:?}",
            d.brain.seen().last().map(|s| s.tools.clone())
        );
        let seen = &d.brain.seen()[before..];
        assert!(
            seen.iter().any(|s| s.results.iter().any(|r| r.is_ok())),
            "{id}: its tool ran: {:?}",
            seen.last().map(|s| &s.results)
        );
        // Its own instructions reached the model.
        let words = shipped("agents", &id)["instructions.md"].lines().next().unwrap().to_string();
        assert!(seen.iter().any(|s| s.system.contains(&words)), "{id}: its instructions were not given");
    }
    // The front desk waits for its mail connection and says so.
    let mine = d.ok("market.installed", json!({"kind": "agent"})).await;
    let desk = mine["items"].as_array().unwrap().iter().find(|i| i["id"] == "front-desk").unwrap();
    assert_eq!(desk["installed"]["health"]["state"], "needs_you", "{desk:#}");
    assert_eq!(desk["installed"]["health"]["next"]["action"], "connect");
}

#[tokio::test(flavor = "multi_thread")]
async fn every_skill_installs_and_reads_as_written() {
    let d = Desk::new().await;
    for id in listed(&d, "skill").await {
        let inst = d.install("skill", &id, None, json!({})).await;
        assert_eq!(inst["health"]["state"], "working", "{id}: {inst:#}");
        let read = d.ok("skills.read", json!({"name": id})).await;
        let file = shipped("skills", &id)["SKILL.md"].clone();
        let heading = file.lines().find(|l| l.starts_with("# ")).unwrap().to_string();
        assert!(read.to_string().contains(&heading[2..]), "{id}");
        d.ok("market.remove", json!({"installation": inst["installation"]})).await;
    }
}

async fn finished(d: &Desk, run: &str) -> Value {
    let start = Instant::now();
    loop {
        let v = d.ok("workflows.run_get", json!({"id": run})).await;
        if ["done", "failed", "cancelled"].contains(&v["state"].as_str().unwrap()) {
            return v;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "run did not finish: {v:#}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

async fn tasks(d: &Desk) -> Vec<String> {
    let t = d.ok("tasks.list", json!({})).await;
    let rows = t.get("tasks").cloned().unwrap_or(t);
    rows.as_array().unwrap().iter().map(|t| t["title"].as_str().unwrap_or_default().to_string()).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn every_workflow_installs_as_a_draft_and_runs_once_published() {
    let d = Desk::with(Scripted::replying(|_| {
        vec![answer("Money in: none. Owed: INR 45,000.00, 62 days late.")]
    }))
    .await;
    seed(&d).await;
    let ids = listed(&d, "workflow").await;
    assert_eq!(ids.len(), 4, "{ids:?}");
    for id in ids {
        let inst = d.install("workflow", &id, None, json!({})).await;
        let wf = inst["items"][0]["id"].as_str().unwrap().to_string();
        // Nothing runs until the owner publishes it.
        assert!(inst["steps"].to_string().contains("publish"), "{id}: {}", inst["steps"]);
        let w = d.ok("workflows.get", json!({"id": wf})).await;
        assert!(w["live_version"].is_null(), "{id}");
        d.ok("workflows.publish", json!({"id": wf})).await;
        let before = tasks(&d).await.len();
        if id == "new-lead-first-reply" {
            d.ok("objects.create", json!({"type": "lead", "fields": {"name": "Asha Rao", "email": "asha@example.com", "source": "referral"}})).await;
            let start = Instant::now();
            while !tasks(&d).await.iter().any(|t| t == "Answer Asha Rao") {
                assert!(
                    start.elapsed() < Duration::from_secs(20),
                    "no task for the new lead: {:?}",
                    tasks(&d).await
                );
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            continue;
        }
        let run = d.ok("workflows.run", json!({"id": wf})).await;
        let v = finished(&d, run["id"].as_str().unwrap()).await;
        assert_eq!(v["state"], "done", "{id}: {:#}", v);
        let now = tasks(&d).await;
        assert!(now.len() > before, "{id} put nothing on the board: {now:?} {:#}", v["steps"]);
        match id.as_str() {
            "late-invoices-weekly" => {
                assert!(now.iter().any(|t| t.starts_with("Ask for payment of invoice")))
            }
            "month-end-close" => assert!(now.iter().any(|t| t == "Match last month's bank lines")),
            "friday-money-note" => assert!(now.iter().any(|t| t == "Money note for the week")),
            _ => {}
        }
        let page = d.get("workflow", &id, None).await;
        assert_eq!(page["installed"]["health"]["state"], "working", "{id}: {:#}", page["installed"]);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn every_dashboard_installs_and_shows_real_figures() {
    let d = Desk::new().await;
    seed(&d).await;
    let ids = listed(&d, "dashboard").await;
    assert_eq!(ids.len(), 3, "{ids:?}");
    for id in ids {
        let inst = d.install("dashboard", &id, None, json!({})).await;
        let dash = inst["items"][0]["id"].as_str().unwrap().to_string();
        let data = d.ok("dashboards.data", json!({"id": dash})).await;
        assert!(!data.to_string().contains("\"error\":\""), "{id}: {data:#}");
        assert_eq!(inst["health"]["state"], "working", "{id}: {inst:#}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn every_mcp_entry_says_what_it_runs_and_what_it_may_do() {
    let d = Desk::new().await;
    let ids = listed(&d, "mcp").await;
    assert_eq!(ids.len(), 10, "{ids:?}");
    for id in ids {
        let p = d.get("mcp", &id, None).await;
        let powers = p["powers"].as_array().unwrap();
        assert!(!powers.is_empty(), "{id}");
        assert!(p["licence"].as_str().unwrap().len() > 2, "{id}");
        assert!(p["homepage"].as_str().unwrap().starts_with("https://"), "{id}");
        let words = p["powers"].to_string();
        assert!(
            words.contains("on this computer") || words.contains("Sends what agents give it to"),
            "{id}: {words}"
        );
        // Worst first.
        let rank = |e: &str| {
            ["read", "fetch", "write", "act", "delete", "send", "publish", "spend", "admin"]
                .iter()
                .position(|x| *x == e)
                .unwrap()
        };
        let order: Vec<usize> = powers.iter().map(|x| rank(x["effect"].as_str().unwrap())).collect();
        assert!(order.windows(2).all(|w| w[0] >= w[1]), "{id}: {order:?}");
    }
    let stripe = d.get("mcp", "stripe", None).await;
    assert_eq!(stripe["powers"][0]["effect"], "spend");
    assert_eq!(stripe["values"][0]["secret"], true);
}
