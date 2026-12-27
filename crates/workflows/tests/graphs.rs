//! Random small workflows on the real engine, checked against a plain reading of the rules: every
//! run ends, a step runs at most once per round, and it runs exactly when one of its paths arrives.

mod common;
use common::*;
use proptest::prelude::*;
use proptest::strategy::ValueTree;
use proptest::test_runner::{Config, RngAlgorithm, TestRng, TestRunner};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq)]
enum What {
    Put,
    /// Goes `yes` or `no`.
    Fork(bool),
    /// Three ways.
    Pick(u8),
    /// Fails, and has a path for it.
    Trip,
}
#[derive(Debug, Clone)]
struct Step {
    what: What,
    any: bool,
    /// Which earlier steps lead here, and by which of their ways.
    from: Vec<(usize, u8)>,
}
#[derive(Debug, Clone)]
struct Graph {
    steps: Vec<Step>,
    /// Rounds of a loop around all of it, or none.
    rounds: Option<u8>,
}
fn graph() -> impl Strategy<Value = Graph> {
    let what = prop_oneof![
        3 => Just(What::Put),
        2 => any::<bool>().prop_map(What::Fork),
        1 => (0u8..3).prop_map(What::Pick),
        1 => Just(What::Trip),
    ];
    let step = (
        what,
        proptest::bool::weighted(0.25),
        prop::collection::vec((any::<prop::sample::Index>(), 0u8..3), 1..4),
    );
    (prop::collection::vec(step, 1..9), proptest::option::weighted(0.4, 1u8..4)).prop_map(|(raw, rounds)| {
        let steps = raw
            .into_iter()
            .enumerate()
            .map(|(i, (what, any, from))| {
                // Step 0 is the start.
                let mut f: Vec<(usize, u8)> =
                    from.into_iter().map(|(x, way)| (x.index(i + 1), way)).collect();
                f.sort_unstable();
                f.dedup();
                Step { what, any, from: f }
            })
            .collect();
        Graph { steps, rounds }
    })
}
fn ways(w: Option<What>) -> &'static [&'static str] {
    match w {
        Some(What::Fork(_)) => &["yes", "no"],
        Some(What::Pick(_)) => &["a", "b", "other"],
        Some(What::Trip) => &["out", "error"],
        _ => &["out"],
    }
}
impl Graph {
    fn what(&self, i: usize) -> Option<What> {
        i.checked_sub(1).map(|i| self.steps[i].what)
    }
    fn edges(&self) -> BTreeSet<(usize, &'static str, usize)> {
        let mut out = BTreeSet::new();
        for (i, s) in self.steps.iter().enumerate() {
            for (from, way) in &s.from {
                let w = ways(self.what(*from));
                out.insert((*from, w[*way as usize % w.len()], i + 1));
            }
        }
        out
    }
    /// The rules, read plainly.
    fn should_run(&self) -> BTreeSet<usize> {
        let taken = |i: usize| match self.what(i) {
            Some(What::Fork(y)) => {
                if y {
                    "yes"
                } else {
                    "no"
                }
            }
            Some(What::Pick(n)) => ["a", "b", "other"][n as usize],
            Some(What::Trip) => "error",
            _ => "out",
        };
        let mut ran = BTreeSet::from([0]);
        for i in 1..=self.steps.len() {
            if self.edges().iter().any(|(f, way, to)| *to == i && ran.contains(f) && taken(*f) == *way) {
                ran.insert(i);
            }
        }
        ran
    }
    fn definition(&self) -> Value {
        let inside = self.rounds.is_some();
        let tag = if inside { " {{ index }}" } else { "" };
        let mut nodes = vec![start()];
        if let Some(n) = self.rounds {
            nodes.push(node("each", "each", json!({"items": (0..n).collect::<Vec<_>>(), "concurrency": 3})));
        }
        for (i, s) in self.steps.iter().enumerate() {
            let id = format!("s{}", i + 1);
            let mut n = match s.what {
                What::Put => tool(&id, "shop.put", json!({"text": format!("{id}{tag}")})),
                What::Fork(y) => node(&id, "condition", json!({"rules": [{"value": y, "op": "is_true"}]})),
                What::Pick(k) => node(
                    &id,
                    "switch",
                    json!({"value": k, "cases": [{"id": "a", "label": "A", "op": "eq", "to": 0}, {"id": "b", "label": "B", "op": "eq", "to": 1}]}),
                ),
                What::Trip => {
                    let mut n = tool(&id, "shop.broken", json!({}));
                    n["on_error"] = json!("branch");
                    n
                }
            };
            if s.any {
                n["join"] = json!("any");
            }
            nodes.push(n);
        }
        let name = |i: usize| {
            if i == 0 { if inside { "each".into() } else { "start".to_string() } } else { format!("s{i}") }
        };
        let mut edges: Vec<Value> = self
            .edges()
            .into_iter()
            .map(|(f, way, to)| {
                let port = if f == 0 && inside { "item" } else { way };
                if port == "out" {
                    json!({"from": name(f), "to": name(to)})
                } else {
                    json!({"from": name(f), "port": port, "to": name(to)})
                }
            })
            .collect();
        if inside {
            edges.push(json!({"from": "start", "to": "each"}));
        }
        json!({"nodes": nodes, "edges": edges})
    }
}

