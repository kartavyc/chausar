use super::runtime::{Config, Output, Runner, Runtime};
use super::{Sandbox, State};
use crate::ComputerModule;
use chausar_kernel::{
    Actor, Autonomy, Clock, Code, Kernel, MINUTE, Module, Result, Role, SECOND, Setup, testkit,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

const CREATE: &str = "computer.sandbox_create";
const INSPECT: &str = "computer.sandbox_inspect";
const CLOSE: &str = "computer.sandbox_close";
const LIST: &str = "computer.sandbox_list";
const IMAGE: &str = "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

struct FakeContainer {
    id: String,
    label: String,
    running: bool,
}

#[derive(Default)]
struct FakeState {
    calls: Vec<Vec<String>>,
    containers: BTreeMap<String, FakeContainer>,
    lose_create_reply: bool,
    fail_remove: bool,
    foreign_store: bool,
    missing_controller: bool,
    bind_mount: bool,
}

#[derive(Clone, Default)]
struct Fake(Arc<Mutex<FakeState>>);

impl Fake {
    fn calls(&self, action: &str) -> usize {
        self.0.lock().unwrap().calls.iter().filter(|args| args[0] == action).count()
    }
}

#[async_trait::async_trait]
impl Runner for Fake {
    async fn run(&self, _: &Config, hooks: &Path, args: &[&str]) -> Result<Output> {
        assert!(hooks.is_dir() && hooks.read_dir().unwrap().next().is_none());
        let mut state = self.0.lock().unwrap();
        state.calls.push(args.iter().map(|s| (*s).to_owned()).collect());
        let ok = |v: Value| Output { code: Some(0), stdout: serde_json::to_vec(&v).unwrap() };
        let exit = |code| Output { code: Some(code), stdout: vec![] };
        Ok(match args {
            ["info", "--format=json"] => ok(json!({
                "host": {
                    "cgroupVersion": "v2",
                    "cgroupControllers": if state.missing_controller { vec!["cpu", "pids"] } else { vec!["cpu", "memory", "pids"] },
                    "security": {"rootless": true, "seccompEnabled": true}
                },
                "store": {"graphRoot": if state.foreign_store { "/foreign" } else { "/fixture" }, "runRoot": "/scratch"}
            })),
            ["create", "--name", name, "--label", label, ..] => {
                for flag in [
                    "--pull=never",
                    "--network=none",
                    "--no-hosts",
                    "--http-proxy=false",
                    "--env-host=false",
                    "--userns=nomap",
                    "--user=1000:1000",
                    "--pid=private",
                    "--ipc=private",
                    "--uts=private",
                    "--cgroupns=private",
                    "--cap-drop=ALL",
                    "--security-opt=no-new-privileges",
                    "--read-only",
                    "--read-only-tmpfs=false",
                    "--image-volume=ignore",
                    "--cpus=1",
                    "--memory=512m",
                    "--memory-swap=512m",
                    "--pids-limit=128",
                    "--log-driver=none",
                    "--no-healthcheck",
                    "--restart=no",
                    "--entrypoint=/usr/bin/sleep",
                    "--tmpfs=/workspace:rw,nosuid,nodev,exec,mode=1777,size=256m",
                    "--tmpfs=/tmp:rw,nosuid,nodev,noexec,mode=1777,size=64m",
                ] {
                    assert!(args.contains(&flag), "missing {flag}");
                }
                let seconds = args.last().unwrap().parse::<u64>().unwrap();
                assert!((1..=7200).contains(&seconds));
                assert!(args.contains(&format!("--timeout={seconds}").as_str()));
                assert_eq!(args[args.len() - 3..args.len() - 1], ["--", IMAGE]);
                assert_eq!(label.strip_prefix("io.chausar.sandbox="), name.strip_prefix("chausar-"));
                let id = hex::encode(Sha256::digest(name));
                assert!(
                    state
                        .containers
                        .insert(
                            (*name).into(),
                            FakeContainer {
                                id,
                                label: label.split_once('=').unwrap().1.into(),
                                running: false,
                            }
                        )
                        .is_none()
                );
                exit(if state.lose_create_reply { 125 } else { 0 })
            }
            ["container", "exists", name] => exit(if state.containers.contains_key(*name) { 0 } else { 1 }),
            ["container", "inspect", name] => {
                let container = &state.containers[*name];
                ok(json!([{
                    "Id": container.id,
                    "Config": {"Labels": {"io.chausar.sandbox": container.label}},
                    "State": {"Running": container.running},
                    "Mounts": if state.bind_mount { json!([{"Type": "bind", "Destination": "/workspace"}]) } else { json!([]) }
                }]))
            }
            ["start", id] => {
                state.containers.values_mut().find(|container| container.id == *id).unwrap().running = true;
                exit(0)
            }
            ["rm", "--force", "--ignore", "--volumes", id] => {
                if state.fail_remove {
                    exit(125)
                } else {
                    state.containers.retain(|_, container| container.id != *id);
                    exit(0)
                }
            }
            _ => panic!("unexpected runtime call: {args:?}"),
        })
    }
}

struct Fixture(Option<String>, Fake, Autonomy);

impl Module for Fixture {
    fn name(&self) -> &'static str {
        "sandbox_fixture"
    }
    fn register(&self, setup: &mut Setup) {
        let level = self.2;
        setup.autonomy(move |_, _, _| Ok(level));
        setup.provide(Arc::new(Runtime {
            config: Config {
                program: "/fixture/podman".into(),
                home: "/fixture/home".into(),
                session: "/fixture/session".into(),
                machine: "00112233445566778899aabbccddeeff".into(),
                image: self.0.clone(),
            },
            runner: Box::new(self.1.clone()),
        }));
    }
}

