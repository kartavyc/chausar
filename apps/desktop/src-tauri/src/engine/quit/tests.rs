//! Run this test binary as a disposable server. A job in the child reads one
//! batch at a time over a persistent socket, so progress needs no timing guesses.
use super::*;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::AtomicU32;

#[test]
#[ignore = "child of the quit tests only"]
fn fixture_server() {
    if std::env::var_os("CHAUSAR_QUIT_FIXTURE").is_none() {
        return;
    }
    let lock = File::create_new("engine.lock").unwrap();
    lock.try_lock().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let record = json!({
        "pid": std::process::id(), "home": std::env::current_dir().unwrap(),
        "addr": addr, "url": format!("http://{addr}"), "version": "fixture",
        "remote": false, "started_at": 10, "openai_compat": false, "mcp_client": false
    });
    fs::write("owner.token", "fixture").unwrap();
    fs::write("engine.json", record.to_string()).unwrap();
    fs::write("ready", "").unwrap();
    let (mut job, _) = listener.accept().unwrap();
    std::thread::spawn(move || {
        for batch in 1..=255_u8 {
            if job.read_exact(&mut [0]).is_err() || job.write_all(&[batch]).is_err() {
                break;
            }
        }
    });
    for socket in listener.incoming() {
        let mut socket = BufReader::new(socket.unwrap());
        let mut request = String::new();
        while !request.ends_with("\r\n\r\n") {
            assert!(socket.read_line(&mut request).unwrap() > 0);
        }
        let (status, body, exit) = if request.starts_with("GET /health ") {
            ("200 OK", r#"{"ok":true,"version":"fixture"}"#, false)
        } else {
            assert!(request.starts_with("POST /api/shutdown "));
            assert!(request.to_ascii_lowercase().contains("\r\nauthorization: bearer fixture\r\n"));
            socket.read_exact(&mut [0; 2]).unwrap();
            File::options().create(true).append(true).open("requests").unwrap().write_all(b"x").unwrap();
            match fs::read_to_string("mode").as_deref() {
                Ok("deny") => ("403 Forbidden", "private fixture detail", false),
                Ok("busy") => ("200 OK", r#"{"ok":true}"#, false),
                _ => ("200 OK", r#"{"ok":true}"#, true),
            }
        };
        write!(
            socket.get_mut(),
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        if exit {
            fs::remove_file("engine.json").unwrap();
            return;
        }
    }
}

struct Server {
    engine: Engine,
    child: Child,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_dir_all(&self.engine.home);
    }
}

impl Server {
    fn start() -> (Self, TcpStream) {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let home = std::env::temp_dir().canonicalize().unwrap().join(format!(
            "quit-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&home).unwrap();
        let child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "engine::quit::tests::fixture_server", "--ignored"])
            .current_dir(&home)
            .env_clear()
            .env("CHAUSAR_QUIT_FIXTURE", "1")
            .env("CHAUSAR_HOME", &home)
            .env("CODEX_HOME", home.join("codex"))
            .env("HOME", &home)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let engine = Engine { bin: home.join("no-cli"), home, ..Engine::new() };
        let mut server = Self { engine, child };
        let deadline = Instant::now() + Duration::from_secs(10);
        while !server.engine.home.join("ready").exists() {
            assert!(Instant::now() < deadline && server.child.try_wait().unwrap().is_none());
            std::thread::sleep(Duration::from_millis(10));
        }
        let listener = Listener::read(&server.engine.home).unwrap();
        let job = TcpStream::connect(listener.addr).unwrap();
        job.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        server.engine.set_connection(Some(Conn {
            pid: server.child.id(),
            url: listener.url,
            version: listener.version,
            token: "fixture".into(),
        }));
        (server, job)
    }

    fn requests(&self) -> usize {
        fs::read(self.engine.home.join("requests")).unwrap_or_default().len()
    }
}

fn batch(job: &mut TcpStream) -> u8 {
    job.write_all(&[1]).unwrap();
    let mut result = [0];
    job.read_exact(&mut result).unwrap();
    result[0]
}

#[test]
fn cancel_and_keep_preserve_the_same_busy_job() {
    let (server, mut job) = Server::start();
    let e = &server.engine;
    let conn = e.connection().unwrap();
    assert_eq!(batch(&mut job), 1);
    assert!(!e.confirm_quit(false, |_| Answer::Cancel));
    assert!(e.while_connected(&conn, || ()).is_some());
    assert_eq!(batch(&mut job), 2);
    assert!(e.confirm_quit(true, |_| Answer::First));
    assert!(e.connection().is_none());
    assert_eq!(batch(&mut job), 3);
    assert_eq!(server.requests(), 0);
}

#[test]
fn normal_stop_releases_the_home_and_listener_before_exit() {
    let (mut server, mut job) = Server::start();
    let e = &server.engine;
    let addr = job.peer_addr().unwrap();
    assert_eq!(batch(&mut job), 1);
    let mut answers = [Answer::Second].into_iter();
    assert!(e.confirm_quit(false, |_| answers.next().unwrap()));
    assert_eq!(server.requests(), 1);
    assert_eq!(job.read(&mut [0]).unwrap(), 0);
    assert!(server.child.wait().unwrap().success());
    assert!(TcpStream::connect(addr).is_err());
    assert!(e.connection().is_none());
    assert!(e.stopping.load(Ordering::SeqCst));
}

#[test]
fn denied_stop_is_visible_and_cancel_restores_supervision() {
    let (server, mut job) = Server::start();
    let e = &server.engine;
    let conn = e.connection().unwrap();
    fs::write(e.home.join("mode"), "deny").unwrap();
    assert_eq!(batch(&mut job), 1);
    let mut prompts = 0;
    assert!(!e.confirm_quit(true, |prompt| {
        prompts += 1;
        if prompts == 1 {
            return Answer::Second;
        }
        assert!(prompt.title.contains("पुष्टि नहीं हुई"));
        assert!(!prompt.message.contains("fixture"));
        assert_eq!(prompt.second, "फिर कोशिश करें");
        assert_eq!(prompt.cancel, "रद्द करें");
        assert!(e.stopping.load(Ordering::SeqCst));
        Answer::Cancel
    }));
    assert_eq!(prompts, 2);
    assert!(e.while_connected(&conn, || ()).is_some());
    assert!(matches!(e.ensure(), Ok(None)));
    assert_eq!(batch(&mut job), 2);
    assert_eq!(server.requests(), 1);
}

#[test]
fn acknowledgement_without_lock_release_needs_an_explicit_retry() {
    let (server, mut job) = Server::start();
    let e = &server.engine;
    fs::write(e.home.join("mode"), "busy").unwrap();
    let mut prompts = 0;
    assert!(e.choose_quit(
        false,
        |prompt| {
            prompts += 1;
            if prompts == 2 {
                assert_eq!(prompt.title, "Could not confirm the server stopped");
                assert_eq!(prompt.second, "Try again");
                assert_eq!(server.requests(), 1);
                assert_eq!(batch(&mut job), 1);
                fs::remove_file(e.home.join("mode")).unwrap();
            }
            assert!(prompts <= 2);
            Answer::Second
        },
        Duration::from_millis(500)
    ));
    assert_eq!(prompts, 2);
    assert_eq!(server.requests(), 2);
    assert!(e.connection().is_none());
    assert!(matches!(e.ensure(), Ok(None)));
    assert_eq!(job.read(&mut [0]).unwrap(), 0);
    File::options().write(true).open(e.home.join("engine.lock")).unwrap().try_lock().unwrap();
}

#[test]
fn a_changed_launch_login_or_shared_listener_is_never_sent_a_stop() {
    let (server, mut job) = Server::start();
    let e = &server.engine;
    let path = e.home.join("engine.json");
    let original: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    for key in ["remote", "openai_compat", "mcp_client", "started_at", "login", "token"] {
        let mut changed = original.clone();
        if matches!(key, "remote" | "openai_compat" | "mcp_client") {
            changed[key] = json!(true);
        }
        fs::write(&path, changed.to_string()).unwrap();
        let mut prompts = 0;
        assert!(!e.confirm_quit(false, |_| {
            prompts += 1;
            if prompts == 1 {
                match key {
                    "started_at" => {
                        changed[key] = json!(11);
                        fs::write(&path, changed.to_string()).unwrap();
                    }
                    "login" => e.set_connection(e.conn()),
                    "token" => fs::write(e.home.join("owner.token"), "other").unwrap(),
                    _ => {}
                }
                return Answer::Second;
            }
            Answer::Cancel
        }));
        assert_eq!(prompts, 2);
        assert_eq!(server.requests(), 0);
    }
    assert_eq!(batch(&mut job), 1);
}

#[test]
fn retry_never_follows_a_replacement_and_quit_anyway_only_disconnects() {
    let (server, mut job) = Server::start();
    let e = &server.engine;
    fs::write(e.home.join("mode"), "deny").unwrap();
    let mut prompts = 0;
    assert!(e.confirm_quit(false, |prompt| {
        prompts += 1;
        match prompts {
            1 => Answer::Second,
            2 => {
                assert_eq!(server.requests(), 1);
                let path = e.home.join("engine.json");
                let mut changed: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
                changed["started_at"] = json!(99);
                fs::write(&path, changed.to_string()).unwrap();
                Answer::Second
            }
            3 => {
                assert_eq!(prompt.first, "Quit anyway");
                Answer::First
            }
            _ => unreachable!(),
        }
    }));
    assert_eq!(prompts, 3);
    assert_eq!(server.requests(), 1);
    assert!(e.connection().is_none());
    assert_eq!(batch(&mut job), 1);
}

#[path = "workflow.rs"]
mod workflow;