async fn try_one(b: &Bench, g: &Graph) -> Result<(), String> {
    b.w.done.lock().unwrap().clear();
    let saved = b.op("workflows.save", json!({"title": "G", "definition": g.definition()})).await;
    if let Err(e) = b.owner().call("workflows.publish", json!({"id": saved["id"]})).await {
        return Err(format!("does not validate: {:?}", e.data));
    }
    let run = b.run(saved["id"].as_str().unwrap(), json!({})).await;
    let v = b.until(&run, &["done", "failed"]).await;
    if v["state"] != "done" {
        return Err(format!("ended as {}: {}", v["state"], v["error"]));
    }
    let rows =
        b.sql(&format!("SELECT node_id||'@'||iter||'='||state FROM workflow_steps WHERE run_id='{run}'"));
    let mut seen: BTreeMap<String, u32> = BTreeMap::new();
    for r in &rows {
        *seen.entry(r.split('=').next().unwrap().into()).or_default() += 1;
    }
    if let Some((k, n)) = seen.iter().find(|(_, n)| **n > 1) {
        return Err(format!("{k} has {n} rows"));
    }
    let iters: Vec<String> = match g.rounds {
        Some(n) => (0..n).map(|i| format!("each:{i}")).collect(),
        None => vec![String::new()],
    };
    let should = g.should_run();
    let mut puts = vec![];
    for (r, iter) in iters.iter().enumerate() {
        for i in 1..=g.steps.len() {
            let ran = rows.iter().any(|x| {
                [format!("s{i}@{iter}=done"), format!("s{i}@{iter}=failed"), format!("s{i}@{iter}=handled")]
                    .contains(x)
            });
            if ran != should.contains(&i) {
                return Err(format!("s{i} in round \"{iter}\" ran: {ran}. {rows:?}"));
            }
            if ran && g.steps[i - 1].what == What::Put {
                puts.push(if g.rounds.is_some() { format!("put s{i} {r}") } else { format!("put s{i}") });
            }
        }
    }
    puts.sort();
    if b.w.done() != puts {
        return Err(format!("did {:?}, not {puts:?}", b.w.done()));
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn random_graphs_end_and_run_each_step_once() {
    let cases: u32 = std::env::var("GRAPHS").ok().and_then(|n| n.parse().ok()).unwrap_or(150);
    let mut runner =
        TestRunner::new_with_rng(Config::default(), TestRng::deterministic_rng(RngAlgorithm::ChaCha));
    let strategy = graph();
    let b = Bench::new().await;
    for n in 0..cases {
        let mut tree = strategy.new_tree(&mut runner).unwrap();
        if let Err(first) = try_one(&b, &tree.current()).await {
            // Find the smallest one that still goes wrong.
            let (mut best, mut why) = (tree.current(), first);
            let mut more = tree.simplify();
            for _ in 0..200 {
                if !more {
                    break;
                }
                let g = tree.current();
                more = match try_one(&b, &g).await {
                    Err(e) => {
                        (best, why) = (g, e);
                        tree.simplify()
                    }
                    Ok(()) => tree.complicate(),
                };
            }
            panic!(
                "graph {n}: {why}\n{best:#?}\n{}",
                serde_json::to_string_pretty(&best.definition()).unwrap()
            );
        }
    }
}