fn open(image: Option<&str>, fake: Fake, autonomy: Autonomy) -> Kernel {
    testkit::open(
        testkit::temp_home(),
        Clock::manual(testkit::START),
        vec![Box::new(ComputerModule), Box::new(Fixture(image.map(str::to_owned), fake, autonomy))],
    )
}

fn record(k: &Kernel, id: &Value) -> super::Record {
    let ws = testkit::first_workspace(k);
    k.db().read(|db| super::get(db, &ws, id.as_str().unwrap())).unwrap().record
}

fn state(k: &Kernel, id: &Value) -> State {
    record(k, id).state
}

async fn reaches(k: &Kernel, id: &Value, target: State) {
    testkit::eventually("sandbox state", || state(k, id) == target).await;
}

async fn request(k: &Kernel, ttl: u32) -> Value {
    testkit::owner(k).call(CREATE, json!({"ttl_minutes":ttl})).await.unwrap()["id"].clone()
}

#[test]
fn sandbox_machine_is_sound() {
    assert!(chausar_kernel::machine::describe::<Sandbox>().audit().is_empty());
}

#[tokio::test]
async fn even_a_standing_allow_requires_an_exact_yes_at_every_autonomy_level() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let fake = Fake::default();
        let k = open(Some(IMAGE), fake.clone(), level);
        k.start().await.unwrap();
        let owner = testkit::owner(&k);
        owner
            .call(
                "permissions.save",
                json!({"policy": {
                    "title":"Sandbox rule", "rule":"allow", "scope":{"tools":[CREATE]}
                }}),
            )
            .await
            .unwrap();

        let agent = testkit::agent(&k, "agent_sandbox");
        let denial = agent.call(CREATE, json!({"ttl_minutes": 1})).await.unwrap_err();
        assert_eq!(denial.code, Code::ApprovalRequired);
        let id = denial.data.unwrap()["approval_id"].clone();
        assert_eq!(fake.calls("create"), 0);
        let view = owner.call("approvals.get", json!({"id":id})).await.unwrap();
        assert!(view["facts"]["shown"].to_string().contains(IMAGE));
        let seen = &view["facts"]["bound"];
        assert_eq!(
            owner
                .call(
                    "approvals.answer",
                    json!({
                        "id":id,"approve":true,"seen":seen,"remember":"same"
                    })
                )
                .await
                .unwrap_err()
                .code,
            Code::InvalidInput
        );
        assert_eq!(
            owner
                .call(
                    "approvals.answer",
                    json!({
                        "id":id,"approve":true,"seen":seen,"input":{"ttl_minutes":120}
                    })
                )
                .await
                .unwrap_err()
                .code,
            Code::InvalidInput
        );
        assert_eq!(fake.calls("start"), 0);
        owner.call("approvals.answer", json!({"id":id,"approve":true,"seen":seen})).await.unwrap();
        testkit::eventually("approved sandbox started", || fake.calls("start") == 1).await;
        k.shutdown().await;
    }
}

