mod recovery;

use super::{
    Backend, Machine, Phase, Provider, RecoveryAction, RecoveryCondition, RecoveryStatus, Request, Response,
    Snapshot, State, Status, Target, get, unavailable,
};
use crate::ComputerModule;
use chausar_kernel::{
    Actor, Autonomy, Clock, Code, Kernel, MINUTE, Migration, Module, Result, Setup, testkit,
};
use rusqlite::params;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

const ASSIGN: &str = "computer.machine_assign";
const START: &str = "computer.machine_start";
const STOP: &str = "computer.machine_stop";
const REVIEW: &str = "computer.machine_recovery_preview";
const RECOVER: &str = "computer.machine_recover";
const CURRENT: &str = "computer.machine_current";
const READ: &str = "computer.machine_read_file";
const WRITE: &str = "computer.machine_write_file";
const A: &str = "agt_remote_a";
const B: &str = "agt_remote_b";

#[derive(Default)]
struct Disk {
    generation: u64,
    attached: bool,
    running: bool,
    active: bool,
    watching: bool,
    files: BTreeMap<(String, String), String>,
    disk_incarnation: u64,
    snapshot: Option<(Snapshot, BTreeMap<(String, String), String>)>,
    applied_recovery_id: Option<String>,
}

impl Disk {
    fn save(&mut self, revision: &str, saved_at: i64) {
        self.snapshot = Some((Snapshot { id: revision.into(), saved_at }, self.files.clone()));
    }

    fn lose_disk(&mut self) {
        self.attached = false;
        self.running = false;
        self.files.clear();
    }

    fn condition(&self, action: RecoveryAction) -> RecoveryCondition {
        RecoveryCondition {
            generation: self.generation,
            phase: if self.running {
                Phase::Running
            } else if self.attached {
                Phase::Stopped
            } else {
                Phase::Missing
            },
            disk_revision: self.attached.then(|| format!("disk-{}", self.disk_incarnation)),
            snapshot: match action {
                RecoveryAction::Repair => None,
                RecoveryAction::Restore => self.snapshot.as_ref().map(|(snapshot, _)| snapshot.clone()),
            },
        }
    }

    fn recovery(&self, target: &Target) -> Response {
        Response::Recovery {
            recovery: RecoveryStatus {
                target: target.clone(),
                status: self.status(target).status(target).unwrap(),
                disk_revision: self.condition(RecoveryAction::Repair).disk_revision,
                repair_supported: true,
                restore_supported: true,
                latest_snapshot: self.snapshot.as_ref().map(|(snapshot, _)| snapshot.clone()),
                applied_recovery_id: self.applied_recovery_id.clone(),
            },
        }
    }

    fn status(&self, target: &Target) -> Response {
        Response::Status {
            status: Status {
                phase: if self.running {
                    Phase::Running
                } else if self.attached {
                    Phase::Stopped
                } else {
                    Phase::Missing
                },
                generation: self.generation,
                disk_id: self.attached.then(|| target.disk_id()),
                disk_used_bytes: self.attached.then_some(3),
                disk_free_bytes: self.attached.then_some(7),
                active_work: self.running.then_some(self.active),
                passive_view: Some(self.watching),
                background_work: None,
                awake_until: None,
            },
        }
    }
}

#[derive(Default)]
struct Remote {
    disks: Mutex<BTreeMap<String, Disk>>,
    fail_stop: Mutex<bool>,
    lose_start_reply: Mutex<bool>,
    attempts: Mutex<u32>,
    disable_recovery: Mutex<bool>,
    lose_recovery_reply: Mutex<bool>,
    return_wrong_target: Mutex<bool>,
    disk_reappears_on_recover: Mutex<bool>,
    recovery_attempts: Mutex<Vec<(String, RecoveryAction)>>,
}

#[async_trait::async_trait]
impl Provider for Remote {
    fn metering(&self) -> super::Metering {
        super::Metering::Running
    }

    fn identity(&self) -> &str {
        "fixture"
    }

    fn supports_recovery(&self) -> bool {
        !*self.disable_recovery.lock().unwrap()
    }

