//! One engine with the agents module and a scripted model.
#![allow(dead_code)]
pub mod management;
use chausar_agents::Agents;
use chausar_kernel::testkit::{self, START};
use chausar_kernel::{Clock, Ctx, Dispatch, Effect, Error, Facts, Home, Kernel, Module, Op, Result, Setup};
use chausar_providers::ProviderHub;
use chausar_providers::testkit::Scripted;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct Note {
    /// Who it is for.
    pub to: String,
    pub text: String,
}
/// Operations that stand in for other modules, and count how often they really ran.
#[derive(Default)]
pub struct World {
    pub sent: AtomicUsize,
    pub noted: AtomicUsize,
    /// How often `fixture.post` reached the other side.
    pub posted: AtomicUsize,
    /// Whether the other side answers it. Until then it acts and says nothing.
    pub answers: AtomicBool,
    /// Whether the answer leaves the dispatch unconfirmed.
    pub post_unknown: AtomicBool,
    /// Simulate a power cut after a successful delivery, before the tool returns.
    pub pause_after_post: AtomicBool,
    pub confirmed: tokio::sync::Notify,
    /// What `fixture.page` gives back.
    pub page: Mutex<String>,
}
pub struct Fixture(pub Arc<World>);
impl Module for Fixture {
    fn name(&self) -> &'static str {
        "fixture"
    }
    fn register(&self, s: &mut Setup) {
        let w = self.0.clone();
        s.ops.add(Op::new(Effect::Send, "fixture.send", "Send a note to someone"), move |_: Ctx, i: Note| {
            let w = w.clone();
            async move {
                w.sent.fetch_add(1, Ordering::SeqCst);
                Ok(json!({ "sent_to": i.to }))
            }
        });
        let w = self.0.clone();
        s.ops.add(Op::write("fixture.note", "Write a note"), move |_: Ctx, i: Value| {
            let w = w.clone();
            async move {
                w.noted.fetch_add(1, Ordering::SeqCst);
                Ok(json!({ "noted": i["text"] }))
            }
        });
        let w = self.0.clone();
        s.ops.add(
            Op::new(Effect::Send, "fixture.slow_send", "Send a note slowly"),
            move |_: Ctx, _: Value| {
                let w = w.clone();
                async move {
                    w.sent.fetch_add(1, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_secs(600)).await;
                    Ok(json!({}))
                }
            },
        );
        let w = self.0.clone();
        s.ops.add(Op::new(Effect::Send, "fixture.post", "Post a note"), move |c: Ctx, i: Note| {
            let w = w.clone();
            async move {
                let key = format!("post:{}:{}", i.to, i.text);
                let sent = c.external_with_approval_result(
                    "fixture.post",
                    &key,
                    "Post a note",
                    json!({ "to": i.to }),
                    Some(|_, response| json!({ "answer": response })),
                    || async {
                        let n = w.posted.fetch_add(1, Ordering::SeqCst) + 1;
                        while !w.answers.load(Ordering::SeqCst) {
                            tokio::time::sleep(Duration::from_millis(20)).await;
                        }
                        if w.post_unknown.load(Ordering::SeqCst) {
                            Dispatch::Unknown("The confirmation was lost".into())
                        } else {
                            Dispatch::Confirmed(json!({ "reference": format!("ref-{n}") }))
                        }
                    },
                );
                let response = sent.await?.response;
                if w.pause_after_post.load(Ordering::SeqCst) {
                    w.confirmed.notify_one();
                    std::future::pending::<()>().await;
                }
                Ok(json!({ "answer": response }))
            }
        });
        let w = self.0.clone();
        let find = Op::read("fixture.find", "Find, count and add up records").facts(|v| Facts {
            summary: v["what"].as_str().map(|w| format!("Look through {w}")),
            ..Default::default()
        });
        s.ops.add(find, |_: Ctx, i: Value| async move { Ok(json!({ "found": 3, "echo": i })) });
        s.ops.add(Op::read("fixture.page", "Read a page"), move |_: Ctx, _: Value| {
            let text = w.page.lock().expect("page").clone();
            async move { Ok(json!({ "text": text })) }
        });
        s.ops.add(Op::read("fixture.needs", "Use an account"), |_: Ctx, _: Value| async move {
            Err::<Value, _>(
                Error::new(chausar_kernel::Code::AuthRequired, "Connect your notes first.")
                    .data(json!({ "connector": "notes" })),
            )
        });
    }
}