#[tokio::test]
async fn scopes_inspection_and_close_and_reserves_capacity_atomically() {
    let fake = Fake::default();
    let k = open(Some(IMAGE), fake.clone(), Autonomy::Autonomous);
    k.start().await.unwrap();
    let owner = testkit::owner(&k);
    let (one, two, three) = tokio::join!(
        owner.call(CREATE, json!({})),
        owner.call(CREATE, json!({})),
        owner.call(CREATE, json!({}))
    );
    let mut ids = vec![];
    for result in [one, two, three] {
        match result {
            Ok(row) => ids.push(row["id"].clone()),
            Err(error) => assert_eq!(error.code, Code::BudgetExceeded),
        }
    }
    assert_eq!(ids.len(), 2);
    let id = &ids[0];
    reaches(&k, id, State::Active).await;
    assert_eq!(owner.call(INSPECT, json!({"id":id})).await.unwrap()["runtime_state"], "running");
    let work =
        owner.call("workspaces.create", json!({"name":"Another workspace","kind":"personal"})).await.unwrap();
    let elsewhere = k.ctx(Actor::Owner, work["id"].as_str());
    assert_eq!(elsewhere.call(LIST, json!({})).await.unwrap(), json!([]));
    for op in [INSPECT, CLOSE] {
        assert_eq!(elsewhere.call(op, json!({"id":id})).await.unwrap_err().code, Code::NotFound);
        assert_eq!(
            testkit::agent(&k, "agent_a").call(op, json!({"id":id})).await.unwrap_err().code,
            Code::Denied
        );
    }
    for role in [Role::Member, Role::Viewer] {
        let person =
            k.ctx(Actor::Person { device_id: "test_device".into(), role }, owner.workspace_opt().as_deref());
        assert_eq!(person.call(CREATE, json!({})).await.unwrap_err().code, Code::Denied);
    }
    let internal = k.ctx(Actor::system("fixture"), owner.workspace_opt().as_deref());
    assert_eq!(internal.call(CREATE, json!({})).await.unwrap_err().code, Code::Denied);
    owner.call(CLOSE, json!({"id":id})).await.unwrap();
    reaches(&k, id, State::Closed).await;
    owner.call(CLOSE, json!({"id":id})).await.unwrap();
    assert_eq!(fake.calls("rm"), 1);
    request(&k, 1).await;
    k.shutdown().await;
}

#[tokio::test]
async fn expiry_cleans_a_sandbox_even_when_its_workspace_is_held() {
    let fake = Fake::default();
    let k = open(Some(IMAGE), fake.clone(), Autonomy::Prepare);
    k.start().await.unwrap();
    let id = request(&k, 1).await;
    reaches(&k, &id, State::Active).await;
    let ws = testkit::first_workspace(&k);
    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO holds(workspace_id,why,since) VALUES(?,'fixture',?)",
                rusqlite::params![ws, tx.now],
            )?;
            Ok(())
        })
        .unwrap();
    k.clock().advance(MINUTE);
    reaches(&k, &id, State::Closed).await;
    assert_eq!(fake.calls("rm"), 1);
    assert!(fake.0.lock().unwrap().containers.is_empty());
    k.shutdown().await;
}

