//! Follow one real timer through both desktop quit decisions. The shell
//! connection is disposable, the workflow lives in a separate CLI process.
use super::*;
use std::path::PathBuf;

#[test]
#[ignore = "set CHAUSAR_TEST_ENGINE to a built CLI for isolated loopback integration"]
fn keeping_work_completes_the_same_job_and_stop_releases_the_real_engine() {
    let bin = PathBuf::from(std::env::var_os("CHAUSAR_TEST_ENGINE").unwrap());
    assert!(bin.is_absolute());
    let home = std::env::temp_dir().canonicalize().unwrap().join(format!("quit-job-{}", std::process::id()));
    fs::create_dir(&home).unwrap();
    let make_engine = || Engine { bin: bin.clone(), home: home.clone(), ui: None, ..Engine::new() };
    let command = || {
        let mut cmd = Command::new(&bin);
        cmd.current_dir(&home)
            .env_clear()
            .env("HOME", &home)
            .env("TMPDIR", &home)
            .env("CHAUSAR_HOME", &home)
            .env("CODEX_HOME", home.join("codex"))
            .env("CHAUSAR_KEY", "file")
            .stdin(Stdio::null());
        cmd
    };
    let child = command().args(["serve", "--addr", "127.0.0.1:0"]).stdout(Stdio::null()).spawn().unwrap();
    let mut server = Server { engine: make_engine(), child };
    let ready = Instant::now() + Duration::from_secs(30);
    let conn = loop {
        if home.join("engine.json").is_file()
            && let Some(conn) = server.engine.read_conn()
        {
            break conn;
        }
        assert!(Instant::now() < ready && server.child.try_wait().unwrap().is_none());
        std::thread::sleep(Duration::from_millis(100));
    };
    assert_eq!(conn.pid, server.child.id());
    server.engine.set_connection(Some(conn));
    let call = |op: &str, args: Value, ws: Option<&str>| {
        let mut cmd = command();
        cmd.args(["call", op, &args.to_string()]);
        if let Some(id) = ws {
            cmd.args(["--workspace", id]);
        }
        let out = cmd.output().unwrap();
        assert!(out.status.success(), "{op}: {}", String::from_utf8_lossy(&out.stderr));
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    let workspace = call("workspaces.list", json!({}), None);
    let ws = Some(workspace[0]["id"].as_str().unwrap());
    let flow = call(
        "workflows.save",
        json!({
            "title":"Print proof",
            "definition":{
                "nodes":[
                    {"id":"start","kind":"trigger","config":{"on":"manual"}},
                    {"id":"dry","kind":"wait","config":{"for":"4s"}},
                    {"id":"finish","kind":"end","config":{"result":"Proof ready"}}
                ],
                "edges":[{"from":"start","to":"dry"},{"from":"dry","to":"finish"}]
            }
        }),
        ws,
    );
    call("workflows.publish", json!({"id":flow["id"]}), ws);
    let run = call("workflows.run", json!({"id":flow["id"],"input":{}}), ws);
    let wait_for = |state: &str| {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let view = call("workflows.run_get", json!({"id":run["id"]}), ws);
            assert_eq!(view["id"], run["id"]);
            if view["state"] == state {
                return;
            }
            assert!(Instant::now() < deadline, "expected {state}, got {}", view["state"]);
            std::thread::sleep(Duration::from_millis(200));
        }
    };
    wait_for("waiting");
    assert!(server.engine.confirm_quit(false, |_| Answer::First));
    assert!(server.engine.connection().is_none());
    wait_for("done");
    let reopened = make_engine();
    let conn = reopened.read_conn().unwrap();
    assert_eq!(conn.pid, server.child.id());
    reopened.set_connection(Some(conn));
    wait_for("done");
    let mut prompts = 0;
    assert!(reopened.confirm_quit(false, |_| {
        prompts += 1;
        assert_eq!(prompts, 1, "a real private shutdown should require no retry");
        Answer::Second
    }));
    assert!(File::options().write(true).open(home.join("engine.lock")).unwrap().try_lock().is_ok());
    assert!(!home.join("engine.json").exists());
}