    async fn call(&self, input: Request) -> Result<Response> {
        let mut disks = self.disks.lock().unwrap();
        Ok(match input {
            Request::Inspect { target } => disks
                .get(&target.id)
                .map_or_else(|| Disk::default().status(&target), |disk| disk.status(&target)),
            Request::InspectRecovery { mut target } => {
                let disk = disks.get(&target.id);
                if *self.return_wrong_target.lock().unwrap() {
                    target.agent_id = Some(B.into());
                }
                disk.map_or_else(|| Disk::default().recovery(&target), |disk| disk.recovery(&target))
            }
            Request::Recover { target, generation, recovery_id, condition, action } => {
                self.recovery_attempts.lock().unwrap().push((target.id.clone(), action));
                let disk = disks.get_mut(&target.id).unwrap();
                if *self.disk_reappears_on_recover.lock().unwrap() {
                    disk.attached = true;
                    disk.disk_incarnation += 1;
                    disk.files.insert(("files".into(), "existing.txt".into()), "ZXhpc3Rpbmc=".into());
                }
                if generation <= disk.generation
                    || condition != disk.condition(action)
                    || match action {
                        RecoveryAction::Repair => !disk.attached,
                        RecoveryAction::Restore => disk.attached || disk.snapshot.is_none(),
                    }
                {
                    return Ok(Response::RecoveryConflict);
                }
                match action {
                    RecoveryAction::Repair => disk.running = true,
                    RecoveryAction::Restore => {
                        disk.files = disk.snapshot.as_ref().unwrap().1.clone();
                        disk.attached = true;
                        disk.disk_incarnation += 1;
                    }
                }
                disk.generation = generation;
                disk.applied_recovery_id = Some(recovery_id);
                if *self.lose_recovery_reply.lock().unwrap() {
                    return Err(unavailable());
                }
                disk.recovery(&target)
            }
            Request::Start { target, generation, require_existing_disk } => {
                *self.attempts.lock().unwrap() += 1;
                let disk = disks.entry(target.id.clone()).or_default();
                if generation < disk.generation || (require_existing_disk && !disk.attached) {
                    return Err(unavailable());
                }
                if !disk.attached {
                    disk.disk_incarnation += 1;
                }
                disk.attached = true;
                disk.running = true;
                disk.applied_recovery_id = None;
                disk.generation = generation;
                if *self.lose_start_reply.lock().unwrap() {
                    return Err(unavailable());
                }
                disk.status(&target)
            }
            Request::Stop { target, generation } => {
                if *self.fail_stop.lock().unwrap() {
                    return Err(unavailable());
                }
                let disk = disks.entry(target.id.clone()).or_default();
                assert!(generation >= disk.generation);
                disk.running = false;
                disk.applied_recovery_id = None;
                disk.generation = generation;
                disk.status(&target)
            }
            Request::EnsureLayout { target, generation, .. } => {
                let disk = &disks[&target.id];
                assert!(disk.running);
                assert_eq!(generation, disk.generation);
                Response::Ready
            }
            Request::ReadFile { target, generation, location } => {
                let disk = &disks[&target.id];
                assert!(disk.running);
                assert_eq!(generation, disk.generation);
                match disk.files.get(&(location.directory, location.path)) {
                    Some(base64) => Response::File { base64: base64.clone() },
                    None => Response::NotFound,
                }
            }
            Request::WriteFile { target, generation, location, base64, .. } => {
                let disk = disks.get_mut(&target.id).unwrap();
                assert!(disk.running);
                assert_eq!(generation, disk.generation);
                disk.files.insert((location.directory, location.path), base64);
                Response::Written
            }
            Request::ListFiles { .. } => Response::Files { names: vec![] },
        })
    }
}

struct Fixture(Option<Arc<Remote>>, Autonomy);

#[async_trait::async_trait]
impl Module for Fixture {
    fn name(&self) -> &'static str {
        "computer_machine_fixture"
    }

    fn migrations(&self) -> Vec<Migration> {
        vec![Migration {
            module: self.name(),
            version: 1,
            sql: "CREATE TABLE agents(id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, state TEXT NOT NULL) STRICT;",
        }]
    }

    fn register(&self, setup: &mut Setup) {
        let autonomy = self.1;
        setup.autonomy(move |_, _, _| Ok(autonomy));
        if let Some(remote) = &self.0 {
            setup.provide(Arc::new(Backend::new(remote.clone())));
        }
    }
}

async fn fixture(remote: Option<Arc<Remote>>, autonomy: Autonomy) -> Kernel {
    let k = testkit::open(
        testkit::temp_home(),
        Clock::manual(testkit::START),
        vec![Box::new(ComputerModule), Box::new(Fixture(remote, autonomy))],
    );
    let ws = testkit::first_workspace(&k);
    k.db()
        .write(|tx| {
            for id in [A, B] {
                tx.execute("INSERT INTO agents VALUES(?,?,'active')", params![id, ws])?;
            }
            Ok(())
        })
        .unwrap();
    k.start().await.unwrap();
    k
}

