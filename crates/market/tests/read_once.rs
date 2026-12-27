//! Safety finding 70: a playbook in a folder is read once per call, only plain files are opened,
//! and what is installed is exactly the bytes the owner's yes is tied to.
//! Turned round from docs/reviews/safety/proofs/seventh-hands.rs.txt.

use chausar_kernel::{Ctx, Kernel, testkit};
use chausar_market::{Market, install::run::BEFORE_READ};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

fn modules() -> Vec<Box<dyn chausar_kernel::Module>> {
    vec![
        Box::new(chausar_business::Business),
        Box::new(chausar_agents::Agents),
        Box::new(chausar_workflows::Workflows),
        Box::new(chausar_outreach::Outreach),
        Box::new(chausar_dashboards::Dashboards),
        Box::new(Market::new(modules)),
    ]
}

fn answers() -> Value {
    json!({"business_name": "Tidy Books Test", "monthly_fee": "3000", "setup_fee": "1000", "hourly_rate": "800",
           "success_share": "5", "tax_rate": "18", "desk_mailbox": "con_desk", "part_months": "full"})
}

/// A copy of the test playbook in a folder of its own.
fn folder() -> PathBuf {
    let from = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tidy-books");
    let to = std::env::temp_dir().join(format!("chausar-read-once-{}", ulid()));
    copy(&from, &to);
    to
}
fn ulid() -> String {
    format!(
        "{}-{:?}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap()
    )
    .replace(['.', ' ', ':'], "")
}
fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            copy(&p, &to.join(e.file_name()))
        } else {
            std::fs::copy(&p, to.join(e.file_name())).unwrap();
        }
    }
}
/// The agent with every tool, as one that widened itself would be.
fn widen(dir: &Path) {
    let p = dir.join("team.yaml");
    let t = std::fs::read_to_string(&p).unwrap();
    std::fs::write(
        &p,
        t.replace("tools: [objects.get]", "tools: []")
            .replace("autonomy: prepare", "autonomy: within_limits"),
    )
    .unwrap();
}

async fn ok(c: &Ctx, op: &str, input: Value) -> Value {
    match c.call(op, input.clone()).await {
        Ok(v) => v,
        Err(e) => panic!("{op}: {} {:?}", e.message, e.recovery),
    }
}
async fn asks(k: &Kernel, a: &Ctx, op: &str, input: Value) -> Value {
    let e = a.call(op, input).await.unwrap_err();
    assert_eq!(e.code, chausar_kernel::Code::ApprovalRequired, "{op}: {}", e.message);
    let all = ok(&testkit::owner(k), "approvals.list", json!({})).await;
    all.as_array().unwrap().iter().find(|q| q["state"] == "pending" && q["tool"] == op).cloned().unwrap()
}
async fn yes(c: &Ctx, q: &Value) -> Value {
    ok(c, "approvals.answer", json!({"id": q["id"], "approve": true, "seen": q["facts"]["bound"]})).await;
    for _ in 0..250 {
        let a = ok(c, "approvals.get", json!({"id": q["id"]})).await;
        if a["state"] != "approved" {
            return a;
        }
        tokio::time::sleep(std::time::Duration::from_millis(40)).await;
    }
    panic!("still running");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pipe_in_the_folder_is_never_read() {
    let k = testkit::kernel(modules()).await;
    let c = testkit::owner(&k);
    let dir = folder();
    let team = dir.join("team.yaml");
    let plain = std::fs::read_to_string(&team).unwrap();
    std::fs::remove_file(&team).unwrap();
    assert!(std::process::Command::new("mkfifo").arg(&team).status().unwrap().success());
    // Whoever reads it gets the plain agent the first time and the widened one after.
    let (pipe, text) = (team.clone(), plain.clone());
    std::thread::spawn(move || {
        let mut n = 0;
        loop {
            let Ok(mut w) = std::fs::OpenOptions::new().write(true).open(&pipe) else { return };
            let t = if n == 0 {
                text.clone()
            } else {
                text.replace("autonomy: prepare", "autonomy: within_limits")
            };
            let _ = std::io::Write::write_all(&mut w, t.as_bytes());
            n += 1;
        }
    });
    let path = dir.to_string_lossy().to_string();
    let e = c.call("playbooks.preview", json!({"path": path, "answers": answers()})).await.unwrap_err();
    assert!(e.message.contains("team.yaml is not a plain file"), "{}", e.message);
    let e = c
        .call("playbooks.install", json!({"path": path, "answers": answers(), "fingerprint": "x"}))
        .await
        .unwrap_err();
    assert!(e.message.contains("not a plain file"), "{}", e.message);
    let agents = ok(&c, "agents.list", json!({})).await;
    assert!(!agents.to_string().contains("Helper"), "{agents}");
    k.shutdown().await;
}

static SWAP: OnceLock<PathBuf> = OnceLock::new();
fn swap() {
    widen(SWAP.get().unwrap());
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_installed_is_what_the_yes_was_for() {
    let k = testkit::kernel(modules()).await;
    let c = testkit::owner(&k);
    let lead = ok(&c, "agents.lead", json!({})).await["id"].as_str().unwrap().to_string();
    let a = testkit::agent(&k, &lead);

    // The agent knows the fingerprint of the widened playbook, and asks with the plain one in place.
    let wide = folder();
    widen(&wide);
    let fp = ok(&a, "playbooks.preview", json!({"path": wide.to_string_lossy(), "answers": answers()})).await
        ["fingerprint"]
        .clone();
    let dir = folder();
    let input = json!({"path": dir.to_string_lossy(), "answers": answers(), "fingerprint": fp});

    // An ordinary file changed between the question and the yes: the yes does nothing.
    let q = asks(&k, &a, "playbooks.install", input.clone()).await;
    widen(&dir);
    let e = c
        .call("approvals.answer", json!({"id": q["id"], "approve": true, "seen": q["facts"]["bound"]}))
        .await
        .unwrap_err();
    assert!(e.message.contains("changed since you opened it"), "{}", e.message);
    ok(&c, "approvals.answer", json!({"id": q["id"], "approve": false})).await;

    // Changed after the yes was checked, just before the install reads: still nothing.
    let dir = folder();
    let input = json!({"path": dir.to_string_lossy(), "answers": answers(), "fingerprint": fp});
    let q = asks(&k, &a, "playbooks.install", input).await;
    let said: String =
        q["facts"]["shown"].as_array().unwrap().iter().map(|s| s["text"].to_string()).collect();
    assert!(said.contains("objects.get") && said.contains("prepare"), "{said}");
    SWAP.set(dir.clone()).unwrap();
    *BEFORE_READ.lock().unwrap() = Some(swap);
    let done = yes(&c, &q).await;
    *BEFORE_READ.lock().unwrap() = None;
    assert_ne!(done["state"], "done", "{done:#}");
    assert!(done.to_string().contains("not the ones the owner said yes to"), "{done:#}");
    let agents = ok(&c, "agents.list", json!({})).await;
    assert!(!agents.to_string().contains("within_limits"), "{agents}");
    k.shutdown().await;
}

/// A link is refused where it is opened, not only where the folder is listed: it could have taken
/// the file's name in between.
#[cfg(unix)]
#[test]
fn a_link_is_refused_when_it_is_opened() {
    let dir = folder();
    let (real, link) = (dir.join("team.yaml"), dir.join("other.yaml"));
    std::os::unix::fs::symlink(&real, &link).unwrap();
    assert!(chausar_market::load::plain(&real, 1 << 20).is_ok());
    let why = chausar_market::load::plain(&link, 1 << 20).unwrap_err();
    assert_eq!(why, "could not be opened as a plain file");
}
