//! A small shop with real effects to count, and a way to pull the plug at any moment.
#![allow(dead_code)]

use async_trait::async_trait;
use chausar_kernel::clock::Clock;
use chausar_kernel::op::ToolSource;
use chausar_kernel::testkit;
use chausar_kernel::*;
use chausar_workflows::Workflows;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Everything outside Chausar. It survives a crash and remembers what really happened.
#[derive(Default)]
pub struct World {
    pub done: Mutex<Vec<String>>,
    /// Only calls from the living process reach the world.
    pub epoch: AtomicU32,
    /// Whether the mail app is signed in.
    pub signed_in: AtomicBool,
    /// How many more times `shop.flaky` fails.
    pub failures: AtomicU32,
    /// A correction made synchronously inside the next clock check.
    pub correction: AtomicI64,
    pub working: AtomicUsize,
    pub most: AtomicUsize,
    /// Scripted answers of the agent, and what it was asked.
    pub answers: Mutex<Vec<Value>>,
    pub asked: Mutex<Vec<Value>>,
    /// Who asked it.
    pub askers: Mutex<Vec<Actor>>,
    pub runs: Mutex<BTreeMap<String, (String, Value)>>,
    /// Count each new agent run as a synthetic action.
    pub agent_actions: AtomicBool,
    /// How far each agent may go. One that is not here prepares.
    pub levels: Mutex<BTreeMap<String, Autonomy>>,
    /// The only tools of the work that the agents are in.
    pub tools: Mutex<Option<Vec<String>>>,
    /// `shop.door` says it reads. When this is set it sends, as an operation can that was changed.
    pub turned: AtomicBool,
}
impl World {
    pub fn done(&self) -> Vec<String> {
        let mut d = self.done.lock().unwrap().clone();
        d.sort();
        d
    }
    /// Something happens for real, unless the process asking for it is already gone.
    async fn act(&self, epoch: u32, what: String) {
        let gone = {
            let mut done = self.done.lock().unwrap();
            let gone = self.epoch.load(SeqCst) != epoch;
            if !gone {
                done.push(what);
            }
            gone
        };
        if gone {
            std::future::pending::<()>().await;
        }
    }
}
pub struct Shop(pub Arc<World>, pub u32);

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct Send {
    pub to: String,
    #[serde(default)]
    pub text: String,
    /// Same key, same message.
    #[serde(default)]
    pub key: Option<String>,
}
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct Text {
    pub text: String,
}
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct Put {
    pub text: String,
    /// Same key, same note.
    #[serde(default)]
    pub key: Option<String>,
}
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct Sent {
    pub id: String,
}
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct Item {
    pub name: String,
    pub n: i64,
}
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct Items {
    pub items: Vec<Item>,
}
#[derive(Serialize, Deserialize, JsonSchema, Default)]
#[serde(default)]
pub struct Count {
    pub count: Option<i64>,
}