async fn assign(k: &Kernel, agent: &str, scope: &str) -> String {
    testkit::owner(k).call(ASSIGN, json!({"agent_id":agent,"scope":scope})).await.unwrap()["id"]
        .as_str()
        .unwrap()
        .into()
}

async fn wait_for(k: &Kernel, id: &str, desired: State) {
    let ws = testkit::first_workspace(k);
    testkit::eventually("remote computer state", || {
        k.db().read(|db| get(db, &ws, id)).unwrap().state == desired
    })
    .await;
}

async fn wait_for_layout(k: &Kernel, id: &str, agent: &str) {
    testkit::eventually("remote computer layout", || {
        k.db()
            .read(|db| {
                Ok(db.prepare(
                "SELECT 1 FROM computer_machine_assignments a JOIN computer_machines m ON m.id=a.machine_id
                 WHERE a.agent_id=? AND a.machine_id=? AND a.layout_generation=m.generation",
            )?.exists(params![agent, id])?)
            })
            .unwrap()
    })
    .await;
}

async fn ready(k: &Kernel, id: &str, agent: &str) {
    testkit::owner(k).call(START, json!({"id":id})).await.unwrap();
    wait_for(k, id, State::Running).await;
    wait_for_layout(k, id, agent).await;
}

fn path(agent: &str, area: &str, path: &str) -> Value {
    json!({"agent_id":agent,"area":area,"path":path})
}

#[test]
fn lifecycle_machine_is_sound() {
    assert!(chausar_kernel::machine::describe::<Machine>().audit().is_empty());
}

#[tokio::test]
async fn file_write_review_binds_the_exact_text_path_and_computer_generation() {
    let remote = Arc::new(Remote::default());
    let k = fixture(Some(remote), Autonomy::Suggest).await;
    let owner = testkit::owner(&k);
    let agent = testkit::agent(&k, A);
    let machine = assign(&k, A, "shared").await;
    ready(&k, &machine, A).await;
    let file = path(A, "shared", "notice.txt");
    let previous = "Previous private words";
    owner.call(WRITE, json!({"file":file,"text":previous,"key":"previous"})).await.unwrap();
    let text = "First line\nनमस्ते\n";
    let input = json!({"file":file,"text":text,"key":"reviewed"});
    let err = agent.call(WRITE, input).await.unwrap_err();
    assert_eq!(err.code, Code::ApprovalRequired);
    let request = err.data.unwrap();
    let id = &request["approval_id"];
    let pending = owner.call("approvals.get", json!({"id":id})).await.unwrap();
    let facts = &pending["facts"];
    let lines = facts["shown"].as_array().unwrap();
    let line = |label: &str| &lines.iter().find(|line| line["label"] == label).unwrap()["text"];
    assert_eq!(line("Shared remote computer"), machine.as_str());
    assert_eq!(line("Remote file path"), "shared/notice.txt");
    assert_eq!(line("Size in bytes"), text.len().to_string().as_str());
    assert_eq!(line("UTF-8 text to write"), text);
    assert_eq!(line("Note"), "Create this file or replace its contents if it already exists.");
    assert!(!pending.to_string().contains(previous));
    let seen = &facts["bound"];
    assert!(seen.is_string());
    for edited in [
        json!({"file":file,"text":"Changed text","key":"reviewed"}),
        json!({"file":path(A,"own","notice.txt"),"text":text,"key":"reviewed"}),
    ] {
        let preview = owner.call("approvals.preview", json!({"id":id,"input":edited})).await.unwrap();
        assert_ne!(&preview["bound"], seen);
    }

    owner.call(STOP, json!({"id":machine})).await.unwrap();
    wait_for(&k, &machine, State::Stopped).await;
    ready(&k, &machine, A).await;
    let stale =
        owner.call("approvals.answer", json!({"id":id,"seen":seen,"approve":true})).await.unwrap_err();
    assert_eq!(stale.code, Code::Conflict);
    assert_eq!(owner.call(READ, file.clone()).await.unwrap()["text"], previous);
    let current = owner.call("approvals.get", json!({"id":id})).await.unwrap();
    assert_ne!(&current["facts"]["bound"], seen);
    owner
        .call("approvals.answer", json!({"id":id,"seen":current["facts"]["bound"],"approve":true}))
        .await
        .unwrap();
    testkit::eventually("remote write approval finished", || {
        owner
            .read(|db| {
                Ok(db.query_row("SELECT state FROM approvals WHERE id=?", [id.as_str().unwrap()], |r| {
                    r.get::<_, String>(0)
                })?)
            })
            .unwrap()
            == "done"
    })
    .await;
    assert_eq!(owner.call(READ, file).await.unwrap()["text"], text);
    k.shutdown().await;
}

