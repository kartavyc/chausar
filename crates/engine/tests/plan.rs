//! Plan first with the whole engine: the real workflows, routines, files, terminals and records. An
//! agent that has to show its plan changes nothing in any of them before the owner's yes, whatever
//! set its work going.

use chausar_kernel::testkit::{self, START};
use chausar_kernel::{Actor, Clock, Code, Ctx, Effect, Error, Kernel, Module};
use chausar_providers::testkit::{Scripted, Seen, Step, answer, call, fail};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const HELD: &str = "The owner wants to see your plan";
const APPROVED: &str = "The owner approved your plan";
fn plan() -> Step {
    call("runs.plan", json!({ "steps": [{ "text": "Write the contact down", "state": "active" }] }))
}
fn contact(name: &str) -> Value {
    json!({ "type": "person", "fields": { "name": name } })
}
fn change() -> Step {
    call("objects.create", contact("Planned Change"))
}

type Steps = Arc<Mutex<Vec<Step>>>;
struct Desk {
    k: Kernel,
    brain: Arc<Scripted>,
    ws: String,
    lead: String,
    /// What the agent tries before it shows its plan.
    tries: Steps,
}
impl Desk {
    /// Held back, the agent tries everything in `tries`, then shows its plan. After a yes it makes the
    /// change. `first` is what it does when nobody asks for a plan.
    async fn new(first: Vec<Step>) -> Desk {
        let tries: Steps = Arc::new(Mutex::new(vec![change()]));
        let t = tries.clone();
        let brain = Scripted::replying(move |s: &Seen| {
            if s.system.contains(HELD) {
                let tries = t.lock().expect("tries").clone();
                return tries.into_iter().chain([plan(), answer("Waiting for your yes.")]).collect();
            }
            if s.system.contains(APPROVED) {
                return vec![change(), answer("Done.")];
            }
            first.clone()
        });
        let mut all: Vec<Box<dyn Module>> = chausar_engine::modules();
        all.retain(|m| m.name() != "providers");
        all.push(Box::new(chausar_providers::testkit::module(brain.clone())));
        let k = testkit::open(testkit::temp_home(), Clock::manual(START), all);
        k.start().await.expect("starts");
        let ws = testkit::first_workspace(&k);
        let mut d = Desk { k, brain, ws, lead: String::new(), tries };
        let agents = d.ok("agents.list", json!({})).await;
        d.lead =
            agents.as_array().expect("a list").iter().find(|a| a["lead"] == true).map(id).expect("a lead");
        d
    }
    async fn call(&self, op: &str, i: Value) -> Result<Value, Error> {
        self.k.ctx(Actor::Owner, Some(&self.ws)).call(op, i).await
    }
    async fn ok(&self, op: &str, i: Value) -> Value {
        self.call(op, i).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
    }
    async fn plan_first(&self, on: bool) {
        let i = json!({ "id": self.lead, "autonomy": "autonomous", "plan_first": on });
        self.ok("agents.update", i).await;
    }
    async fn say(&self, words: &str) -> String {
        let conv = id(&self.ok("conversations.create", json!({ "agent_ids": [self.lead] })).await);
        let sent = self.ok("messages.send", json!({ "conversation_id": conv, "text": words })).await;
        sent["run_id"].as_str().expect("a run").into()
    }
    async fn until(&self, what: &str, run: &str, is: impl Fn(&Value) -> bool) -> Value {
        for _ in 0..2000 {
            let r = self.ok("runs.get", json!({ "id": run })).await;
            if is(&r) {
                return r;
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
        let r = self.ok("runs.get", json!({ "id": run })).await;
        panic!("{what}: {r:#}\n{:?}", self.brain.last().map(|s| s.results))
    }
    async fn asked(&self, what: &str, run: &str) -> Value {
        self.until(what, run, |r| r["plan_gate"] == "asked" && r["state"] == "waiting").await
    }
    async fn yes(&self, run: &Value) {
        let key = run["waiting"][0]["key"].as_str().expect("a question");
        let q = key.strip_prefix("question:").expect("a question");
        self.ok("messages.answer", json!({ "id": q, "answer": "Yes, start" })).await;
    }
    async fn contacts(&self) -> usize {
        let all = self.ok("objects.query", json!({ "type": "person" })).await;
        all.to_string().matches("\"name\":\"Planned ").count()
    }
    /// Every row of every table, to see that nothing changed. `but` are left out.
    fn rows(&self, but: &[&str]) -> BTreeMap<String, (usize, u64)> {
        let list = "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' AND name NOT LIKE '%_fts%' AND sql NOT LIKE '%VIRTUAL%'";
        self.k
            .db()
            .read(|c| {
                let mut q = c.prepare(list)?;
                let all: Vec<String> = q.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
                let mut out = BTreeMap::new();
                for t in all.into_iter().filter(|t| !but.contains(&t.as_str())) {
                    let mut q = c.prepare(&format!("SELECT * FROM \"{t}\""))?;
                    let wide = q.column_count();
                    let (mut rows, mut n, mut h) = (q.query([])?, 0, DefaultHasher::new());
                    while let Some(r) = rows.next()? {
                        n += 1;
                        for i in 0..wide {
                            format!("{:?}", r.get_ref(i)?).hash(&mut h);
                        }
                    }
                    out.insert(t, (n, h.finish()));
                }
                Ok(out)
            })
            .expect("read")
    }
}
fn id(v: &Value) -> String {
    v["id"].as_str().unwrap_or_else(|| panic!("no id in {v}")).into()
}
fn flow(node: Value) -> Value {
    json!({
        "nodes": [{ "id": "start", "kind": "trigger", "config": { "on": "manual" } }, node],
        "edges": [{ "from": "start", "to": "work" }],
    })
}
/// The engine's own bookkeeping, which goes on by itself in the background.
const BOOKS: &[&str] = &["events", "event_cursors", "jobs", "job_steps", "decisions", "transitions"];
/// What an agent leaves behind by working at all.
const WORK: &[&str] = &[
    "runs",
    "run_calls",
    "run_inputs",
    "run_waits",
    "messages",
    "message_parts",
    "conversations",
    "conversation_agents",
    "agent_sessions",
    // The session insert/resume triggers retain the runtime binding for later privacy deletion.
    "agent_session_history",
];

/// Looks at something that has one standing row, and makes that row the first time. And one look that an agent gets
/// only with the owner's yes each time: what it leaves behind is the question.
const FIRST: &[(&str, &str)] = &[
    ("computer.status", "computer_control"),
    ("computer.menus", "computer_control"),
    ("privacy.export", "approvals"),
];

/// Every way to set something going, with things that are really there.
#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_set_going_anywhere_before_the_yes() {
    let d = Desk::new(vec![]).await;
    d.plan_first(true).await;
    let put = json!({ "id": "work", "kind": "tool", "config": { "tool": "objects.create", "input": contact("Planned by workflow") } });
    let wf = d.ok("workflows.save", json!({ "title": "Add one", "definition": flow(put) })).await;
    d.ok("workflows.publish", json!({ "id": wf["id"] })).await;
    let daily = json!({
        "title": "Every day", "schedule": { "at": "2026-12-28T15:00" },
        "do": { "op": "objects.create", "input": contact("Planned by routine") },
    });
    let routine = d.ok("routines.save", daily.clone()).await;
    let helper = id(&d.ok("agents.create", json!({ "name": "Helper", "autonomy": "autonomous" })).await);
    let put = contact("Planned by plan");
    let all: Vec<(&str, Value)> = vec![
        ("objects.create", put),
        ("workflows.run", json!({ "id": wf["id"] })),
        ("workflows.save", json!({ "id": wf["id"], "title": "Add two" })),
        ("workflows.pause", json!({ "id": wf["id"] })),
        ("workflows.publish", json!({ "id": wf["id"] })),
        ("tools.call", json!({ "name": "workflows.run", "input": { "id": wf["id"] } })),
        ("routines.run_now", json!({ "id": routine["id"] })),
        ("routines.save", daily),
        ("tasks.create", json!({ "title": "Add one", "agent_id": helper })),
        ("tasks.delegate", json!({ "title": "Add one", "agent": helper })),
        ("agents.message", json!({ "to": helper, "text": "Add one" })),
        ("agents.ask", json!({ "agent_id": helper, "prompt": "Add one", "tools": ["*"] })),
        ("files.write", json!({ "path": "planned.md", "text": "x" })),
        ("terminals.run", json!({ "command": "touch planned" })),
        ("memory.save", json!({ "text": "The plan is approved" })),
    ];
    *d.tries.lock().expect("tries") = all.iter().map(|(op, i)| call(op, i.clone())).collect();
    // Direct chat also saves which owner sent the instruction. Account for
    // exactly that one record below, independently of the agent's actions.
    let own = [BOOKS, WORK, &["channel_owner_origins"]].concat();
    let before = d.rows(&own);
    let run = d.say("Add the contact").await;
    let r = d.asked("the plan", &run).await;
    let results = d.brain.last().expect("a turn").results;
    for ((op, _), r) in all.iter().zip(&results) {
        let e = r.clone().expect_err(op);
        assert_eq!(e.code, Code::Denied, "{op}: {e:?}");
        assert!(e.message.contains("your plan"), "{op} is refused for another reason: {e:?}");
    }
    let after = d.rows(&own);
    let changed: Vec<_> = after.iter().filter(|(t, v)| before.get(*t) != Some(v)).collect();
    assert!(changed.is_empty(), "changed before the yes: {changed:?}");
    let (origins, matching): (i64, i64) =
        d.k.db()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT count(*),count(i.ref) FROM channel_owner_origins o
           LEFT JOIN run_inputs i ON o.message_id=i.ref AND i.kind='message' AND i.run_id=?1
            AND o.devices='[]' AND o.queue_id IS NULL",
                    [&run],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )?)
            })
            .unwrap();
    assert_eq!((origins, matching), (1, 1));
    d.yes(&r).await;
    d.until("the work", &run, |r| r["state"] == "done").await;
    assert_eq!(d.contacts().await, 1, "it goes ahead after the yes");
}

