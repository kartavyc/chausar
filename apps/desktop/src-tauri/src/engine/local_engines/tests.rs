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
        json!({"action":"restore","id":1,"ticket":"x","dir":"../other"}),
        json!({"action":"restore","id":1}),
        json!({"action":"business","id":1,"run":1,"language":"hi","name":"A","role":"owner"}),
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
        json!({"rows":[{"id":1,"run":null,"occupied":false,"archived":false,"name":"","unavailable":false,"rooms":null,"backup":null,"opened":null}],"limit":LIMIT,"report":null})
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
    let (_, ids) = inventory(&engine).unwrap();
    assert!(registry.snapshot(&root, &ids).rows[1].unavailable);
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
        assert_eq!(Card::add(&root, &inventory(&engine).unwrap().1, "").unwrap(), id);
        registry.start(&engine, &root, id, &children.closing).unwrap();
    }
    let first = &registry.live[&1];
    let run = first.run;
    assert_ne!(first.process.origin(), registry.live[&2].process.origin());
    assert!(fs::read(root.join("1/owner.token")).unwrap() != fs::read(root.join("2/owner.token")).unwrap());
    let first = registry.running(1, run).unwrap();
    let workspace = first.rooms().unwrap().remove(0).id;
    let (pairing, url) = first.invite(&workspace).unwrap();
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
    // Simulate the child finishing independently of the manager. The next
    // list must reap the old generation before offering Start.
    registry.running(1, run).unwrap().process.stop().unwrap();
    let rows = registry
        .apply(&engine, &children.closing, Request::List {}, || Ok(()), |_, _| unreachable!())
        .unwrap()
        .rows;
    assert_eq!(rows[0].run, None);
    assert!(rows[1].run.is_some());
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

fn apply(state: &Children, engine: &Engine, input: serde_json::Value) -> Result<serde_json::Value> {
    let mut registry = state.registry.lock().unwrap();
    let snapshot = registry.apply(
        engine,
        &state.closing,
        serde_json::from_value(input).unwrap(),
        || Ok(()),
        |_, _| panic!("no desktop in fixtures"),
    )?;
    Ok(serde_json::to_value(snapshot).unwrap())
}

#[test]
fn names_reserve_the_original_slot_even_when_missing_or_swapped() {
    let fixture = Fixture::new("reserved");
    let engine = fixture.engine();
    let children = Children::default();
    let (root, ids) = inventory(&engine).unwrap();
    Card::add(&root, &ids, "  North   Shop ").unwrap();
    let (_, ids) = inventory(&engine).unwrap();
    assert_eq!(Card::add(&root, &ids, "north shop"), Err("duplicate"));
    assert_eq!(Card::add(&root, &ids, " bad\nname"), Err("name"));
    fs::rename(root.join("1"), root.join("away")).unwrap();
    let (_, ids) = inventory(&engine).unwrap();
    assert_eq!(ids, [1]);
    assert_eq!(Card::add(&root, &ids, "South Shop"), Ok(2));
    let call = |request| apply(&children, &engine, request);
    for id in [0, 1, 3, LIMIT + 1] {
        for action in ["start", "archive", "unarchive", "check"] {
            assert!(call(json!({"action":action,"id":id})).is_err());
        }
    }
    fs::rename(root.join("2"), root.join("1")).unwrap();
    assert!(call(json!({"action":"start","id":1})).is_err());
    fs::rename(root.join("1"), root.join("2")).unwrap();
    fs::rename(root.join("away"), root.join("1")).unwrap();
    let view = call(json!({"action":"list"})).unwrap();
    assert_eq!(view["rows"][0]["name"], "North Shop");
    assert_eq!(view["rows"][0]["unavailable"], false);
    fs::write(root.join("1/keep"), "original").unwrap();
    assert_eq!(call(json!({"action":"start","id":1})), Err("missing"));
    assert!(!root.join("1/chausar.sqlite").exists());
    assert_eq!(fs::read(root.join("1/keep")).unwrap(), b"original");
}

