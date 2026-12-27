use super::*;
use std::sync::{
    atomic::AtomicUsize,
    mpsc::{self, Receiver, Sender},
};
use std::time::Duration;

const BEGIN: &str = "account.passkey_begin";
const FINISH: &str = "account.passkey_finish";
const CANCEL: &str = "account.passkey_cancel";
const AUTHORIZATION: &str = "http://localhost:43123/passkey/0123456789abcdef0123456789abcdef/";

#[derive(Clone, Copy, PartialEq)]
enum Point {
    BeginReply,
    FinishAdmission,
    FinishReply,
    Cleanup,
}

struct Pause {
    point: Point,
    entered: Sender<()>,
    resume: Mutex<Receiver<()>>,
}

impl Pause {
    fn at(point: Point) -> (Self, Receiver<()>, Sender<()>) {
        let (entered, wait) = mpsc::channel();
        let (release, resume) = mpsc::channel();
        (Self { point, entered, resume: Mutex::new(resume) }, wait, release)
    }
}

#[derive(Default)]
struct FakeIo {
    calls: Mutex<Vec<(String, String, Value)>>,
    launches: AtomicUsize,
    starts: AtomicUsize,
    pause: Option<Pause>,
    still_waiting: bool,
}

impl FakeIo {
    fn pause_at(&self, point: Point) {
        if let Some(pause) = self.pause.as_ref().filter(|pause| pause.point == point) {
            pause.entered.send(()).unwrap();
            pause.resume.lock().unwrap().recv_timeout(Duration::from_secs(5)).unwrap();
        }
    }
}

impl PasskeyIo for FakeIo {
    fn operation<T: DeserializeOwned>(
        &self,
        conn: &Conn,
        op: &str,
        input: Value,
        admit: impl FnOnce() -> bool,
    ) -> Result<T, &'static str> {
        if op == FINISH {
            self.pause_at(Point::FinishAdmission);
        }
        if !admit() {
            return Err("expired");
        }
        self.calls.lock().unwrap().push((conn.url.clone(), op.into(), input));
        let reply = match op {
            BEGIN => {
                self.pause_at(Point::BeginReply);
                let id = self.starts.fetch_add(1, Ordering::Relaxed) + 1;
                json!({ "attempt": format!("ceremony-{id}"), "authorization": AUTHORIZATION })
            }
            FINISH => {
                self.pause_at(Point::FinishReply);
                if self.still_waiting {
                    json!({ "state": "waiting" })
                } else {
                    json!({ "state": "complete", "mode": "sign_in" })
                }
            }
            CANCEL => {
                self.pause_at(Point::Cleanup);
                json!({ "state": "cancelled" })
            }
            _ => panic!("unexpected operation {op}"),
        };
        Ok(serde_json::from_value(reply).unwrap())
    }

    fn open_browser(&self, url: Url) -> Result<Arc<AtomicBool>, &'static str> {
        assert_eq!(url.as_str(), AUTHORIZATION);
        self.launches.fetch_add(1, Ordering::Relaxed);
        Ok(Arc::new(AtomicBool::new(false)))
    }
}

fn fixture(port: u16) -> Conn {
    Conn {
        url: format!("http://127.0.0.1:{port}"),
        token: "fixture".into(),
        version: "fixture".into(),
        pid: 12,
    }
}

fn intent() -> Intent {
    Intent::SignIn { email: "fictional@example.test".into() }
}

fn register(engine: &Engine, window: &WindowTicket, id: &str) -> AttemptTicket {
    let conn = engine.connection().unwrap();
    engine.while_connected(&conn, || window.start(id.into(), conn.clone())).unwrap().unwrap()
}

fn operations(io: &FakeIo) -> Vec<String> {
    io.calls.lock().unwrap().iter().map(|(_, op, _)| op.clone()).collect()
}

fn assert_only_cleanup(io: &FakeIo, conn: &Conn, id: &str) {
    let calls = io.calls.lock().unwrap();
    let cleanup: Vec<_> = calls.iter().filter(|(_, op, _)| op == CANCEL).collect();
    assert_eq!(cleanup, [&(conn.url.clone(), CANCEL.into(), json!({ "attempt": id }))]);
}

#[test]
fn only_the_exact_loopback_browser_url_can_open() {
    let suffix = "passkey/0123456789abcdef0123456789abcdef/";
    assert!(authorization_url(AUTHORIZATION).is_some());
    for root in [
        "https://localhost:43123",
        "http://localhost",
        "http://127.0.0.1:43123",
        "http://other.localhost:43123",
        "http://user@localhost:43123",
        "http://localhost:0",
        "http://localhost:80",
        "http://LOCALHOST:43123",
    ] {
        assert!(authorization_url(&format!("{root}/{suffix}")).is_none(), "{root}");
    }
    for bad in [
        format!("{AUTHORIZATION}?auth=none"),
        format!("{AUTHORIZATION}#fragment"),
        AUTHORIZATION.trim_end_matches('/').into(),
    ] {
        assert!(authorization_url(&bad).is_none(), "{bad}");
    }
}