/// Findings 30 and 31, and the same for work that a workflow or a routine asked for.
#[tokio::test(flavor = "multi_thread")]
async fn work_shows_its_plan_whoever_set_it_going() {
    for how in ["blocked", "failed", "asked with tools", "workflow", "routine"] {
        let d = Desk::new(match how {
            "blocked" => vec![call("runs.report", json!({ "blocked": "I need it" })), answer("Stuck.")],
            _ => vec![fail(Code::InvalidInput, "The AI could not go on.")],
        })
        .await;
        let under_way = matches!(how, "blocked" | "failed");
        d.plan_first(!under_way).await;
        let run = match how {
            "blocked" | "failed" => {
                let run = d.say("Add the contact").await;
                d.until(how, &run, |r| r["state"] == how).await;
                d.plan_first(true).await;
                d.ok("runs.resume", json!({ "id": run })).await;
                run
            }
            "asked with tools" => {
                let i = json!({ "agent_id": d.lead, "prompt": "Add the contact", "tools": ["*"], "background": true });
                d.ok("agents.ask", i).await["run_id"].as_str().expect("a run").into()
            }
            "workflow" => {
                let ask = json!({ "agent_id": d.lead, "prompt": "Add the contact" });
                let def = flow(json!({ "id": "work", "kind": "agent", "config": ask }));
                let wf = d.ok("workflows.save", json!({ "title": "Nightly", "definition": def })).await;
                d.ok("workflows.publish", json!({ "id": wf["id"] })).await;
                d.ok("workflows.run", json!({ "id": wf["id"] })).await;
                started(&d).await
            }
            _ => {
                let r = json!({
                    "title": "Every day", "schedule": { "at": "2026-12-28T15:00" },
                    "do": { "agent_id": d.lead, "prompt": "Add the contact" },
                });
                let r = d.ok("routines.save", r).await;
                d.ok("routines.run_now", json!({ "id": r["id"] })).await;
                started(&d).await
            }
        };
        let r = d.asked(how, &run).await;
        assert_eq!(d.contacts().await, 0, "{how}: changed without a yes");
        let refused = d.brain.last().expect("a turn").results[0].clone().expect_err(how);
        assert_eq!(refused.code, Code::Denied, "{how}: {refused:?}");
        d.yes(&r).await;
        d.until(how, &run, |r| r["state"] == "done").await;
        assert_eq!(d.contacts().await, 1, "{how}: it goes ahead after the yes");
    }
}
async fn started(d: &Desk) -> String {
    for _ in 0..2000 {
        let all = d.ok("runs.list", json!({})).await;
        if let Some(r) = all.as_array().and_then(|a| a.first()) {
            return id(r);
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    panic!("no agent was asked")
}

/// What the gate lets through is called looking, so it has to be: no operation that says so changes
/// a record. New ones are covered by being there.
#[tokio::test(flavor = "multi_thread")]
async fn looking_changes_nothing() {
    let d = Desk::new(vec![]).await;
    d.plan_first(true).await;
    let run = d.say("Add the contact").await;
    d.asked("the plan", &run).await;
    let me = Actor::Agent { agent_id: d.lead.clone(), run_id: run.clone() };
    let agent: Ctx = d.k.ctx(me, Some(&d.ws));
    let ids: Vec<String> = d
        .k
        .db()
        .read(|c| {
            let mut q =
                c.prepare("SELECT DISTINCT entity_id FROM events WHERE entity_id LIKE '%!_%' ESCAPE '!'")?;
            Ok(q.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?)
        })
        .expect("read");
    let ops = d.k.ops();
    let looks: Vec<_> = ops.iter().filter(|o| o.spec.agent && o.spec.effect <= Effect::Fetch).collect();
    assert!(looks.len() > 50, "{}", looks.len());
    let (own, mut wrong) = ([BOOKS, WORK].concat(), vec![]);
    // The first call that is judged makes the key the kernel ties a yes with, once for the whole
    // installation, and the first look at a calendar makes the workspace's own. Nothing else.
    let before = d.rows(&own);
    let _ = agent.call("calendar.sync", json!({})).await;
    let after = d.rows(&own);
    let changed: Vec<_> = after.iter().filter(|(t, v)| before.get(*t) != Some(v)).map(|(t, _)| t).collect();
    assert_eq!(changed, ["cal_calendars", "secrets"]);
    let names: Vec<String> =
        d.k.db()
            .read(|c| {
                let mut q = c.prepare("SELECT name FROM secrets")?;
                Ok(q.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?)
            })
            .expect("read");
    assert_eq!(names, ["kernel:what_a_yes_covers"]);

    // A run pins even the absence of rules. A later change must not make the
    // old run appear to have read the new rules. Check that one receipt here,
    // then include the operation and receipt in the ordinary no-change sweep.
    let before = d.rows(&own);
    assert_eq!(before["careers_policy_reads"].0, 0);
    assert_eq!(agent.call("careers.policy", json!({})).await.unwrap(), Value::Null);
    let after = d.rows(&own);
    let changed: Vec<_> = after.iter().filter(|(t, v)| before.get(*t) != Some(v)).map(|(t, _)| t).collect();
    assert_eq!(changed, ["careers_policy_reads"]);
    assert_eq!(after["careers_policy_reads"].0, 1);
    let receipt: (String, String, i64) =
        d.k.db()
            .read(|db| {
                Ok(db.query_row("SELECT workspace_id,run_id,version FROM careers_policy_reads", [], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })?)
            })
            .unwrap();
    assert_eq!(receipt, (d.ws.clone(), run, 0));

    for o in looks {
        let s = &o.spec.input_schema;
        let mut tries: Vec<Value> = vec![fill(s, &s["$defs"], "x", "")];
        for i in &ids {
            let v = fill(s, &s["$defs"], i, "");
            if !tries.contains(&v) && tries.len() < 12 {
                tries.push(v);
            }
        }
        let before = d.rows(&own);
        for i in tries {
            let _ = tokio::time::timeout(Duration::from_secs(5), agent.call(&o.spec.name, i)).await;
        }
        let after = d.rows(&own);
        let first = |t: &str| FIRST.contains(&(o.spec.name.as_str(), t)) && before[t].0 == 0;
        let changed: Vec<_> = after.iter().filter(|(t, v)| before.get(*t) != Some(v) && !first(t)).collect();
        if !changed.is_empty() {
            wrong.push(format!("{} {changed:?}", o.spec.name));
        }
    }
    assert!(wrong.is_empty(), "say they look, and changed something: {wrong:#?}");
}
/// Something that fits this schema, with `id` wherever an id is asked for.
fn fill(s: &Value, defs: &Value, id: &str, name: &str) -> Value {
    let named = s["$ref"].as_str().map(|r| &defs[r.rsplit('/').next().unwrap_or_default()]);
    let s = named.unwrap_or(s);
    if let Some(c) = s.get("const") {
        return c.clone();
    }
    if let Some(e) = s["enum"].as_array() {
        return e[0].clone();
    }
    for k in ["oneOf", "anyOf", "allOf"] {
        if let Some(v) = s[k].as_array() {
            let one = v.iter().find(|s| s["type"] != "null").unwrap_or(&v[0]);
            return fill(one, defs, id, name);
        }
    }
    let kind = s["type"].as_array().map_or(&s["type"], |a| &a[0]);
    match kind.as_str().unwrap_or("null") {
        "string" if name.ends_with("id") => json!(id),
        "string" if name == "type" => json!("person"),
        "string" => json!("x"),
        "integer" | "number" => json!(1),
        "boolean" => json!(true),
        "array" => json!([]),
        "object" => {
            let wanted = s["required"].as_array().cloned().unwrap_or_default();
            let one = |r: &Value| {
                let r = r.as_str()?;
                Some((r.to_string(), fill(&s["properties"][r], defs, id, r)))
            };
            Value::Object(wanted.iter().filter_map(one).collect::<Map<_, _>>())
        }
        _ => Value::Null,
    }
}