#[test]
#[ignore = "uses the supplied CLI and two disposable loopback engines"]
fn review_restore_and_reopen_only_the_chosen_server() {
    let fixture = Fixture::new("restore");
    let engine = Engine { bin: std::env::var_os("CHAUSAR_TEST_ENGINE").unwrap().into(), ..fixture.engine() };
    assert!(engine.bin.is_absolute());
    let default = fixture.0.join("chausar.sqlite");
    fs::write(&default, b"keep default").unwrap();
    let children = Children::default();
    let call = |request| apply(&children, &engine, request);
    let one = call(json!({"action":"create","name":"River"})).unwrap()["rows"][0]["run"].clone();
    let two = call(json!({"action":"create","name":"Hill"})).unwrap()["rows"][1]["run"].clone();
    let mut workspaces = Vec::new();
    for (id, run) in [(1, &one), (2, &two)] {
        let create =
            |name: &str| call(json!({"action":"business","name":name,"language":"hi","id":id,"run":run}));
        let view = create("Blue Paper").unwrap();
        let rooms = view["rows"][id - 1]["rooms"].as_array().unwrap();
        let business = rooms.iter().find(|w| w["business"] == true).unwrap();
        assert_eq!(business["name"], "Blue Paper");
        workspaces.push(business["id"].as_str().unwrap().to_owned());
        assert_eq!(create("  BLUE   paper "), Err("duplicate"));
    }
    assert_ne!(workspaces[0], workspaces[1]);
    {
        let mut state = children.registry.lock().unwrap();
        let child = state.live.get_mut(&1).unwrap();
        assert!(child.invite(&workspaces[1]).is_err());
        let (pairing, url) = child.invite(&workspaces[0]).unwrap();
        let code = url.fragment().unwrap().strip_prefix("code=").unwrap();
        let reply = child.process.post("/api/pair/preview", json!({"code":code})).unwrap();
        assert_eq!(reply["rooms"].as_array().unwrap().len(), 1);
        assert_eq!(reply["rooms"][0]["name"], "Blue Paper");
        let join = child
            .process
            .post(
                "/api/pair",
                json!({"code":code,"revision":reply["revision"],"name":"Disposable","platform":"web"}),
            )
            .unwrap();
        let member = join["token"].as_str().unwrap();
        let listener = super::super::listener::Listener::read(&fixture.0.join("desktop-engines/1")).unwrap();
        let visible = || listener.post(member, "/api/op/workspaces.list", json!({}), || true);
        let rooms = visible().unwrap();
        assert_eq!(rooms.as_array().unwrap().len(), 1);
        assert_eq!(rooms[0]["id"], workspaces[0]);
        child.retire(&pairing);
        assert!(visible().is_none());
        let (unused, url) = child.invite(&workspaces[0]).unwrap();
        child.retire(&unused);
        let code = url.fragment().unwrap().strip_prefix("code=").unwrap();
        assert!(child.process.post("/api/pair/preview", json!({"code":code})).is_none());
    }
    let home = fixture.0.join("desktop-engines/1");
    let file = home.join("files/fixture.txt");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, b"first").unwrap();
    let saved = call(json!({"action":"backup","id":1,"run":one})).unwrap();
    let at = saved["rows"][0]["backup"]["at"].as_i64().unwrap();
    assert!(saved["rows"][0]["backup"]["files"].as_u64().unwrap() > 0);
    assert!(saved["rows"][1]["backup"].is_null());
    let copy = home.join(format!("backups/chausar-{at}/data/files/fixture.txt"));
    fs::write(&file, b"second").unwrap();
    call(json!({"action":"business","id":1,"run":one,"language":"en","name":"Later"})).unwrap();
    assert!(call(json!({"action":"check","id":1})).is_err());
    call(json!({"action":"stop","id":1,"run":one})).unwrap();
    let check = || call(json!({"action":"check","id":1})).unwrap()["report"].clone();
    let restore =
        |review: &serde_json::Value| call(json!({"action":"restore","id":1,"ticket":review["ticket"]}));
    let reviewed = check();
    assert_eq!(reviewed["result"], "healthy");
    assert!(reviewed["ticket"].is_string());
    let lock = fs::OpenOptions::new().write(true).open(home.join("engine.lock")).unwrap();
    lock.try_lock().unwrap();
    assert_eq!(restore(&reviewed), Err("folder"));
    assert_eq!(call(json!({"action":"archive","id":1})), Err("folder"));
    lock.unlock().unwrap();
    let reviewed = check();
    let db = home.join("chausar.sqlite");
    let original = fs::read(&db).unwrap();
    fs::rename(&db, home.join("original")).unwrap();
    assert_eq!(call(json!({"action":"start","id":1})), Err("missing"));
    assert!(!db.exists());
    fs::write(&db, b"broken").unwrap();
    assert_eq!(restore(&reviewed), Err("changed"));
    assert_eq!(call(json!({"action":"start","id":1})), Err("damaged"));
    let broken = check();
    assert_eq!(broken["result"], "damaged");
    // The CLI refuses to bypass workspace move guards on an unreadable database.
    assert_eq!(restore(&broken), Err("restore"));
    assert_eq!(fs::read(&db).unwrap(), b"broken");
    fs::rename(home.join("original"), &db).unwrap();
    let manifest = home.join(format!("backups/chausar-{at}/manifest.json"));
    let contents = fs::read(&manifest).unwrap();
    let reviewed = check();
    fs::write(&manifest, b"{}").unwrap();
    assert_eq!(restore(&reviewed), Err("backup"));
    assert!(check()["ticket"].is_null());
    fs::write(&manifest, contents).unwrap();
    let reviewed = check();
    fs::write(&copy, b"tampered").unwrap();
    assert_eq!(restore(&reviewed), Err("restore"));
    assert_eq!(fs::read(&db).unwrap(), original);
    assert_eq!(fs::read(&file).unwrap(), b"second");
    fs::write(&copy, b"first").unwrap();
    assert_eq!(restore(&reviewed), Err("changed"));
    // The page count in the free list is wrong, but the schema and workspace
    // move records are readable. The CLI can carry those guards forward.
    let mut damaged = original;
    damaged[36..40].copy_from_slice(&1_000_000u32.to_be_bytes());
    fs::write(&db, &damaged).unwrap();
    let review = check();
    assert_eq!(review["result"], "damaged");
    restore(&review).unwrap();
    assert_eq!(fs::read(&file).unwrap(), b"first");
    let kept = fs::read_dir(home.join("replaced")).unwrap().next().unwrap().unwrap().path();
    assert_eq!(fs::read(kept.join("files/fixture.txt")).unwrap(), b"second");
    let other = call(json!({"action":"rooms","id":2,"run":two})).unwrap();
    assert_eq!(other["rows"][1]["rooms"][1]["id"], workspaces[1]);
    call(json!({"action":"archive","id":1})).unwrap();
    assert!(call(json!({"action":"start","id":1})).is_err());
    children.shutdown();
    let next = Children::default();
    let call = |request| apply(&next, &engine, request);
    let view = call(json!({"action":"list"})).unwrap();
    assert_eq!(view["rows"][0]["archived"], true);
    assert_eq!(view["rows"][0]["backup"]["at"], at);
    call(json!({"action":"unarchive","id":1})).unwrap();
    let run = call(json!({"action":"start","id":1})).unwrap()["rows"][0]["run"].clone();
    let view = call(json!({"action":"rooms","id":1,"run":run})).unwrap();
    let rooms = view["rows"][0]["rooms"].as_array().unwrap();
    assert_eq!(rooms.len(), 2);
    assert_eq!(rooms[1]["id"], workspaces[0]);
    next.shutdown();
    assert_eq!(fs::read(default).unwrap(), b"keep default");
}

