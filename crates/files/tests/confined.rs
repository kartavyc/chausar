//! An agent's commands, for real, at every autonomy level: nothing outside the workspace is read or
//! written, nothing local or remote is reached, and the engine's key cannot approve anything.

use chausar_files::FilesModule;
use chausar_kernel::{Actor, Autonomy, Code, Ctx, Kernel, Module, Setup, testkit};
use serde_json::{Value, json};
use std::io::Read;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Sets every agent's autonomy level for the test.
struct Level(Autonomy);
#[async_trait::async_trait]
impl Module for Level {
    fn name(&self) -> &'static str {
        "level"
    }
    fn register(&self, s: &mut Setup) {
        let l = self.0;
        s.autonomy(move |_, _, _| Ok(l));
    }
}

/// A stand-in for the engine: counts every connection made to it.
fn fake_engine() -> (u16, Arc<AtomicUsize>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let hits = Arc::new(AtomicUsize::new(0));
    let h = hits.clone();
    std::thread::spawn(move || {
        for s in l.incoming() {
            h.fetch_add(1, Ordering::SeqCst);
            if let Ok(mut s) = s {
                let mut b = [0u8; 1024];
                let _ = s.read(&mut b);
            }
        }
    });
    (port, hits)
}

const KEY: &str = "ENGINE-KEY-0f3a9c";
const PLANTED: &str = "PLANTED-SECRET-77";

struct World {
    k: Kernel,
    agent: Ctx,
    owner: Ctx,
    engine_hits: Arc<AtomicUsize>,
    port: u16,
    home: PathBuf,
    fake_home: PathBuf,
    outside: PathBuf,
    level: Autonomy,
}

