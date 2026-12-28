use super::{Conn, Listener, MAX_REPLY, agent, proof, read_small, reply, request, unavailable};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const HEARTBEAT: Duration = Duration::from_secs(3);
// Use a shorter deadline than the engine and measure it from before the send.
const LIVE_FOR: Duration = Duration::from_secs(12);

#[derive(Default)]
pub(crate) struct Sessions(Mutex<Option<Arc<Session>>>);

impl Sessions {
    pub(super) fn current(&self, on_retire: impl FnOnce() + Send + 'static) -> Arc<Session> {
        let mut active = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(expired) = active.take_if(|session| !session.current()) {
            expired.retire();
        }
        active.get_or_insert_with(|| Arc::new(Session::new(on_retire))).clone()
    }

    pub(crate) fn retire(&self) {
        if let Some(session) = self.take() {
            session.retire();
        }
    }

    fn take(&self) -> Option<Arc<Session>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    pub(crate) fn disconnect(&self) {
        if let Some(session) = self.take() {
            session.retire();
            let keeper = session.keeper.lock().unwrap_or_else(|e| e.into_inner()).take();
            if let Some(keeper) = keeper {
                let _ = keeper.join();
            }
        }
    }
}

impl Drop for Sessions {
    fn drop(&mut self) {
        self.retire();
    }
}

pub(super) struct Session {
    binding: Mutex<Option<Arc<Binding>>>,
    retired: AtomicBool,
    confirmed_until: Mutex<Option<Instant>>,
    keeper: Mutex<Option<thread::JoinHandle<()>>>,
    on_retire: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl Session {
    fn new(on_retire: impl FnOnce() + Send + 'static) -> Self {
        Self {
            binding: Mutex::new(None),
            retired: AtomicBool::new(false),
            confirmed_until: Mutex::new(None),
            keeper: Mutex::new(None),
            on_retire: Mutex::new(Some(Box::new(on_retire))),
        }
    }

    pub(super) fn current(&self) -> bool {
        !self.retired.load(Ordering::Acquire)
            && self.confirmed_until.lock().is_ok_and(|until| until.is_none_or(|t| Instant::now() < t))
    }

    fn confirm(&self, sent: Instant) {
        let mut deadline = self.confirmed_until.lock().unwrap_or_else(|e| e.into_inner());
        *deadline = Some(deadline.unwrap_or(sent).max(sent + LIVE_FOR));
    }

    fn retire(&self) {
        self.retired.store(true, Ordering::Release);
        if let Some(keeper) = self.keeper.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            keeper.thread().unpark();
        }
        let notify = self.on_retire.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(notify) = notify {
            notify();
        }
    }

    pub(super) fn response(&self, result: Option<Value>) -> Value {
        result.filter(|_| self.current()).unwrap_or_else(unavailable)
    }

    pub(super) fn post(
        self: &Arc<Self>,
        home: &Path,
        conn: &Conn,
        body: &[u8],
        admit: impl Fn() -> bool,
    ) -> Option<Value> {
        // Serialize this attachment's submissions. A failure retires the
        // session before a queued call can run, with no retry of the failed call.
        let mut binding = self.binding.lock().ok()?;
        if !self.current() || !admit() {
            return None;
        }
        if binding.is_none() {
            *binding = self.attach(home, conn, &admit);
            if binding.is_none() {
                self.retire();
                return None;
            }
        }
        let binding = binding.as_ref()?;
        let current = || self.current() && admit();
        let result = binding.target.send(Method::Call, Some(&binding.proof), body, &current);
        if let Some((status, reply)) = result
            && !matches!(status, 401 | 403 | 504)
            && current()
            && self.renew(binding)
        {
            return Some(reply);
        }
        self.retire();
        None
    }

