use super::*;
use serde_json::json;

struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("chausar-local-{name}-{}", std::process::id()));
        create(&path).unwrap();
        Self(path.canonicalize().unwrap())
    }
    fn engine(&self) -> Engine {
        Engine { home: self.0.clone(), ui: None, ..Engine::new() }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn only_the_current_host_login_can_manage_children() {
    let engine = Engine::new();
    let conn = Conn {
        url: "http://127.0.0.1:43951".into(),
        token: "fixture".into(),
        pid: 7,
        version: "test".into(),
    };
    assert!(owner(&engine, &conn.url, &conn.token).is_err());
    engine.set_connection(Some(conn.clone()));
    assert!(owner(&engine, &conn.url, "member").is_err());
    assert!(owner(&engine, "http://127.0.0.1:43952", &conn.token).is_err());
    let ticket = owner(&engine, &conn.url, &conn.token).unwrap();
    engine.set_connection(Some(conn.clone()));
    assert!(engine.while_connected(&ticket, || ()).is_none());
    let remote = Conn { url: "https://example.invalid".into(), ..conn.clone() };
    engine.set_connection(Some(remote.clone()));
    assert!(owner(&engine, &remote.url, &remote.token).is_err());
    engine.set_connection(Some(conn.clone()));
    engine.disconnect();
    assert!(owner(&engine, &conn.url, &conn.token).is_err());
}

#[test]
fn requests_cannot_choose_a_home_process_or_environment() {
    for bad in [
        json!({"action":"create","home":"../parent"}),
        json!({"action":"start","id":"../1"}),
        json!({"action":"start","id":1,"env":{"CHAUSAR_ALLOW_REMOTE":"true"}}),
        json!({"action":"stop","id":1,"run":1,"pid":42}),
        json!({"action":"open","id":1,"run":1,"url":"https://example.invalid"}),
        json!({"action":"restart","id":1}),
        json!({"action":"delete","id":1}),
    ] {
        assert!(serde_json::from_value::<Request>(bad).is_err());
    }
    assert!(serde_json::from_value::<Request>(json!({"action":"create"})).is_ok());
}

#[test]
fn list_is_read_only_and_restart_cannot_replace_a_conflicting_path() {
    let fixture = Fixture::new("inventory");
    let engine = fixture.engine();
    let (root, ids) = inventory(&engine).unwrap();
    assert!(!root.exists() && ids.is_empty());
    create(&root).unwrap();
    create(&root.join("1")).unwrap();
    create(&root.join("unrelated")).unwrap();
    let (_, ids) = inventory(&engine).unwrap();
    assert_eq!(ids, [1]);
    let mut registry = Registry::default();
    assert_eq!(
        serde_json::to_value(registry.snapshot(&root, &ids)).unwrap(),
        json!({"rows":[{"id":1,"run":null,"occupied":false}],"limit":LIMIT})
    );
    let lock = fs::File::create(root.join("1/engine.lock")).unwrap();
    lock.try_lock().unwrap();
    assert!(registry.snapshot(&root, &ids).rows[0].occupied);
    let closing = AtomicBool::new(false);
    assert!(registry.start(&engine, &root, 1, &closing).is_err());
    // Concurrent test children can briefly inherit an open descriptor during spawn.
    lock.unlock().unwrap();
    drop(lock);
    assert!(!registry.snapshot(&root, &ids).rows[0].occupied);
    for id in [0, 2, LIMIT + 1] {
        assert!(registry.start(&engine, &root, id, &closing).is_err());
    }
    assert!(registry.stop(1, 1).is_err());
    fs::write(root.join("2"), "keep").unwrap();
    assert!(inventory(&engine).is_err());
    assert!(create(&root.join("2")).is_err());
    assert_eq!(fs::read_to_string(root.join("2")).unwrap(), "keep");
}

#[test]
#[ignore = "set CHAUSAR_TEST_ENGINE to a built CLI for isolated loopback integration"]
fn two_children_restart_without_losing_data_and_quit_reaps_both() {
    let fixture = Fixture::new("real");
    let bin = PathBuf::from(std::env::var_os("CHAUSAR_TEST_ENGINE").unwrap());
    assert!(bin.is_absolute());
    let engine = Engine { bin, ..fixture.engine() };
    let children = Children::default();
    let (root, _) = inventory(&engine).unwrap();
    create(&root).unwrap();
    let mut registry = children.registry.lock().unwrap();
    for id in [1, 2] {
        create(&root.join(id.to_string())).unwrap();
        registry.start(&engine, &root, id, &children.closing).unwrap();
    }
    let first = &registry.live[&1];
    let run = first.run;
    assert_ne!(first.process.origin(), registry.live[&2].process.origin());
    assert!(fs::read(root.join("1/owner.token")).unwrap() != fs::read(root.join("2/owner.token")).unwrap());
    let first = registry.running(1, run).unwrap();
    let (pairing, url) = first.invite().unwrap();
    let code = url.fragment().unwrap().strip_prefix("code=").unwrap();
    let review = first.process.post("/api/pair/preview", json!({"code":code})).unwrap();
    assert_eq!(review["role"], "member");
    assert_eq!(review["rooms"].as_array().unwrap().len(), 1);
    let joined = first
        .process
        .post(
            "/api/pair",
            json!({"code":code,"revision":review["revision"],"name":"Fixture","platform":"web"}),
        )
        .unwrap();
    let device = joined["device_id"].as_str().unwrap();
    first.retire(&pairing);
    let devices = first.process.post("/api/op/devices.list", json!({})).unwrap();
    assert!(devices.as_array().unwrap().iter().any(|d| d["id"] == device && d["revoked_at"].is_number()));
    let made = first
        .process
        .post("/api/op/workspaces.create", json!({"name":"Only here","kind":"business"}))
        .unwrap();
    let id = made["id"].as_str().unwrap();
    let other =
        registry.live.get_mut(&2).unwrap().process.post("/api/op/workspaces.list", json!({})).unwrap();
    assert!(!other.as_array().unwrap().iter().any(|w| w["id"] == id));
    registry.stop(1, run).unwrap();
    registry.start(&engine, &root, 1, &children.closing).unwrap();
    assert!(registry.stop(1, run).is_err());
    let restored =
        registry.live.get_mut(&1).unwrap().process.post("/api/op/workspaces.list", json!({})).unwrap();
    assert!(restored.as_array().unwrap().iter().any(|w| w["id"] == id));
    drop(registry);
    children.shutdown();
    assert!(children.registry.lock().unwrap().live.is_empty());
    assert_eq!(inventory(&engine).unwrap().1, [1, 2]);
    for id in [1, 2] {
        let home = root.join(id.to_string());
        let lock = fs::OpenOptions::new().write(true).open(home.join("engine.lock")).unwrap();
        lock.try_lock().unwrap();
        assert!(home.join("owner.token").is_file());
    }
}
