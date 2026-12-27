//! Stand-ins for the operations other crates own, with the answers they really give, so that the
//! numbers drawn here can be checked against known inputs. `NOW` is the kernel clock's start in tests.
use chausar_kernel::{Ctx, Migration, Module, Op, Setup};
use serde_json::{Value, json};

pub struct Others;
#[async_trait::async_trait]
impl Module for Others {
    fn name(&self) -> &'static str {
        "others_for_test"
    }
    fn migrations(&self) -> Vec<Migration> {
        vec![]
    }
    fn register(&self, s: &mut Setup) {
        s.ops.add(Op::read("runs.list", "Runs"), |c: Ctx, _: Value| async move {
            let now = c.k.now();
            let run = |id: &str, state: &str, agent: &str, ago: i64| {
                json!({"id": id, "state": state, "agent_id": agent, "kind": "work", "created_at": now - ago * 3_600_000})
            };
            Ok(json!([
                run("r1", "done", "ag_a", 1),
                run("r2", "done", "ag_a", 2),
                run("r3", "failed", "ag_b", 3),
                run("r4", "done", "ag_b", 24 * 40), // too old for the window
            ]))
        });
        s.ops.add(Op::read("usage.summary", "Usage"), |_: Ctx, i: Value| async move {
            let by = i["by"].as_str().unwrap_or("day").to_string();
            Ok(json!([
                {"key": "m1", "label": format!("{by} one"), "tokens_in": 1000, "tokens_cached": 0, "tokens_out": 200,
                 "cost_micros": 25_000, "turns_without_cost": 0, "turns_without_tokens": 0, "turns": 3, "runs": 1},
                {"key": "m2", "label": null, "tokens_in": 50, "tokens_cached": 0, "tokens_out": 10,
                 "cost_micros": null, "turns_without_cost": 1, "turns_without_tokens": 0, "turns": 1, "runs": 1}
            ]))
        });
        s.ops.add(Op::read("workflows.runs", "Workflow runs"), |c: Ctx, _: Value| async move {
            let now = c.k.now();
            let run = |id: &str, title: &str, state: &str| {
                json!({"id": id, "title": title, "state": state, "created_at": now - 3_600_000})
            };
            Ok(json!({"runs": [run("w1", "Chase invoices", "done"), run("w2", "Chase invoices", "failed"),
                               run("w3", "Welcome mail", "done")], "next": null}))
        });
    }
}