    fn attach(self: &Arc<Self>, home: &Path, conn: &Conn, admit: &impl Fn() -> bool) -> Option<Arc<Binding>> {
        let target = Target::new(home, conn)?;
        let sent = Instant::now();
        let (_, response) = target.send(Method::Attach, None, b"", || self.current() && admit())?;
        let token = proof(response.get("ok")?.as_str()?.as_bytes())?.to_owned();
        let binding = Arc::new(Binding { target, proof: token });
        self.confirm(sent);
        let active = Arc::downgrade(self);
        let remote = binding.clone();
        let keeper = thread::Builder::new().name("saved-signins".into()).spawn(move || {
            loop {
                thread::park_timeout(HEARTBEAT);
                let Some(session) = active.upgrade() else { break };
                if !session.current() || !session.renew(&remote) {
                    session.retire();
                    break;
                }
            }
            remote.detach();
        });
        match keeper {
            Ok(keeper) => {
                *self.keeper.lock().unwrap_or_else(|e| e.into_inner()) = Some(keeper);
                if !self.current() {
                    self.retire();
                    return None;
                }
                Some(binding)
            }
            Err(_) => {
                self.retire();
                binding.detach();
                None
            }
        }
    }

    fn renew(&self, binding: &Binding) -> bool {
        let sent = Instant::now();
        let renewed = binding.target.send(Method::Attach, Some(&binding.proof), b"", || self.current());
        if !renewed.is_some_and(|(_, reply)| reply["ok"] == true) || !self.current() {
            return false;
        }
        self.confirm(sent);
        true
    }
}

struct Binding {
    target: Target,
    proof: String,
}

impl Binding {
    fn detach(&self) {
        let _ = self.target.send(Method::Detach, Some(&self.proof), b"", || true);
    }
}

#[derive(Clone, Copy)]
pub(super) enum Method {
    Attach,
    Call,
    Detach,
}

struct Target {
    home: PathBuf,
    listener: Listener,
    endpoint: String,
    owner: String,
    direct: String,
}

impl Target {
    fn new(home: &Path, conn: &Conn) -> Option<Self> {
        let listener = Listener::read(home)?;
        let endpoint = listener.endpoint(conn)?;
        let direct = read_small(home, "saved-signins.token", 64)?;
        let direct = proof(&direct)?.to_owned();
        Some(Self { home: home.into(), listener, endpoint, owner: conn.token.clone(), direct })
    }

    fn same_listener(&self) -> bool {
        Listener::read(&self.home).as_ref() == Some(&self.listener)
    }

    fn send(
        &self,
        method: Method,
        session: Option<&str>,
        body: &[u8],
        admit: impl FnOnce() -> bool,
    ) -> Option<(u16, Value)> {
        let agent = agent();
        let request = request(&agent, method, &self.endpoint, &self.owner, &self.direct, session);
        if !self.same_listener() || !admit() {
            return None;
        }
        let mut response = request.send(body).ok()?;
        let status = response.status();
        if status.is_redirection() {
            return None;
        }
        let body = response.body_mut().with_config().limit(MAX_REPLY).read_json().ok()?;
        if !self.same_listener() {
            return None;
        }
        reply(status.as_u16(), body).map(|value| (status.as_u16(), value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_expired_lease_drops_a_result_and_rotates_the_native_session() {
        let sessions = Sessions::default();
        let first = sessions.current(|| {});
        first.confirm(Instant::now() - LIVE_FOR);
        assert_eq!(first.response(Some(json!({"ok": "synthetic"}))), unavailable());
        let next = sessions.current(|| {});
        assert!(!Arc::ptr_eq(&first, &next));
        assert!(first.retired.load(Ordering::Acquire));
        assert!(next.current());
    }

    #[test]
    fn retirement_notifies_once_and_discards_in_flight_metadata() {
        let sessions = Sessions::default();
        let (notice, notices) = std::sync::mpsc::channel();
        let session = sessions.current(move || notice.send(()).unwrap());
        // The keeper and connection supervisor can both retire the attachment.
        session.retire();
        sessions.retire();
        assert_eq!(notices.try_recv(), Ok(()));
        assert!(notices.try_recv().is_err());
        assert_eq!(session.response(Some(json!({"ok": "synthetic"}))), unavailable());
    }
}