#[test]
fn absent_sidecar_does_not_allocate_a_server_or_change_a_legacy_home() {
    let fixture = Fixture::new("missing-cli");
    let engine = Engine { bin: fixture.0.join("no-program"), ..fixture.engine() };
    let children = Children::default();
    let call = |request| apply(&children, &engine, request);
    assert_eq!(call(json!({"action":"create"})), Err("engine"));
    let (root, ids) = inventory(&engine).unwrap();
    assert!(ids.is_empty() && !root.exists());
    create(&root).unwrap();
    let home = root.join("1");
    create(&home).unwrap();
    fs::write(home.join("chausar.sqlite"), b"original").unwrap();
    fs::write(home.join("owner.token"), b"fixture").unwrap();
    assert_eq!(call(json!({"action":"start","id":1})), Err("engine"));
    assert_eq!(fs::read(home.join("chausar.sqlite")).unwrap(), b"original");
    assert!(!home.join("desktop-id").exists());
    assert!(!root.join("1.json").exists());
}

#[cfg(unix)]
#[test]
fn an_unrelated_link_never_becomes_a_managed_home_or_hides_a_good_one() {
    let fixture = Fixture::new("links");
    let engine = fixture.engine();
    let children = Children::default();
    let (root, ids) = inventory(&engine).unwrap();
    Card::add(&root, &ids, "Hill").unwrap();
    let other = fixture.0.join("unrelated");
    create(&other).unwrap();
    std::os::unix::fs::symlink(&other, root.join("2")).unwrap();
    let call = |request| apply(&children, &engine, request);
    let list = call(json!({"action":"list"})).unwrap();
    assert_eq!(list["rows"][0]["unavailable"], false);
    assert_eq!(list["rows"][1]["unavailable"], true);
    for action in ["start", "archive", "check"] {
        assert_eq!(call(json!({"action":action,"id":2})), Err("folder"));
    }
    assert_eq!(fs::read_dir(other).unwrap().count(), 0);
}
