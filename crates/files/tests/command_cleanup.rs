//! The private folders of an agent's commands, on the real queue. Only made-up files in the test's
//! own home are ever removed.
#![cfg(unix)]

use chausar_files::FilesModule;
use chausar_files::terminals::Terminals;
use chausar_kernel::{
    Autonomy, Clock, Code, Error, Home, Kernel, MINUTE, Module, NewEvent, Setup, new_id, testkit,
};
use serde_json::json;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;

/// Lets the test's agents run confined commands without a question.
struct Trusted;
#[async_trait::async_trait]
impl Module for Trusted {
    fn name(&self) -> &'static str {
        "trusted"
    }
    fn register(&self, s: &mut Setup) {
        s.autonomy(|_, _, _| Ok(Autonomy::Autonomous));
    }
}

fn open(home: &Home, clock: &Clock) -> Kernel {
    testkit::open(home.clone(), clock.clone(), vec![Box::new(FilesModule::default()), Box::new(Trusted)])
}

fn jobs(k: &Kernel, state: &str, attempts: u32) -> u32 {
    k.db()
        .read(|db| {
            Ok(db.query_row(
                "SELECT count(*) FROM jobs WHERE kind='files.cleanup' AND state=? AND attempts=?",
                (state, attempts),
                |r| r.get(0),
            )?)
        })
        .unwrap()
}

fn state(k: &Kernel, id: &str) -> String {
    k.db().read(|db| Ok(db.query_row("SELECT state FROM terminals WHERE id=?", [id], |r| r.get(0))?)).unwrap()
}