#[tokio::test]
async fn private_disk_survives_stop_and_reassignment_without_crossing_to_shared() {
    let remote = Arc::new(Remote::default());
    let k = fixture(Some(remote.clone()), Autonomy::Autonomous).await;
    let owner = testkit::owner(&k);
    let private = assign(&k, A, "private").await;
    assert_ne!(private, assign(&k, B, "private").await);
    ready(&k, &private, A).await;
    let ws = testkit::first_workspace(&k);
    let record = k.db().read(|db| get(db, &ws, &private)).unwrap();
    assert_eq!(record.running_since, Some(k.now()));
    assert_eq!(record.last_used_at, None);

    let own = path(A, "own", "notes.txt");
    owner.call(WRITE, json!({"file":own,"text":"private notes","key":"one"})).await.unwrap();
    assert_eq!(k.db().read(|db| get(db, &ws, &private)).unwrap().last_used_at, Some(k.now()));
    let shared = assign(&k, A, "shared").await;
    wait_for(&k, &private, State::Stopped).await;
    assert_ne!(private, shared);
    assert_eq!(shared, assign(&k, B, "shared").await);
    ready(&k, &shared, B).await;
    assert_eq!(owner.call(READ, own.clone()).await.unwrap_err().code, Code::NotFound);
    owner.call(WRITE, json!({"file":own,"text":"A’s shared-computer notes","key":"two"})).await.unwrap();
    assert_eq!(owner.call(READ, path(B, "own", "notes.txt")).await.unwrap_err().code, Code::NotFound);
    owner
        .call(WRITE, json!({"file":path(A,"shared","notes.txt"),"text":"intentionally shared","key":"three"}))
        .await
        .unwrap();
    assert_eq!(
        owner.call(READ, path(B, "shared", "notes.txt")).await.unwrap()["text"],
        "intentionally shared"
    );
    for rejected in
        ["../notes.txt", "/notes.txt", "nested/../notes.txt", "nested\\notes.txt", "nested//notes.txt"]
    {
        assert_eq!(owner.call(READ, path(A, "own", rejected)).await.unwrap_err().code, Code::InvalidInput);
    }

    assert_eq!(private, assign(&k, A, "private").await);
    ready(&k, &private, A).await;
    assert_eq!(owner.call(READ, own).await.unwrap()["text"], "private notes");
    let stranger = k.ctx(Actor::Owner, Some("ws_remote_other"));
    assert_eq!(stranger.call(STOP, json!({"id":private})).await.unwrap_err().code, Code::NotFound);
    k.shutdown().await;
}

#[tokio::test]
async fn uncertain_start_is_reconciled_by_inspection_and_held_workspace_stops() {
    let remote = Arc::new(Remote::default());
    *remote.lose_start_reply.lock().unwrap() = true;
    let k = fixture(Some(remote.clone()), Autonomy::Autonomous).await;
    let owner = testkit::owner(&k);
    let id = assign(&k, A, "private").await;
    owner.call(START, json!({"id":id})).await.unwrap();
    let ws = testkit::first_workspace(&k);
    testkit::eventually("a lost provider reply", || {
        k.db()
            .read(|db| {
                let saved = get(db, &ws, &id)?.error.is_some();
                let waiting = db
                    .prepare("SELECT 1 FROM jobs WHERE state='waiting' AND wait_for=?")?
                    .exists([format!("computer_machine:{id}")])?;
                Ok(saved && waiting)
            })
            .unwrap()
    })
    .await;
    k.clock().advance(MINUTE);
    wait_for(&k, &id, State::Running).await;
    assert_eq!(*remote.attempts.lock().unwrap(), 1);
    k.db()
        .write(|tx| {
            chausar_kernel::hold::put(tx, &ws, chausar_kernel::hold::Why::Leaving)?;
            super::schedule(tx, &ws, &id)
        })
        .unwrap();
    assert_eq!(owner.call(CURRENT, json!({"agent_id":A})).await.unwrap_err().code, Code::NotAllowedNow);
    wait_for(&k, &id, State::Stopped).await;
    assert!(remote.disks.lock().unwrap()[&id].attached);
    k.shutdown().await;
}

