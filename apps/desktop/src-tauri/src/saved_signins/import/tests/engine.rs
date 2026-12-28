//! Opt-in integration with the locally built CLI. All state and credentials
//! belong to a throwaway home. No browser, system picker or accounts are used.
use super::super::*;
use crate::saved_signins::{Listener, Sessions};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct LocalEngine(Child);

impl Drop for LocalEngine {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
#[ignore = "set CHAUSAR_TEST_ENGINE to the absolute path of the built Chausar CLI"]
fn native_import_uses_the_authenticated_engine_and_relocks_on_detach() {
    let binary = PathBuf::from(std::env::var_os("CHAUSAR_TEST_ENGINE").expect("missing test engine"));
    assert!(binary.is_absolute());
    let tmp = file::Fixture::new();
    let home = tmp.0.join("engine");
    let mut child = LocalEngine(
        Command::new(binary)
            .current_dir(&tmp.0)
            .env_clear()
            .env("HOME", &tmp.0)
            .env("TMPDIR", &tmp.0)
            .env("CODEX_HOME", tmp.0.join("codex"))
            .env("CHAUSAR_HOME", &home)
            .env("CHAUSAR_KEY", "file")
            .args(["serve", "--addr", "127.0.0.1:0"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("start fixture engine"),
    );
    let start = Instant::now();
    let listener = loop {
        if let Some(info) = Listener::read(&home) {
            break info;
        }
        assert!(child.0.try_wait().unwrap().is_none(), "engine exited during setup");
        assert!(start.elapsed() < Duration::from_secs(15), "engine startup timed out");
        std::thread::sleep(Duration::from_millis(25));
    };
    assert!(listener.addr.ip().is_loopback());
    assert_eq!(listener.pid, child.0.id());
    let conn = Conn {
        url: listener.url.clone(),
        pid: listener.pid,
        version: listener.version.clone(),
        token: std::fs::read_to_string(home.join("owner.token")).unwrap().trim().to_owned(),
    };
    assert!(listener.matches(&conn));
    let agent = ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(5)))
        .build()
        .new_agent();
    assert!(matches!(
        agent.post(format!("{}/saved-signins", conn.url)).send_empty(),
        Err(ureq::Error::StatusCode(404))
    ));
    let create = |op: &str, input: Value, workspace: Option<&str>| {
        let mut req = agent
            .post(format!("{}/api/op/{op}", conn.url))
            .header("authorization", format!("Bearer {}", conn.token));
        if let Some(ws) = workspace {
            req = req.header("x-chausar-workspace", ws);
        }
        let response = req.send_json(input).expect("create fixture").body_mut().read_json::<Value>().unwrap();
        response["ok"]["id"].as_str().unwrap().to_owned()
    };
    let ws = create("workspaces.create", json!({"name":"Local sample","kind":"business"}), None);
    let profile = create("browser.profile_create", json!({"name":"Fixture"}), Some(&ws));
    let sessions = Sessions::default();
    let session = sessions.current(|| {});
    let post = |body: &[u8]| session.post(&home, &conn, body, || true);
    let body = |name: &str| {
        serde_json::to_vec(&json!({
            "op": format!("browser.saved_signins_{name}"), "workspace": ws, "input": {"profile":profile}
        }))
        .unwrap()
    };
    assert_eq!(post(&body("list")).unwrap()["ok"]["locked"], true);
    assert_eq!(post(&body("unlock")).unwrap()["ok"]["ok"], true);
    let path = tmp.0.join("example.csv");
    std::fs::write(
        &path,
        "url,username,password\nhttps://fixture.test/login,fixture-user,fixture-password\n",
    )
    .unwrap();
    let call = Call::parse(&json!({"op": IMPORT, "workspace":ws, "input":{"profile":profile}})).unwrap();
    let reply = perform(&call, || session.current(), || Ok(Some(path)), post).unwrap();
    assert_eq!(reply, json!({"ok":{"imported":1,"existing":0,"duplicate":0,"invalid":0,"full":0}}));
    let list = post(&body("list")).unwrap();
    assert!(!list.to_string().contains("fixture-password"));
    assert_eq!(list["ok"]["entries"].as_array().unwrap().len(), 1);
    assert_eq!(list["ok"]["entries"][0]["origin"], "https://fixture.test");
    let selection = post(&body("prepare_import")).unwrap();
    let old_ticket = ticket(&selection).unwrap();
    sessions.disconnect();
    assert!(post(&body("list")).is_none());
    let next = sessions.current(|| {});
    let locked = next.post(&home, &conn, &body("list"), || true).unwrap();
    assert_eq!(locked["ok"]["locked"], true);
    assert_eq!(locked["ok"]["entries"], json!([]));
    let submit = |bytes: &[u8]| next.post(&home, &conn, bytes, || true).unwrap();
    assert_eq!(submit(&body("unlock"))["ok"]["ok"], true);
    let stale =
        commit_request(&ws, &profile, old_ticket, "url,username,password\nhttps://new.test,user,fixture\n")
            .unwrap();
    assert!(submit(&stale).get("error").is_some());
    assert_eq!(submit(&body("list"))["ok"]["entries"].as_array().unwrap().len(), 1);
    sessions.disconnect();
}