struct Hub(Arc<ProviderHub>);
impl Module for Hub {
    fn name(&self) -> &'static str {
        "providers"
    }
    fn register(&self, s: &mut Setup) {
        s.provide(self.0.clone());
    }
}
pub struct Desk {
    pub k: Kernel,
    pub home: Home,
    pub clock: Clock,
    pub brain: Arc<Scripted>,
    pub world: Arc<World>,
}
pub fn modules(brain: &Arc<Scripted>, world: &Arc<World>) -> Vec<Box<dyn Module>> {
    vec![
        Box::new(chausar_providers::testkit::module(brain.clone())),
        Box::new(Fixture(world.clone())),
        Box::new(Agents),
    ]
}
// The default scripted desk intentionally has no usage store. Use the real
// account and metering module for both sides of this restart.
pub async fn metered_desk(previous: Option<Desk>) -> Desk {
    use chausar_providers::{
        backend::{Found, Health},
        manage::{ProviderKind, Providers},
        runtime::Runtime,
        testkit::{Account, PROVIDER},
    };

    let fresh = previous.is_none();
    let (home, clock, brain, world) = match previous {
        Some(Desk { k, home, clock, brain, world }) => {
            k.shutdown().await;
            (home, clock, brain, world)
        }
        None => (
            testkit::temp_home(),
            Clock::manual(testkit::START),
            Scripted::echo(),
            Arc::new(World::default()),
        ),
    };
    let health = Health { models: brain.models().await.unwrap(), ..Health::new(Found::Proven) };
    let account = Account::with_one_request(brain.clone(), health);
    let k = testkit::open(
        home.clone(),
        clock.clone(),
        vec![
            Box::new(Providers::only(vec![(PROVIDER, "Metered test", ProviderKind::Api, account)])),
            Box::new(Fixture(world.clone())),
            Box::new(Agents),
        ],
    );
    k.start().await.unwrap();
    let desk = Desk { k, home, clock, brain, world };
    if fresh {
        assert_eq!(desk.ok("providers.connect", json!({"id":PROVIDER})).await["state"], "ready");
    }
    desk
}

impl Desk {
    pub async fn new(brain: Arc<Scripted>) -> Self {
        let (home, clock, world) = (testkit::temp_home(), Clock::manual(START), Arc::new(World::default()));
        let k = testkit::open(home.clone(), clock.clone(), modules(&brain, &world));
        k.start().await.expect("starts");
        Desk { k, home, clock, brain, world }
    }
    /// A registered member whose access can be rechecked when a turn starts.
    pub async fn with_member(brain: Arc<Scripted>, device: &str) -> Self {
        let (home, clock, world) =
            (testkit::temp_home(), Clock::manual(testkit::START), Arc::new(World::default()));
        let mut all = modules(&brain, &world);
        all.push(Box::new(chausar_server::ServerModule::default()));
        let k = testkit::open(home.clone(), clock.clone(), all);
        k.start().await.unwrap();
        let d = Desk { k, home, clock, brain, world };
        let ws = testkit::first_workspace(&d.k);
        d.k.db()
            .write(|tx| {
                tx.execute(
                    "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces)
             VALUES(?1,'Test','member','synthetic',0,?2)",
                    [device.to_string(), json!([ws]).to_string()],
                )?;
                Ok(())
            })
            .unwrap();
        d
    }
    /// With a runtime of the test's own. It cannot be restarted.
    pub async fn on(hub: ProviderHub, brain: Arc<Scripted>) -> Self {
        let (home, clock, world) = (testkit::temp_home(), Clock::manual(START), Arc::new(World::default()));
        let all: Vec<Box<dyn Module>> =
            vec![Box::new(Hub(Arc::new(hub))), Box::new(Fixture(world.clone())), Box::new(Agents)];
        let k = testkit::open(home.clone(), clock.clone(), all);
        k.start().await.expect("starts");
        Desk { k, home, clock, brain, world }
    }
    /// Stop without warning and start again on the same data.
    pub async fn restart(self) -> Self {
        let Desk { k, home, clock, brain, world } = self;
        k.shutdown().await;
        drop(k);
        let k = testkit::open(home.clone(), clock.clone(), modules(&brain, &world));
        k.start().await.expect("starts again");
        Desk { k, home, clock, brain, world }
    }
    /// The power goes out: nothing gets to finish or tidy up. A new engine opens the data as it was
    /// on disk at this moment.
    pub async fn crash(self) -> Self {
        let Desk { k, clock, brain, world, .. } = self;
        let home = testkit::power_cut(&k).home(&k).await;
        let k = testkit::open(home.clone(), clock.clone(), modules(&brain, &world));
        k.start().await.expect("starts after a crash");
        Desk { k, home, clock, brain, world }
    }
    pub fn owner(&self) -> Ctx {
        testkit::owner(&self.k)
    }
    pub async fn call(&self, op: &str, input: Value) -> Result<Value> {
        self.owner().call(op, input).await
    }
    pub async fn ok(&self, op: &str, input: Value) -> Value {
        self.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
    }
    pub async fn review_agent(&self) -> String {
        use chausar_providers::{Choice, runtime::Runtime, testkit::MODEL};

        self.brain.can(chausar_providers::runtime::Capabilities {
            sessions: false,
            compact: false,
            ..self.brain.capabilities()
        });
        let agent = id(&self.lead().await);
        let provider = self
            .k
            .ext::<ProviderHub>()
            .unwrap()
            .resolve(&self.k, self.owner().workspace().unwrap(), &Choice::default())
            .unwrap()
            .provider_id;
        self.ok("agents.update", json!({"id":agent,"provider_id":provider,"model":MODEL})).await;
        agent
    }