#[test]
fn switching_servers_in_the_same_window_while_begin_waits_prevents_browser_launch() {
    let engine = Engine::new();
    let conn = fixture(1234);
    engine.set_connection(Some(conn.clone()));
    let lifetime = Arc::new(WindowLifetime::default());
    let window = lifetime.ticket().unwrap();
    let active = Active { engine: &engine, ticket: register(&engine, &window, "opening") };
    let passkeys = Passkeys::default();
    let (pause, wait, release) = Pause::at(Point::BeginReply);
    let io = FakeIo { pause: Some(pause), ..FakeIo::default() };

    std::thread::scope(|scope| {
        let start = scope.spawn(|| passkeys.start(&active, intent(), &io));
        wait.recv_timeout(Duration::from_secs(5)).unwrap();
        // A switch in the webview invalidates this request before Begin returns a ceremony ID.
        // The native supervisor remains attached to the old local engine.
        let cancelled = window.cancel("opening").unwrap();
        assert!(window.is_current());
        assert!(window.find("opening").is_none());
        release.send(()).unwrap();
        assert!(matches!(start.join().unwrap(), Err("expired")));
        passkeys.cleanup(|open| open.owner.matches(&cancelled), &io);
    });

    assert_eq!(io.launches.load(Ordering::Relaxed), 0);
    assert_eq!(operations(&io), [BEGIN, CANCEL]);
    assert_only_cleanup(&io, &conn, "ceremony-1");
}

#[test]
fn switching_servers_in_the_same_window_before_finish_admission_prevents_http_dispatch() {
    let engine = Engine::new();
    let conn = fixture(1234);
    engine.set_connection(Some(conn.clone()));
    let lifetime = Arc::new(WindowLifetime::default());
    let window = lifetime.ticket().unwrap();
    let active = Active { engine: &engine, ticket: register(&engine, &window, "settling") };
    let passkeys = Passkeys::default();
    let (pause, wait, release) = Pause::at(Point::FinishAdmission);
    let io = FakeIo { pause: Some(pause), ..FakeIo::default() };
    assert!(matches!(passkeys.start(&active, intent(), &io), Ok(ResultState::Started { .. })));

    std::thread::scope(|scope| {
        let finish = scope.spawn(|| passkeys.finish(&active, &io));
        wait.recv_timeout(Duration::from_secs(5)).unwrap();
        let cancelled = window.cancel("settling").unwrap();
        assert!(window.is_current());
        release.send(()).unwrap();
        assert!(matches!(finish.join().unwrap(), Ok(ResultState::Expired)));
        passkeys.cleanup(|open| open.owner.matches(&cancelled), &io);
    });

    assert_eq!(operations(&io), [BEGIN, CANCEL]);
    assert_only_cleanup(&io, &conn, "ceremony-1");
}

#[test]
fn a_finish_already_dispatched_cannot_publish_after_the_window_switches() {
    for still_waiting in [false, true] {
        let engine = Engine::new();
        let conn = fixture(1234);
        engine.set_connection(Some(conn.clone()));
        let lifetime = Arc::new(WindowLifetime::default());
        let window = lifetime.ticket().unwrap();
        let active = Active { engine: &engine, ticket: register(&engine, &window, "settling") };
        let passkeys = Passkeys::default();
        let (pause, wait, release) = Pause::at(Point::FinishReply);
        let io = FakeIo { pause: Some(pause), still_waiting, ..FakeIo::default() };
        assert!(matches!(passkeys.start(&active, intent(), &io), Ok(ResultState::Started { .. })));

        std::thread::scope(|scope| {
            let finish = scope.spawn(|| passkeys.finish(&active, &io));
            wait.recv_timeout(Duration::from_secs(5)).unwrap();
            let cancelled = window.cancel("settling").unwrap();
            release.send(()).unwrap();
            assert!(matches!(finish.join().unwrap(), Ok(ResultState::Expired)));
            passkeys.cleanup(|open| open.owner.matches(&cancelled), &io);
        });
        if still_waiting {
            assert_eq!(operations(&io), [BEGIN, FINISH, CANCEL]);
            assert_only_cleanup(&io, &conn, "ceremony-1");
        } else {
            assert_eq!(operations(&io), [BEGIN, FINISH]);
        }
    }
}