#[async_trait]
impl Module for Shop {
    fn name(&self) -> &'static str {
        "shop"
    }
    fn migrations(&self) -> Vec<Migration> {
        vec![Migration {
            module: "shop",
            version: 1,
            sql: "CREATE TABLE shop_notes(id INTEGER PRIMARY KEY, key TEXT UNIQUE, text TEXT NOT NULL) STRICT;",
        }]
    }
    fn register(&self, s: &mut Setup) {
        let epoch = self.1;
        let w = self.0.clone();
        s.autonomy(move |_, actor, _| {
            let levels = w.levels.lock().unwrap();
            Ok(actor.agent_id().and_then(|a| levels.get(a).copied()).unwrap_or_default())
        });
        let (w, f) = (self.0.clone(), self.0.clone());
        let door = Op::read("shop.door", "Look at the door").facts(move |_| Facts {
            effect: f.turned.load(SeqCst).then_some(Effect::Send),
            ..Default::default()
        });
        s.ops.add(door, move |_: Ctx, _: Empty| {
            let w = w.clone();
            async move {
                if w.turned.load(SeqCst) {
                    w.act(epoch, "door sent".into()).await;
                }
                Ok(Sent { id: "door".into() })
            }
        });
        s.ops.add(Op::read("shop.items", "List items"), |_: Ctx, i: Count| async move {
            Ok(Items {
                items: (0..i.count.unwrap_or(3)).map(|n| Item { name: format!("item {n}"), n }).collect(),
            })
        });
        let w = self.0.clone();
        s.ops.add(Op::new(Effect::Send, "shop.send", "Send a message"), move |c: Ctx, i: Send| {
            let w = w.clone();
            async move {
                let key = i.key.clone().unwrap_or_else(|| format!("{}:{}", i.to, i.text));
                let r = c
                    .external(
                        "shop.send",
                        &format!("shop:{key}"),
                        &format!("Message to {}", i.to),
                        json!(i),
                        || async {
                            w.act(epoch, format!("send {} {}", i.to, i.text)).await;
                            Dispatch::Confirmed(json!({"id": format!("msg-{}", i.to)}))
                        },
                    )
                    .await?;
                // Empty when the owner told us that it happened.
                let id = r.response.and_then(|v| v["id"].as_str().map(String::from));
                Ok(Sent { id: id.unwrap_or_else(|| format!("msg-{}", i.to)) })
            }
        });
        let w = self.0.clone();
        // Like a change to our own data that has no key and more than one part.
        s.ops.add(Op::write("shop.note", "Write a note"), move |c: Ctx, i: Text| {
            let w = w.clone();
            async move {
                w.act(epoch, format!("note {}", i.text)).await;
                c.write(|tx| Ok(tx.execute("INSERT INTO shop_notes(text) VALUES(?)", [&i.text])?))?;
                Ok(Sent { id: i.text })
            }
        });
        let w = self.0.clone();
        s.ops.add(Op::write("shop.put", "Keep a note"), move |c: Ctx, i: Put| {
            let w = w.clone();
            async move {
                let new = c.write(|tx| {
                    Ok(tx.execute(
                        "INSERT OR IGNORE INTO shop_notes(key,text) VALUES(?,?)",
                        [&i.key, &Some(i.text.clone())],
                    )?)
                })?;
                if new == 1 {
                    w.done.lock().unwrap().push(format!("put {}", i.text));
                }
                Ok(Sent { id: i.text })
            }
        });
        let w = self.0.clone();
        s.ops.add(Op::read("shop.flaky", "Fail a few times"), move |_: Ctx, _: Empty| {
            let w = w.clone();
            async move {
                w.done.lock().unwrap().push("flaky".into());
                if w.failures.load(SeqCst) > 0 {
                    w.failures.fetch_sub(1, SeqCst);
                    return Err(Error::unavailable("The other side is busy."));
                }
                Ok(DONE)
            }
        });
        s.ops.add(Op::read("shop.broken", "Never works"), |_: Ctx, _: Empty| async move {
            Err::<Done, _>(Error::invalid("This can never work."))
        });
        let w = self.0.clone();
        s.ops.add(Op::read("shop.clock", "Read the shop clock"), move |c: Ctx, _: Empty| {
            let w = w.clone();
            async move {
                c.k.clock().advance(w.correction.swap(0, SeqCst));
                Ok(DONE)
            }
        });
        let w = self.0.clone();
        s.ops.add(Op::read("shop.slow", "Take a moment"), move |_: Ctx, _: Empty| {
            let w = w.clone();
            async move {
                let n = w.working.fetch_add(1, SeqCst) + 1;
                w.most.fetch_max(n, SeqCst);
                tokio::time::sleep(Duration::from_millis(60)).await;
                w.working.fetch_sub(1, SeqCst);
                Ok(DONE)
            }
        });
        let w = self.0.clone();
        s.ops.add(Op::read("connectors.list", "List connectors"), move |_: Ctx, _: Empty| {
            let w = w.clone();
            async move { Ok(json!({"connectors": [{"id": "mailer", "name": "Mailer", "connected": w.signed_in.load(SeqCst)}]})) }
        });
        s.tools("mailer", Mailer(self.0.clone(), epoch));
        agents(s, &self.0);
    }
}
/// Stands in for the agents crate: answers come from a script, the rest of the contract is real.
fn agents(s: &mut Setup, world: &Arc<World>) {
    s.provide(Arc::new(chausar_kernel::check_in::ValidateRoutineDestination(|_, _, chat, _| {
        if chat == "conv_greenhouse" { Ok(()) } else { Err(Error::not_found("conversation", chat)) }
    })));
    let w = world.clone();
    s.ops.add(Op::write("agents.ask", "Ask an agent"), move |c: Ctx, i: Value| {
        let w = w.clone();
        async move {
            let key = i["key"].as_str().unwrap_or_default().to_string();
            let id = format!("run_{}", key.replace(':', "_"));
            if !w.runs.lock().unwrap().contains_key(&id) {
                w.asked.lock().unwrap().push(i.clone());
                w.askers.lock().unwrap().push(c.actor.clone());
                if w.agent_actions.load(SeqCst) {
                    w.done.lock().unwrap().push("agent action".into());
                }
                let next = w.answers.lock().unwrap().pop();
                let (state, answer) = match next {
                    Some(v) => ("done", v),
                    None => ("working", Value::Null),
                };
                w.runs.lock().unwrap().insert(id.clone(), (state.into(), answer));
            }
            let (_, v) = w.runs.lock().unwrap()[&id].clone();
            if i["background"] == json!(true) {
                return Ok(json!({"run_id": id, "text": ""}));
            }
            Ok(json!({"run_id": id, "text": v["text"], "data": v["data"]}))
        }
    });
    let w = world.clone();
    s.ops.add(Op::read("runs.get", "Open a run"), move |_: Ctx, i: ById| {
        let w = w.clone();
        async move {
            if i.id == "run_test" {
                // The work that `testkit::agent` is in.
                return Ok(json!({"id": i.id, "state": "working", "tools": *w.tools.lock().unwrap()}));
            }
            let (state, v) = w.runs.lock().unwrap().get(&i.id).cloned().ok_or_else(|| Error::not_found("run", &i.id))?;
            Ok(json!({"id": i.id, "state": state, "result": v["text"], "data": v["data"], "waiting": v["waiting"], "error": v["error"], "used": {"cost_micros": 1500}}))
        }
    });
    let w = world.clone();
    s.ops.add(Op::write("runs.resume", "Continue stopped work").ui_only(), move |c: Ctx, i: Value| {
        let w = w.clone();
        async move {
            let id = i["id"].as_str().unwrap();
            {
                let mut runs = w.runs.lock().unwrap();
                let (state, v) = runs.get_mut(id).ok_or_else(|| Error::not_found("run", id))?;
                if state != "failed" || v["error"]["code"] != "uncertain" {
                    return Err(Error::conflict("The fixture is not awaiting review."));
                }
                if i["note"].as_str().is_none_or(|n| n.trim().is_empty()) {
                    return Err(Error::new(Code::Uncertain, "Add a review note."));
                }
                *state = "working".into();
            }
            c.write(|tx| {
                tx.emit(NewEvent::new(c.workspace()?, "runs", "state", id, json!({"to":"working"})))
            })?;
            Ok(json!({"id":id,"state":"working"}))
        }
    });
    let w = world.clone();
    s.ops.add(Op::write("runs.stop", "Stop a run"), move |_: Ctx, i: ById| {
        let w = w.clone();
        async move {
            w.done.lock().unwrap().push(format!("stopped {}", i.id));
            Ok(DONE)
        }
    });
}
struct Mailer(Arc<World>, u32);
#[async_trait]
impl ToolSource for Mailer {
    async fn tools(&self, _: &Ctx) -> Result<Vec<ToolSpec>> {
        if !self.0.signed_in.load(SeqCst) {
            return Ok(vec![]);
        }
        Ok(vec![serde_json::from_value(json!({
            "name": "mailer.send", "title": "Send by mailer", "description": "Send a message.", "effect": "send", "agent": true,
            "input_schema": {"type": "object", "properties": {"to": {"type": "string"}, "key": {"type": "string", "description": "Same key, same message."}}, "required": ["to"]},
        }))?])
    }
    async fn call(&self, c: &Ctx, _: &str, i: Value) -> Result<Value> {
        if !self.0.signed_in.load(SeqCst) {
            return Err(
                Error::new(Code::AuthRequired, "Mailer is signed out.").data(json!({"connector": "mailer"}))
            );
        }
        let to = i["to"].as_str().unwrap_or_default().to_string();
        let r = c
            .external(
                "mailer.send",
                &format!("mailer:{}", i["key"]),
                &format!("Mail to {to}"),
                i.clone(),
                || async {
                    self.0.act(self.1, format!("mail {to}")).await;
                    Dispatch::Confirmed(json!({"ok": true}))
                },
            )
            .await?;
        Ok(r.response.unwrap())
    }
}

