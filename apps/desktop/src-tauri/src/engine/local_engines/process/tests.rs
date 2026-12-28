use super::*;

#[test]
fn launch_uses_only_the_bundled_command_and_an_isolated_home() {
    let engine = Engine { ui: None, ..Engine::new() };
    let home = Path::new("fixture");
    let cmd = command(&engine, home);
    assert_eq!(cmd.get_program(), engine.bin.as_os_str());
    assert_eq!(cmd.get_current_dir(), Some(home));
    assert_eq!(cmd.get_args().collect::<Vec<_>>(), ["--home", "fixture", "serve", "--addr", "127.0.0.1:0"]);
    let env: Vec<_> = cmd.get_envs().map(|(k, _)| k.to_string_lossy()).collect();
    assert!(env.iter().all(|name| matches!(
        name.as_ref(),
        "CHAUSAR_HOME"
            | "CHAUSAR_KEY"
            | "HOME"
            | "USERPROFILE"
            | "CODEX_HOME"
            | "PATH"
            | "SystemRoot"
            | "LOCALAPPDATA"
            | "APPDATA"
    )));
    assert!(env.iter().any(|k| k == "CHAUSAR_HOME"));
}

#[test]
fn stale_and_remote_listeners_do_not_receive_an_owner_request() {
    let home = Path::new("fixture");
    let good = json!({"home":home,"pid":13,"version":"demo","addr":"127.0.0.1:49123",
      "url":"http://127.0.0.1:49123","started_at":1,"remote":false,"openai_compat":false,"mcp_client":false});
    let accepts = |record| serde_json::from_value::<Listener>(record).unwrap().matches(home, 13, "demo");
    assert!(accepts(good.clone()));
    for (key, value) in [
        ("pid", json!(14)),
        ("home", json!("other")),
        ("remote", json!(true)),
        ("addr", json!("0.0.0.0:49123")),
        ("version", json!("other")),
        ("url", json!("http://127.0.0.1:49123@elsewhere.invalid")),
        ("openai_compat", json!(true)),
        ("mcp_client", json!(true)),
    ] {
        let mut changed = good.clone();
        changed[key] = value;
        assert!(!accepts(changed));
    }
}

#[cfg(unix)]
#[test]
fn shutdown_reaps_its_own_child_even_if_the_listener_record_disappears() {
    use super::super::{Children, Running};
    use std::io::Read;
    let mut child =
        Owned(Command::new("/bin/sleep").arg("30").env_clear().stdout(Stdio::piped()).spawn().unwrap());
    let mut pipe = child.0.stdout.take().unwrap();
    assert!(child.0.try_wait().unwrap().is_none());
    let children = Children::default();
    let missing = std::env::temp_dir().join(format!("chausar-no-local-record-{}", child.0.id()));
    assert!(!missing.exists());
    let listener = Listener {
        pid: child.0.id(),
        home: missing,
        addr: "127.0.0.1:49123".parse().unwrap(),
        url: "http://127.0.0.1:49123".into(),
        version: "test".into(),
        started_at: 1,
        remote: false,
        openai_compat: false,
        mcp_client: false,
    };
    let process = Process { child, listener, owner: "fixture".into() };
    let mut registry = children.registry.lock().unwrap();
    registry.live.insert(1, Running { run: 2, process, review: None });
    assert!(registry.stop(1, 1).is_err());
    assert!(registry.stop(1, 2).is_err());
    assert!(registry.running(1, 2).is_ok());
    drop(registry);
    let start = Instant::now();
    children.shutdown();
    assert!(children.closing.load(Ordering::Acquire));
    assert!(children.registry.lock().unwrap().live.is_empty());
    assert_eq!(pipe.read(&mut [0]).unwrap(), 0);
    assert!(start.elapsed() < Duration::from_secs(5));
}