#[tokio::test]
async fn uncertain_start_is_never_replayed_and_a_new_store_cannot_acknowledge_cleanup() {
    let fake = Fake::default();
    fake.0.lock().unwrap().lose_create_reply = true;
    let k = open(Some(IMAGE), fake.clone(), Autonomy::Prepare);
    k.start().await.unwrap();
    let id = request(&k, 30).await;
    reaches(&k, &id, State::Closing).await;
    fake.0.lock().unwrap().foreign_store = true;
    k.clock().advance(20 * SECOND);
    testkit::eventually("storage change recorded", || record(&k, &id).cleanup_error.is_some()).await;
    assert_eq!(fake.calls("rm"), 0);
    {
        let mut state = fake.0.lock().unwrap();
        state.foreign_store = false;
        state.fail_remove = true;
    }
    let owner = testkit::owner(&k);
    owner.call(CLOSE, json!({"id":id})).await.unwrap();
    testkit::eventually("cleanup retried", || fake.calls("rm") == 1).await;
    fake.0.lock().unwrap().fail_remove = false;
    owner.call(CLOSE, json!({"id":id})).await.unwrap();
    reaches(&k, &id, State::Closed).await;
    let result = owner.call(INSPECT, json!({"id":id})).await.unwrap();
    assert!(result["sandbox"]["start_error"].is_object());
    assert!(result["sandbox"]["cleanup_error"].is_null());
    assert_eq!(fake.calls("create"), 1);
    assert_eq!(fake.calls("start"), 0);
    k.shutdown().await;
}

#[tokio::test]
async fn missing_configuration_and_missing_cpu_memory_or_process_isolation_fail_closed() {
    let fake = Fake::default();
    let k = open(None, fake.clone(), Autonomy::Autonomous);
    assert_eq!(testkit::owner(&k).call(CREATE, json!({})).await.unwrap_err().code, Code::Missing);
    assert_eq!(fake.calls("info"), 0);

    fake.0.lock().unwrap().missing_controller = true;
    let other = open(Some(IMAGE), fake.clone(), Autonomy::Autonomous);
    let owner = testkit::owner(&other);
    assert_eq!(owner.call(CREATE, json!({"ttl_minutes":121})).await.unwrap_err().code, Code::InvalidInput);
    assert_eq!(owner.call(CREATE, json!({"command":"anything"})).await.unwrap_err().code, Code::InvalidInput);
    assert_eq!(owner.call(CREATE, json!({})).await.unwrap_err().code, Code::Unavailable);
    assert_eq!(fake.calls("create"), 0);
    assert_eq!(owner.call(LIST, json!({})).await.unwrap(), json!([]));
}

#[tokio::test]
async fn an_injected_mount_prevents_start_and_a_foreign_container_is_never_removed() {
    let fake = Fake::default();
    fake.0.lock().unwrap().bind_mount = true;
    let k = open(Some(IMAGE), fake.clone(), Autonomy::Prepare);
    k.start().await.unwrap();
    let id = request(&k, 30).await;
    reaches(&k, &id, State::Closing).await;
    fake.0.lock().unwrap().containers.values_mut().next().unwrap().label = "foreign".into();
    k.clock().advance(20 * SECOND);
    testkit::eventually("ownership failure recorded", || record(&k, &id).cleanup_error.is_some()).await;
    assert_eq!(fake.calls("start"), 0);
    assert_eq!(fake.calls("rm"), 0);
    assert_eq!(state(&k, &id), State::Closing);
    k.shutdown().await;
}

#[tokio::test]
async fn interrupted_provisioning_is_reaped_after_the_worker_starts_again() {
    let fake = Fake::default();
    let k = open(Some(IMAGE), fake.clone(), Autonomy::Prepare);
    let cancelled = request(&k, 1).await;
    let owner = testkit::owner(&k);
    assert_eq!(owner.call(CLOSE, json!({"id":cancelled})).await.unwrap()["state"], "closed");

    let id = request(&k, 1).await;
    let row = record(&k, &id);
    k.db()
        .write(|tx| {
            tx.advance::<Sandbox>(&row.id, super::Event::Begin, None)?;
            Ok(())
        })
        .unwrap();
    fake.0
        .lock()
        .unwrap()
        .containers
        .insert(row.container_name, FakeContainer { id: "a".repeat(64), label: row.id, running: true });

    k.start().await.unwrap();
    reaches(&k, &id, State::Closing).await;
    k.clock().advance(20 * SECOND);
    reaches(&k, &id, State::Closed).await;
    assert_eq!(fake.calls("create"), 0);
    assert_eq!(fake.calls("start"), 0);
    assert_eq!(fake.calls("rm"), 1);
    k.shutdown().await;
}