#[tokio::test]
async fn agents_cannot_change_or_impersonate_assignments_at_any_autonomy() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let k = fixture(Some(Arc::new(Remote::default())), level).await;
        let id = assign(&k, B, "private").await;
        let agent = testkit::agent(&k, A);
        assert!(agent.call(ASSIGN, json!({"agent_id":B,"scope":"shared"})).await.is_err());
        assert!(agent.call(START, json!({"id":id})).await.is_err());
        assert!(agent.call(REVIEW, json!({"id":id})).await.is_err());
        assert!(
            agent
                .call(RECOVER, json!({"id":id,"review_id":"rcr_forbidden","action":"restore"}))
                .await
                .is_err()
        );
        assert!(agent.call(CURRENT, json!({"agent_id":B})).await.is_err());
        assert!(agent.call(READ, path(B, "own", "notes.txt")).await.is_err());
        assert!(
            agent
                .call(WRITE, json!({"file":path(B,"own","notes.txt"),"text":"x","key":"forbidden"}))
                .await
                .is_err()
        );
        k.shutdown().await;
    }
}

#[tokio::test]
async fn missing_provider_leaves_inventory_usable_without_assigning_a_machine() {
    let k = fixture(None, Autonomy::Autonomous).await;
    let owner = testkit::owner(&k);
    let inventory = owner.call("computer.machine_list", json!({})).await.unwrap();
    assert_eq!(inventory["configured"], false);
    assert_eq!(
        owner.call(ASSIGN, json!({"agent_id":A,"scope":"private"})).await.unwrap_err().code,
        Code::Unavailable
    );
    assert!(owner.call(CURRENT, json!({"agent_id":A})).await.unwrap().is_null());
    let ws = testkit::first_workspace(&k);
    k.db().write(|tx| {
        tx.execute(
            "INSERT INTO computer_machines(id,workspace_id,scope,agent_id,backend_id,state,created_at,updated_at,metering)
             VALUES('rcm_offline',?,'private',?,'fixture','stopped',?,?,'unknown')",
            params![ws, A, tx.now, tx.now],
        )?;
        Ok(())
    }).unwrap();
    assert_eq!(owner.call(REVIEW, json!({"id":"rcm_offline"})).await.unwrap_err().code, Code::Unavailable);
    k.shutdown().await;
}

async fn wait_for_check(k: &Kernel, id: &str) {
    testkit::eventually("next machine status check", || {
        k.db()
            .read(|db| {
                Ok(db
                    .prepare("SELECT 1 FROM jobs WHERE state='waiting' AND wait_for=? AND run_at>?")?
                    .exists(params![format!("computer_machine:{id}"), k.now()])?)
            })
            .unwrap()
    })
    .await;
}

#[tokio::test]
async fn a_metered_machine_stops_after_idle_time_but_preserves_the_disk() {
    let remote = Arc::new(Remote::default());
    let k = fixture(Some(remote.clone()), Autonomy::Autonomous).await;
    let id = assign(&k, A, "private").await;
    ready(&k, &id, A).await;
    wait_for_check(&k, &id).await;
    k.clock().advance(9 * MINUTE);
    let file = path(A, "own", "idle.txt");
    testkit::owner(&k).call(WRITE, json!({"file":file,"text":"keep this","key":"first"})).await.unwrap();
    k.clock().advance(MINUTE);
    wait_for_check(&k, &id).await;
    let ws = testkit::first_workspace(&k);
    assert_eq!(k.db().read(|db| get(db, &ws, &id)).unwrap().state, State::Running);
    k.clock().advance(9 * MINUTE);
    wait_for(&k, &id, State::Stopped).await;
    let record = k.db().read(|db| get(db, &ws, &id)).unwrap();
    assert!(record.disk_seen);
    assert_eq!(record.running_since, None);
    ready(&k, &id, A).await;
    assert_eq!(testkit::owner(&k).call(READ, file).await.unwrap()["text"], "keep this");
    k.shutdown().await;
}

#[tokio::test]
async fn a_passive_view_has_a_limit_and_confirmed_execution_survives_it() {
    let remote = Arc::new(Remote::default());
    let k = fixture(Some(remote.clone()), Autonomy::Autonomous).await;
    let id = assign(&k, A, "shared").await;
    ready(&k, &id, A).await;
    wait_for_check(&k, &id).await;
    remote.disks.lock().unwrap().get_mut(&id).unwrap().watching = true;
    k.clock().advance(119 * MINUTE);
    wait_for_check(&k, &id).await;
    remote.disks.lock().unwrap().get_mut(&id).unwrap().active = true;
    k.clock().advance(MINUTE);
    wait_for_check(&k, &id).await;
    let ws = testkit::first_workspace(&k);
    assert_eq!(k.db().read(|db| get(db, &ws, &id)).unwrap().state, State::Running);
    remote.disks.lock().unwrap().get_mut(&id).unwrap().active = false;
    k.clock().advance(MINUTE);
    wait_for(&k, &id, State::Stopped).await;
    k.shutdown().await;
}