/// A command as an engine that stopped suddenly leaves it: its row, its output and its folder.
fn left_behind(k: &Kernel, agent: &str, state: &str) -> (String, PathBuf) {
    let id = new_id("term");
    let root = k.home().root().join("terminals");
    let folder = root.join("tmp").join(&id);
    fs::create_dir_all(folder.join("cache")).unwrap();
    fs::write(folder.join("cache/part.tmp"), "generated").unwrap();
    let log = root.join(format!("{id}.log"));
    fs::write(&log, "saved output").unwrap();
    let (ws, by) = (testkit::first_workspace(k), format!("agent:{agent}"));
    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO terminals(id,workspace_id,kind,title,command,cwd,state,by,log_path,cols,rows,created_at,updated_at,confinement)
                 VALUES(?1,?2,'process','Build','make','',?3,?4,?5,80,24,0,0,'confined')",
                [id.as_str(), ws.as_str(), state, by.as_str(), log.to_str().unwrap()],
            )?;
            Ok(())
        })
        .unwrap();
    (id, folder)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lost_legacy_command_has_no_proof_and_cannot_claim_a_folder_after_restart() {
    let (home, clock) = (testkit::temp_home(), Clock::manual(testkit::START));
    let k = open(&home, &clock);
    let (id, folder) = left_behind(&k, "agt_mira", "running");
    let root = home.root().join("terminals");
    let kept = home.root().join("kept.txt");
    fs::write(&kept, "the owner's").unwrap();
    symlink(&kept, folder.join("link.txt")).unwrap();
    symlink(home.root(), folder.join("link")).unwrap();
    let other = root.join("tmp/notes");
    fs::create_dir(&other).unwrap();
    // A redirected parent is refused, not followed.
    fs::rename(root.join("tmp"), root.join("held")).unwrap();
    symlink(root.join("held"), root.join("tmp")).unwrap();

    k.start().await.unwrap();
    testkit::eventually("the unverified folder was retained", || jobs(&k, "done", 1) == 1).await;
    assert_eq!(state(&k, &id), "lost");
    assert!(root.join("held").join(&id).join("cache/part.tmp").exists());
    k.shutdown().await;
    drop(k);

    fs::remove_file(root.join("tmp")).unwrap();
    fs::rename(root.join("held"), root.join("tmp")).unwrap();
    clock.advance(MINUTE);
    let k = open(&home, &clock);
    k.start().await.unwrap();
    assert_eq!(jobs(&k, "done", 1), 1);
    assert_eq!(fs::read_link(folder.join("link.txt")).unwrap(), kept);
    assert!(folder.join("link").is_symlink());
    assert!(folder.join("cache/part.tmp").is_file());
    assert!(other.is_dir());
    assert_eq!(fs::read_to_string(kept).unwrap(), "the owner's");
    assert_eq!(fs::read_to_string(root.join(format!("{id}.log"))).unwrap(), "saved output");
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn leaving_an_agent_is_atomic_and_spares_missing_replaced_and_other_folders() {
    let (home, clock) = (testkit::temp_home(), Clock::manual(testkit::START));
    let k = open(&home, &clock);
    let ws = testkit::first_workspace(&k);
    let (running, stops) = left_behind(&k, "agt_mira", "running");
    let (_, missing) = left_behind(&k, "agt_mira", "exited");
    let (_, replaced) = left_behind(&k, "agt_mira", "exited");
    let (_, others) = left_behind(&k, "agt_ishan", "exited");
    let t = Terminals::of(&k).unwrap();

    let failed = k.db().write(|tx| {
        t.leave_agent(tx, &ws, "agt_mira")?;
        Err::<(), _>(Error::internal("synthetic interruption"))
    });
    assert!(failed.is_err());
    assert_eq!((state(&k, &running).as_str(), jobs(&k, "queued", 0)), ("running", 0));

    k.db().write(|tx| t.leave_agent(tx, &ws, "agt_mira")).unwrap();
    assert_eq!((state(&k, &running).as_str(), jobs(&k, "queued", 0)), ("stopped", 3));
    fs::remove_dir_all(&missing).unwrap();
    // Keep the first folder on disk so that its identity cannot be reused.
    fs::rename(&replaced, replaced.with_extension("moved")).unwrap();
    fs::create_dir(&replaced).unwrap();
    fs::write(replaced.join("mine.txt"), "keep this").unwrap();

    k.start().await.unwrap();
    testkit::eventually("every request was settled", || jobs(&k, "done", 1) == 3).await;
    assert!(stops.join("cache/part.tmp").is_file());
    assert!(!missing.exists());
    assert_eq!(fs::read_to_string(replaced.join("mine.txt")).unwrap(), "keep this");
    assert!(replaced.with_extension("moved").join("cache/part.tmp").exists());
    assert!(others.join("cache/part.tmp").exists());
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_command_that_ignores_the_request_is_ended_and_its_files_stay() {
    if chausar_confine::support() == chausar_confine::Support::None {
        return; // An agent's command never starts by itself here.
    }
    let k = open(&testkit::temp_home(), &Clock::manual(testkit::START));
    k.start().await.unwrap();
    let ws = testkit::first_workspace(&k);
    let agent = testkit::agent(&k, "agt_mira");
    let stubborn = "trap '' HUP; echo made > \"$TMPDIR/made.tmp\"; while :; do sleep 0.1; done";
    let id = agent.call("terminals.run", json!({"command": stubborn})).await.unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let folder = k.home().root().join("terminals/tmp").join(&id);
    testkit::eventually("the command is at work", || folder.join("made.tmp").exists()).await;

    let t = Terminals::of(&k).unwrap();
    k.db()
        .write(|tx| {
            t.leave_agent(tx, &ws, "agt_mira")?;
            tx.emit(NewEvent::new(&ws, "agents", "deleted", "agt_mira", json!({})))?;
            Ok(())
        })
        .unwrap();
    testkit::eventually("the cleanup waits for the command", || jobs(&k, "waiting", 0) == 1).await;
    assert!(folder.join("made.tmp").exists());
    assert!(t.end_agent(&ws, "agt_mira").await.unwrap());
    // Asking again finds nothing left to stop.
    assert!(t.end_agent(&ws, "agt_mira").await.unwrap());
    testkit::eventually("the cleanup finished", || jobs(&k, "done", 1) == 1).await;
    assert_eq!(fs::read_to_string(folder.join("made.tmp")).unwrap(), "made\n");
    assert_eq!(state(&k, &id), "stopped");

    // A call that was already on its way starts nothing.
    let late = agent.call("terminals.run", json!({"command": "true"})).await.unwrap_err();
    assert_eq!(late.code, Code::NotFound);
    assert_eq!(t.list(&ws, true).unwrap().len(), 1);
    k.shutdown().await;
}