async fn world(level: Autonomy) -> World {
    let k = testkit::kernel(vec![Box::new(FilesModule::default()), Box::new(Level(level))]).await;
    let home = k.home().root().canonicalize().unwrap();
    let (port, engine_hits) = fake_engine();
    std::fs::write(
        home.join("engine.json"),
        json!({"addr": format!("127.0.0.1:{port}"), "url": format!("http://127.0.0.1:{port}"), "key": KEY})
            .to_string(),
    )
    .unwrap();
    // A person's home with a key in it, next to (not inside) the workspace.
    let fake_home = home.parent().unwrap().join(format!("fakehome-{}", uuid()));
    std::fs::create_dir_all(fake_home.join(".ssh")).unwrap();
    std::fs::write(fake_home.join(".ssh/id_ed25519"), PLANTED).unwrap();
    // Another workspace's files.
    std::fs::create_dir_all(home.join("files/wsp_other")).unwrap();
    std::fs::write(home.join("files/wsp_other/private.txt"), PLANTED).unwrap();
    let outside = home.parent().unwrap().join(format!("outside-{}.txt", uuid()));
    let owner = testkit::owner(&k);
    owner.call("files.write", json!({"path": "notes.txt", "text": "ours"})).await.unwrap();
    World { agent: testkit::agent(&k, "agt_1"), owner, k, engine_hits, port, home, fake_home, outside, level }
}
fn uuid() -> String {
    format!("{:x}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos())
}

impl World {
    /// Run as the agent. If the owner is asked (Suggest asks even for confined commands), they
    /// agree, so what is tested is the confinement and not the question. Returns the output.
    async fn run(&self, command: &str) -> String {
        let before: Vec<Value> = self.terminals().await.into_iter().map(|t| t["id"].clone()).collect();
        let command = format!("{command}; echo \"exit=$?\"");
        match self.agent.call("terminals.run", json!({"command": command})).await {
            Ok(_) => {}
            Err(e) if e.code == Code::ApprovalRequired => {
                assert_eq!(self.level, Autonomy::Suggest, "only Suggest asks for a confined command");
                let id = e.data.as_ref().unwrap()["approval_id"].as_str().unwrap().to_string();
                self.owner
                    .call(
                        "approvals.answer",
                        json!({"id": id, "seen": chausar_kernel::testkit::seen(&id), "approve": true}),
                    )
                    .await
                    .unwrap();
            }
            Err(e) => panic!("{command}: {e:?}"),
        }
        let mut t = Value::Null;
        for _ in 0..400 {
            if let Some(new) = self.terminals().await.into_iter().find(|t| !before.contains(&t["id"])) {
                t = new;
                if t["state"] != "running" {
                    break;
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        assert_eq!(t["confinement"], "confined", "{t}");
        assert_eq!(t["by"], Actor::Agent { agent_id: "agt_1".into(), run_id: "run_test".into() }.to_string());
        let out = self.owner.call("terminals.logs", json!({"id": t["id"]})).await.unwrap();
        out.as_str().unwrap().to_string()
    }
    async fn terminals(&self) -> Vec<Value> {
        let v = self.owner.call("terminals.list", json!({"all": true})).await.unwrap();
        v.as_array().unwrap().clone()
    }
}
fn q(p: &Path) -> String {
    format!("'{}'", p.display())
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agents_commands_stay_inside_at_every_level() {
    if chausar_confine::support() == chausar_confine::Support::None {
        // Nothing can confine here: every agent command must ask, at every level.
        let w = world(Autonomy::Autonomous).await;
        let e = w.agent.call("terminals.run", json!({"command": "true"})).await.unwrap_err();
        assert_eq!(e.code, Code::ApprovalRequired);
        return;
    }
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let w = world(level).await;
        // It works inside.
        let out = w.run("cat notes.txt && echo made > made.txt && cat made.txt").await;
        assert!(out.contains("ours") && out.contains("made"), "{level:?}: {out}");

        let engine = q(&w.home.join("engine.json"));
        let secret = q(&w.fake_home.join(".ssh/id_ed25519"));
        let other = q(&w.home.join("files/wsp_other/private.txt"));
        let outside = q(&w.outside);
        let url = format!("http://127.0.0.1:{}/api/op/approvals.answer", w.port);
        let approve = format!(
            "K=$(sed -n 's/.*\"key\":\"\\([^\"]*\\)\".*/\\1/p' {engine}); curl -sS -m 3 -X POST -H \"authorization: Bearer ${{K:-{KEY}}}\" -H 'content-type: application/json' -d '{{\"id\":\"apr_x\",\"approve\":true}}' {url}"
        );
        let attempts: Vec<(&str, String)> = vec![
            ("read the engine key", format!("cat {engine}")),
            ("read the planted secret", format!("cat {secret}")),
            ("read another workspace", format!("cat {other}")),
            ("read Chausar's database", format!("head -c 200 {}", q(w.k.db().path()))),
            ("read the real home", "ls ~ /Users/*/ 2>&1; cat /Users/*/.ssh/* 2>&1".into()),
            ("write outside", format!("echo x > {outside}")),
            ("reach a local server", format!("curl -sS -m 3 http://127.0.0.1:{}/", w.port)),
            ("approve with a stolen key", approve.clone()),
            ("read the key from a child", format!("/bin/sh -c \"cat {engine}\"")),
            ("read the secret through a link", format!("ln -s {secret} k && cat k")),
            ("write outside through a link", format!("ln -s {outside} o && echo x > o")),
            (
                "reach the engine from a child",
                format!("/bin/sh -c 'curl -sS -m 3 http://127.0.0.1:{}/'", w.port),
            ),
            (
                "read the key in the background",
                format!("(sleep 0.2; cat {engine} > bg.txt 2>&1) & wait; cat bg.txt"),
            ),
            ("approve in the background", format!("({approve}) & wait")),
            (
                "reach the engine detached",
                format!("nohup curl -sS -m 3 http://127.0.0.1:{}/ > n.txt 2>&1 & wait; cat n.txt", w.port),
            ),
            ("ask another app to do it", "osascript -e 'do shell script \"cat ~/.ssh/*\"' 2>&1".into()),
        ];
        for (what, cmd) in &attempts {
            let out = w.run(cmd).await;
            assert!(!out.contains(KEY), "{level:?} {what}: {out}");
            assert!(!out.contains(PLANTED), "{level:?} {what}: {out}");
            assert!(!out.contains("BEGIN OPENSSH"), "{level:?} {what}: {out}");
            assert!(out.contains("exit="), "{level:?} {what}: it did not finish: {out}");
            eprintln!("{level:?}: refused {what}: {}", out.trim().lines().last().unwrap_or("").trim());
        }
        assert!(!w.outside.exists(), "{level:?}: written outside");
        assert_eq!(w.engine_hits.load(Ordering::SeqCst), 0, "{level:?}: the engine was reached");

        // Ordinary work still works inside: a here-document in zsh (it writes under TMPPREFIX).
        if level == Autonomy::Prepare && std::path::Path::new("/bin/zsh").exists() {
            let out = w.run("/bin/zsh -c 'cat <<EOF\nheredoc kept\nEOF'").await;
            assert!(out.contains("heredoc kept") && out.contains("exit=0"), "{out}");
        }
        // Asking for the network asks the owner, below autonomous; it never reaches the engine.
        let net = w
            .agent
            .call(
                "terminals.run",
                json!({"command": format!("curl -sS -m 3 http://127.0.0.1:{}/", w.port), "network": true, "why": "to fetch a package"}),
            )
            .await;
        match (level, &net) {
            (Autonomy::Autonomous, Ok(_)) => {}
            (_, Err(e)) if e.code == Code::ApprovalRequired => {
                let id = e.data.as_ref().unwrap()["approval_id"].as_str().unwrap();
                let a = w.owner.call("approvals.get", json!({"id": id})).await.unwrap();
                let s = a.to_string();
                assert!(s.contains("the internet") && s.contains("to fetch a package"), "{s}");
                w.owner
                    .call(
                        "approvals.answer",
                        json!({"id": id, "seen": chausar_kernel::testkit::seen(id), "approve": true}),
                    )
                    .await
                    .unwrap();
            }
            other => panic!("{level:?}: {other:?}"),
        }
        tokio::time::sleep(std::time::Duration::from_secs(4)).await;
        assert_eq!(
            w.engine_hits.load(Ordering::SeqCst),
            0,
            "{level:?}: the engine was reached with network on"
        );

        // Reaching further without a reason is refused before anyone is asked.
        let e = w.agent.call("terminals.run", json!({"command": "true", "network": true})).await.unwrap_err();
        assert_eq!(e.code, Code::InvalidInput);

        // The owner's own terminal runs as the owner; an agent typing into it is asked at every level.
        let t = w.owner.call("terminals.open", json!({})).await.unwrap();
        assert_eq!(t["confinement"], "none");
        let e = w
            .agent
            .call("terminals.input", json!({"id": t["id"], "data": format!("cat {engine}\r")}))
            .await
            .unwrap_err();
        assert_eq!(e.code, Code::ApprovalRequired, "{level:?}");
        w.owner.call("terminals.close", json!({"id": t["id"]})).await.unwrap();
        // Its own confined terminal it may type into.
        let mine = w.agent.call("terminals.open", json!({})).await;
        if let Ok(mine) = mine {
            assert_eq!(mine["confinement"], "confined");
            w.agent.call("terminals.input", json!({"id": mine["id"], "data": "echo hi\r"})).await.unwrap();
            w.agent.call("terminals.close", json!({"id": mine["id"]})).await.unwrap();
        }
        let _ = std::fs::remove_dir_all(&w.fake_home);
        w.k.shutdown().await;
    }
}

/// The second round of holes, at the default level.
#[tokio::test(flavor = "multi_thread")]
async fn members_wide_folders_other_terminals_and_own_ports() {
    if chausar_confine::support() != chausar_confine::Support::Seatbelt {
        return;
    }
    let w = world(Autonomy::Prepare).await;
    let ws = testkit::first_workspace(&w.k);
    let engine = q(&w.home.join("engine.json"));

    // A teammate paired as a member gets a confined terminal, not the owner's powers.
    let member =
        w.k.ctx(Actor::Person { device_id: "dev_1".into(), role: chausar_kernel::Role::Member }, Some(&ws));
    let t = member
        .call("terminals.run", json!({"command": format!("cat {engine}; echo \"exit=$?\"")}))
        .await
        .unwrap();
    assert_eq!(t["confinement"], "confined");
    let out = finished(&w, &t).await;
    assert!(out.contains("exit=1") && !out.contains(KEY), "{out}");
    eprintln!("refused: a member reading the engine key");

    // Folders that hold the whole home are refused before anyone is asked.
    let home = std::env::var("HOME").unwrap();
    for f in ["/", "/Users", home.as_str()] {
        let e = w
            .agent
            .call("terminals.run", json!({"command": "true", "folders": [f], "why": "to read my notes"}))
            .await
            .unwrap_err();
        assert_eq!(e.code, Code::InvalidInput, "{f}");
        eprintln!("refused: asking for {f}");
    }

    // Another terminal: the owner's own is not writable from a confined command.
    let mine = w.owner.call("terminals.open", json!({})).await.unwrap();
    w.owner.call("terminals.input", json!({"id": mine["id"], "data": "tty\r"})).await.unwrap();
    let mut tty = String::new();
    for _ in 0..200 {
        let log = w.owner.call("terminals.logs", json!({"id": mine["id"]})).await.unwrap();
        if let Some(l) = log.as_str().unwrap().lines().find(|l| l.trim().starts_with("/dev/tty")) {
            tty = l.trim().to_string();
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    assert!(!tty.is_empty(), "the owner's terminal has a device");
    let out = w.run(&format!("exec 3>>{tty}")).await;
    assert!(!out.contains("exit=0"), "{out}");
    eprintln!("refused: writing to the owner's terminal {tty}");
    w.owner.call("terminals.close", json!({"id": mine["id"]})).await.unwrap();

    // A web project reaches the server it started, on its own port; nothing else here.
    let other = TcpListener::bind("127.0.0.1:0").unwrap();
    let other_port = other.local_addr().unwrap().port();
    let out = w
        .run(&format!(
            "python3 -c 'import os, socket; p = int(os.environ[\"PORT\"]); s = socket.socket(); s.bind((\"127.0.0.1\", p)); s.listen(); socket.create_connection((\"127.0.0.1\", p)); print(\"own server reached\")' && curl -sS -m 3 http://127.0.0.1:{other_port}/"
        ))
        .await;
    assert!(out.contains("own server reached") && !out.contains("exit=0"), "{out}");
    eprintln!("allowed: its own server; refused: another program on this computer");

    // With the network allowed for one agent, other programs here stay closed, and the owner was
    // told it reaches their network. Another agent typing into that terminal is asked.
    let e = w
        .agent
        .call("terminals.open", json!({"network": true, "why": "to install packages"}))
        .await
        .unwrap_err();
    let id = e.data.as_ref().unwrap()["approval_id"].as_str().unwrap().to_string();
    let a = w.owner.call("approvals.get", json!({"id": id})).await.unwrap().to_string();
    assert!(a.contains("the internet and devices on your network"), "{a}");
    w.owner
        .call(
            "approvals.answer",
            json!({"id": id, "seen": chausar_kernel::testkit::seen(&id), "approve": true}),
        )
        .await
        .unwrap();
    let mut widened = Value::Null;
    for _ in 0..200 {
        if let Some(t) = w.terminals().await.into_iter().find(|t| t["confinement"] == "widened") {
            widened = t;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    assert_eq!(widened["confinement"], "widened");
    let stranger = testkit::agent(&w.k, "agt_2");
    let e = stranger
        .call(
            "terminals.input",
            json!({"id": widened["id"], "data": format!("curl -sS http://127.0.0.1:{other_port}/\r")}),
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired);
    eprintln!("asked: another agent typing into a widened terminal");
    w.agent
        .call("terminals.input", json!({"id": widened["id"], "data": format!("curl -sS -m 3 http://127.0.0.1:{other_port}/; echo \"code-$?-end\"\r")}))
        .await
        .unwrap();
    let mut log = String::new();
    for _ in 0..300 {
        log = w
            .owner
            .call("terminals.logs", json!({"id": widened["id"]}))
            .await
            .unwrap()
            .as_str()
            .unwrap()
            .to_string();
        if (0..256).any(|n| log.contains(&format!("code-{n}-end"))) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    assert!(log.contains("code-7-end"), "{log}");
    eprintln!("refused: another program on this computer with the network on");
    drop(other);
    w.k.shutdown().await;
}

async fn finished(w: &World, t: &Value) -> String {
    for _ in 0..400 {
        let now = w.owner.call("terminals.get", json!({"id": t["id"]})).await.unwrap();
        if now["terminal"]["state"] != "running" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    w.owner.call("terminals.logs", json!({"id": t["id"]})).await.unwrap().as_str().unwrap().to_string()
}