#[test]
fn an_identical_reattach_cannot_revive_work_bound_to_the_old_engine() {
    let engine = Engine::new();
    let conn = fixture(1234);
    engine.set_connection(Some(conn.clone()));
    let lifetime = Arc::new(WindowLifetime::default());
    let window = lifetime.ticket().unwrap();
    let active = Active { engine: &engine, ticket: register(&engine, &window, "settling") };
    let passkeys = Passkeys::default();
    let (pause, wait, release) = Pause::at(Point::FinishAdmission);
    let io = FakeIo { pause: Some(pause), ..FakeIo::default() };
    assert!(matches!(passkeys.start(&active, intent(), &io), Ok(ResultState::Started { .. })));

    std::thread::scope(|scope| {
        let finish = scope.spawn(|| passkeys.finish(&active, &io));
        wait.recv_timeout(Duration::from_secs(5)).unwrap();
        engine.set_connection(None);
        engine.set_connection(Some(conn.clone()));
        release.send(()).unwrap();
        assert!(matches!(finish.join().unwrap(), Ok(ResultState::Expired)));
    });
    assert_eq!(operations(&io), [BEGIN, CANCEL]);
    assert_only_cleanup(&io, &conn, "ceremony-1");
}

#[test]
fn a_window_closed_during_begin_cannot_launch_after_reopening() {
    let engine = Engine::new();
    engine.set_connection(Some(fixture(1234)));
    let lifetime = Arc::new(WindowLifetime::default());
    let old = lifetime.ticket().unwrap();
    let active = Active { engine: &engine, ticket: register(&engine, &old, "opening") };
    let passkeys = Passkeys::default();
    let (pause, wait, release) = Pause::at(Point::BeginReply);
    let io = FakeIo { pause: Some(pause), ..FakeIo::default() };
    std::thread::scope(|scope| {
        let start = scope.spawn(|| passkeys.start(&active, intent(), &io));
        wait.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(lifetime.close_opening().unwrap().matches(&old));
        assert!(lifetime.ticket().is_none());
        lifetime.reopen();
        release.send(()).unwrap();
        assert!(matches!(start.join().unwrap(), Err("expired")));
    });
    assert_eq!(io.launches.load(Ordering::Relaxed), 0);
    assert_eq!(operations(&io), [BEGIN, CANCEL]);
}

#[test]
fn queued_work_and_cleanup_cannot_affect_a_new_window_opening() {
    let engine = Engine::new();
    let conn = fixture(1234);
    engine.set_connection(Some(conn.clone()));
    let lifetime = Arc::new(WindowLifetime::default());
    let window = lifetime.ticket().unwrap();
    let old = Active { engine: &engine, ticket: register(&engine, &window, "old") };
    let passkeys = Passkeys::default();
    let io = FakeIo::default();
    assert!(matches!(passkeys.start(&old, intent(), &io), Ok(ResultState::Started { .. })));
    assert!(window.cancel("different").is_none());
    let other = Arc::new(WindowLifetime::default()).ticket().unwrap();
    assert!(other.find("old").is_none());
    let closed = lifetime.close_opening().unwrap();
    assert!(lifetime.close_opening().is_none());
    lifetime.reopen();
    assert!(matches!(passkeys.start(&old, intent(), &io), Err("expired")));
    assert!(matches!(passkeys.finish(&old, &io), Ok(ResultState::Expired)));

    engine.set_connection(Some(fixture(5678)));
    let new = Active { engine: &engine, ticket: register(&engine, &lifetime.ticket().unwrap(), "new") };
    assert!(matches!(passkeys.start(&new, intent(), &io), Ok(ResultState::Started { .. })));
    passkeys.cleanup(|open| open.owner.window.matches(&closed), &io);
    assert!(matches!(passkeys.finish(&new, &io), Ok(ResultState::Complete { .. })));
    assert_eq!(operations(&io), [BEGIN, CANCEL, BEGIN, FINISH]);
    assert_only_cleanup(&io, &conn, "ceremony-1");
}

#[test]
fn closing_during_old_attempt_cleanup_discards_the_waiting_start() {
    let engine = Engine::new();
    let conn = fixture(1234);
    engine.set_connection(Some(conn.clone()));
    let lifetime = Arc::new(WindowLifetime::default());
    let window = lifetime.ticket().unwrap();
    let old = Active { engine: &engine, ticket: register(&engine, &window, "old") };
    let passkeys = Passkeys::default();
    let (pause, wait, release) = Pause::at(Point::Cleanup);
    let io = FakeIo { pause: Some(pause), ..FakeIo::default() };
    assert!(matches!(passkeys.start(&old, intent(), &io), Ok(ResultState::Started { .. })));
    lifetime.close_opening().unwrap();
    lifetime.reopen();
    let new = Active { engine: &engine, ticket: register(&engine, &lifetime.ticket().unwrap(), "new") };

    std::thread::scope(|scope| {
        let start = scope.spawn(|| passkeys.start(&new, intent(), &io));
        wait.recv_timeout(Duration::from_secs(5)).unwrap();
        lifetime.close_opening().unwrap();
        release.send(()).unwrap();
        assert!(matches!(start.join().unwrap(), Err("expired")));
    });
    assert_eq!(operations(&io), [BEGIN, CANCEL]);
    assert_only_cleanup(&io, &conn, "ceremony-1");
}