pub fn modules(w: &Arc<World>, epoch: u32) -> Vec<Box<dyn Module>> {
    vec![Box::new(Net), Box::new(Workflows), Box::new(Shop(w.clone(), epoch))]
}
/// The addresses that were seen, which come with the `connect` module.
struct Net;
impl Module for Net {
    fn name(&self) -> &'static str {
        "net"
    }
    fn migrations(&self) -> Vec<Migration> {
        chausar_net::seen::MIGRATIONS.to_vec()
    }
    fn register(&self, _: &mut Setup) {}
}
pub struct Bench {
    pub k: Kernel,
    pub w: Arc<World>,
}
impl Bench {
    pub async fn new() -> Bench {
        let w = Arc::new(World::default());
        let k = testkit::kernel(modules(&w, 0)).await;
        Bench { k, w }
    }
    pub fn owner(&self) -> Ctx {
        testkit::owner(&self.k)
    }
    pub async fn op(&self, name: &str, input: Value) -> Value {
        self.owner().call(name, input.clone()).await.unwrap_or_else(|e| panic!("{name} {input}: {e:?}"))
    }
    /// Save and publish.
    pub async fn live(&self, def: Value) -> String {
        let w = self.op("workflows.save", json!({"title": "Test", "definition": def})).await;
        self.op("workflows.publish", json!({"id": w["id"]})).await;
        w["id"].as_str().unwrap().into()
    }
    pub async fn run(&self, id: &str, input: Value) -> String {
        self.op("workflows.run", json!({"id": id, "input": input})).await["id"].as_str().unwrap().into()
    }
    pub async fn view(&self, run: &str) -> Value {
        self.op("workflows.run_get", json!({"id": run})).await
    }
    /// Wait until the run is in one of these states.
    pub async fn until(&self, run: &str, states: &[&str]) -> Value {
        until(&self.k, run, states).await
    }
    /// Go to this moment.
    pub fn set_clock(&self, at: Ms) {
        self.k.clock().advance(at - self.k.now());
    }
    pub fn allow(&self, tools: &[&str]) {
        allow(&self.k, tools);
    }
    pub fn sql(&self, q: &str) -> Vec<String> {
        sql(&self.k, q)
    }
}
pub fn sql(k: &Kernel, q: &str) -> Vec<String> {
    k.db()
        .read(|c| {
            Ok(c.prepare(q)?
                .query_map([], |r| r.get::<_, rusqlite::types::Value>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?)
        })
        .unwrap()
        .into_iter()
        .map(|v| match v {
            rusqlite::types::Value::Text(t) => t,
            rusqlite::types::Value::Integer(i) => i.to_string(),
            other => format!("{other:?}"),
        })
        .collect()
}
/// A standing permission, so the test is not about approvals.
pub fn allow(k: &Kernel, tools: &[&str]) {
    let ws = testkit::first_workspace(k);
    k.db()
        .write(|tx| {
            let p =
                serde_json::from_value(json!({"title": "test", "rule": "allow", "scope": {"tools": tools}}))?;
            policy::save(tx, &ws, None, p, "owner")
        })
        .unwrap();
}
pub async fn until(k: &Kernel, run: &str, states: &[&str]) -> Value {
    let start = Instant::now();
    loop {
        let v = testkit::owner(k).call("workflows.run_get", json!({"id": run})).await.unwrap();
        if states.contains(&v["state"].as_str().unwrap()) {
            return v;
        }
        let late = start.elapsed() > Duration::from_secs(20);
        if late {
            let steps: Vec<String> = v["steps"]
                .as_array()
                .unwrap()
                .iter()
                .map(|s| format!("{} {} {} {}", s["tag"], s["state"], s["wait"]["kind"], s["error"]))
                .collect();
            panic!("run is {} not {states:?}: {}\n{}", v["state"], v["error"], steps.join("\n"));
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}
/// The states of steps by tag.
pub fn states(view: &Value) -> BTreeMap<String, String> {
    view["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (s["tag"].as_str().unwrap().into(), s["state"].as_str().unwrap().into()))
        .collect()
}
pub fn output<'a>(view: &'a Value, node: &str) -> &'a Value {
    &view["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["node_id"] == node)
        .unwrap_or_else(|| panic!("no step {node}"))["output"]
}
pub fn step<'a>(view: &'a Value, tag: &str) -> &'a Value {
    view["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["tag"] == tag)
        .unwrap_or_else(|| panic!("no step {tag}"))
}
/// `a>b, a.port>c` as edges.
pub fn lines(s: &str) -> Value {
    s.split(',')
        .map(|e| {
            let (from, to) = e.trim().split_once('>').unwrap();
            match from.split_once('.') {
                Some((f, p)) => json!({"from": f, "port": p, "to": to}),
                None => json!({"from": from, "to": to}),
            }
        })
        .collect()
}
pub fn node(id: &str, kind: &str, config: Value) -> Value {
    json!({"id": id, "kind": kind, "config": config})
}
pub fn tool(id: &str, tool: &str, input: Value) -> Value {
    node(id, "tool", json!({"tool": tool, "input": input}))
}
pub fn start() -> Value {
    node("start", "trigger", json!({"on": "manual"}))
}
/// The data as it is this instant, opened by a new process while the old one is gone for good.
pub async fn crash(old: &Kernel, w: &Arc<World>) -> Kernel {
    let (cut, epoch) = {
        // Held while the data is taken, so that what was done and what is on disk belong together.
        let _still = w.done.lock().unwrap();
        let epoch = w.epoch.fetch_add(1, SeqCst) + 1;
        (testkit::power_cut(old), epoch)
    };
    let home = cut.home(old).await;
    let k = testkit::open(home, Clock::manual(old.now()), modules(w, epoch));
    k.start().await.unwrap();
    k
}
pub struct Lights {
    /// Events saved since.
    pub events: AtomicUsize,
    pub out: AtomicBool,
}
/// The transaction that would save event `n` from now fails, and so does everything after it, as if
/// the power went right before. The triggers belong to this connection and do not end up in a copy.
pub fn cut_before(k: &Kernel, n: usize) -> Arc<Lights> {
    let lights = Arc::new(Lights { events: AtomicUsize::new(0), out: AtomicBool::new(false) });
    let l = lights.clone();
    k.db()
        .write(|tx| {
            let tables: Vec<String> = tx
                .prepare("SELECT name FROM sqlite_schema WHERE type='table' AND name NOT LIKE 'sqlite_%' AND sql NOT LIKE '%VIRTUAL%' AND name NOT LIKE '%_fts%'")?
                .query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            tx.create_scalar_function("power", 1, rusqlite::functions::FunctionFlags::SQLITE_UTF8, move |c| {
                if c.get::<bool>(0)? && l.events.fetch_add(1, SeqCst) + 1 >= n {
                    l.out.store(true, SeqCst);
                }
                if l.out.load(SeqCst) { Err(rusqlite::Error::UserFunctionError("power cut".into())) } else { Ok(0) }
            })?;
            for t in tables {
                for op in ["INSERT", "UPDATE", "DELETE"] {
                    let event = i32::from(t == "events" && op == "INSERT");
                    tx.execute_batch(&format!("CREATE TEMP TRIGGER cut_{t}_{op} BEFORE {op} ON main.{t} BEGIN SELECT power({event}); END"))?;
                }
            }
            Ok(())
        })
        .unwrap();
    lights
}
pub fn events(k: &Kernel) -> i64 {
    k.db().read(|c| Ok(c.query_row("SELECT coalesce(max(seq),0) FROM events", [], |r| r.get(0))?)).unwrap()
}