    pub async fn allow_reviews(&self, agent: &str, cents: u32, proactive: bool) -> Value {
        let before = self.ok("agents.background_reviews", json!({"agent_id":agent})).await;
        self.ok(
            "agents.set_background_reviews",
            json!({
                "previous":before["revision"],
                "enable":{
                    "agent_id":agent,
                    "seen":before["selection"]["seen"],
                    "daily_limit":{"minor":cents,"currency":"USD"},
                    "allow_reviews":true,
                    "proactive_messages":proactive
                }
            }),
        )
        .await
    }

    pub async fn lead(&self) -> Value {
        let all = self.ok("agents.list", json!({})).await;
        all.as_array().expect("a list").iter().find(|a| a["lead"] == true).expect("a lead agent").clone()
    }
    pub async fn agent(&self, name: &str) -> String {
        id(&self.ok("agents.create", json!({ "name": name })).await)
    }
    /// A conversation with the lead agent.
    pub async fn chat(&self) -> String {
        let lead = self.lead().await;
        id(&self.ok("conversations.create", json!({ "agent_ids": [lead["id"]] })).await)
    }
    pub async fn say(&self, conversation: &str, text: &str) -> Value {
        self.ok("messages.send", json!({ "conversation_id": conversation, "text": text })).await
    }
    pub async fn run(&self, id: &str) -> Value {
        self.ok("runs.get", json!({ "id": id })).await
    }
    pub async fn until(&self, run: &str, state: &str) -> Value {
        let start = Instant::now();
        loop {
            let r = self.run(run).await;
            if r["state"] == state {
                return r;
            }
            if start.elapsed() > Duration::from_secs(30) {
                let calls = self.ok("runs.calls", json!({ "id": run })).await;
                panic!(
                    "wanted {state}, got {r:#}\ncalls {calls:#}\nresults {:?}",
                    self.brain.last().map(|s| s.results)
                );
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    }
    /// The run's inputs so far, as the model would read them in its latest turn.
    pub fn heard(&self) -> String {
        self.brain.last().map(|s| s.text()).unwrap_or_default()
    }
    pub async fn turns(&self, n: usize) {
        let brain = self.brain.clone();
        testkit::eventually(&format!("turn {n}"), move || brain.seen().len() >= n).await;
    }
    /// What was said, as "who: text".
    pub async fn said(&self, conversation: &str) -> Vec<String> {
        let page = self.ok("messages.list", json!({ "conversation_id": conversation })).await;
        let list = page["messages"].as_array().or(page.as_array()).cloned().unwrap_or_default();
        list.iter()
            .rev()
            .map(|m| {
                let text: Vec<&str> =
                    m["parts"].as_array().into_iter().flatten().filter_map(|p| p["text"].as_str()).collect();
                format!("{}: {}", m["sender"]["kind"].as_str().unwrap_or("?"), text.join(" | "))
            })
            .collect()
    }
}
pub fn id(v: &Value) -> String {
    v["id"].as_str().unwrap_or_else(|| panic!("no id in {v}")).to_string()
}
pub fn text(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_else(|| panic!("no {key} in {v}")).to_string()
}

/// What is inside the mark around a tool's result.
#[allow(dead_code)]
pub fn inside(v: &Value) -> Value {
    let s = v.as_str().unwrap_or_else(|| panic!("not marked: {v}"));
    let s =
        s.strip_prefix("<outside source=\"").and_then(|s| s.split_once(">\n")).expect("an opening mark").1;
    serde_json::from_str(s.strip_suffix("\n</outside>").expect("a closing mark")).expect("JSON inside")
}
impl Desk {
    /// Every plan question of a conversation, the oldest first, as the owner's screen gets it.
    pub async fn plans(&self, conversation: &str) -> Vec<Value> {
        let page = self.ok("messages.list", json!({ "conversation_id": conversation })).await;
        let list = page["messages"].as_array().or(page.as_array()).cloned().unwrap_or_default();
        let parts = list.iter().rev().flat_map(|m| m["parts"].as_array().cloned().unwrap_or_default());
        parts.filter(|p| p["type"] == "question" && text(p, "id").starts_with("pln")).collect()
    }
    /// The plan question that still waits for an answer.
    pub async fn plan(&self, conversation: &str) -> Value {
        let all = self.plans(conversation).await;
        let mut open = all.iter().filter(|p| p["answer"].is_null() && p["gone"].is_null());
        let one = open.next().unwrap_or_else(|| panic!("no open plan question in {all:#?}")).clone();
        assert!(open.next().is_none(), "one at a time: {all:#?}");
        one
    }
    pub async fn answer(&self, question: &Value, answer: &str) -> Result<Value> {
        self.call("messages.answer", json!({ "id": question["id"], "answer": answer })).await
    }
    pub async fn plan_first(&self, agent: &str, on: bool) {
        self.ok("agents.update", json!({ "id": agent, "autonomy": "autonomous", "plan_first": on })).await;
    }
    pub fn noted(&self) -> usize {
        self.world.noted.load(Ordering::SeqCst)
    }
}
