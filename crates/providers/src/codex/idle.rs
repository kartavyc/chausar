//! One deadline per app server. A short call between timer ticks must buy the same
//! quiet time as a long turn, including its asynchronous unsubscribe.
use super::{Codex, Server};
use std::ops::Deref;
use std::sync::{Arc, Weak};
use std::time::Duration;
use tokio::sync::{Mutex, watch};
use tokio::time::Instant;

#[derive(Clone, Copy)]
pub(super) struct Activity {
    users: usize,
    since: Instant,
    retire: bool,
}

impl Default for Activity {
    fn default() -> Self {
        Self { users: 0, since: Instant::now(), retire: false }
    }
}

pub(super) struct Lease(Arc<Server>);

impl Deref for Lease {
    type Target = Arc<Server>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.activity.send_modify(|a| {
            a.users -= 1;
            a.since = Instant::now();
        });
    }
}

impl Server {
    // Called only while holding this account's live slot.
    pub(super) fn lease(self: &Arc<Self>) -> Arc<Lease> {
        self.activity.send_modify(|a| a.users += 1);
        Arc::new(Lease(self.clone()))
    }

    // Without confirmation the old settings may still be loaded. Bring the
    // deadline forward, but never interrupt other work or a pending sign-in.
    pub(super) fn retire_when_free(&self) {
        self.activity.send_modify(|a| a.retire = true);
    }

    pub(super) fn sole_caller(&self) -> bool {
        self.activity.borrow().users == 1
    }

    pub(super) fn retiring(&self) -> bool {
        let a = *self.activity.borrow();
        a.retire && a.users == 0 && !self.signing_in()
    }

    pub(super) fn login_ended(&self) {
        self.activity.send_modify(|a| a.since = Instant::now());
    }
}

impl Codex {
    pub(super) fn watch_idle(&self, server: &Arc<Server>) {
        tokio::spawn(end_when_idle(
            Arc::downgrade(&self.live),
            Arc::downgrade(server),
            server.activity.subscribe(),
            self.idle,
        ));
    }
}

async fn end_when_idle(
    live: Weak<Mutex<Option<Arc<Server>>>>,
    server: Weak<Server>,
    mut activity: watch::Receiver<Activity>,
    idle: Duration,
) {
    loop {
        let a = *activity.borrow_and_update();
        if a.users != 0 || server.upgrade().is_some_and(|s| s.signing_in()) {
            if activity.changed().await.is_err() {
                return;
            }
            continue;
        }
        if !a.retire {
            tokio::select! {
                changed = activity.changed() => {
                    if changed.is_err() { return; }
                    continue;
                }
                _ = tokio::time::sleep_until(a.since + idle) => {}
            }
        }
        let Some(live) = live.upgrade() else { return };
        let mut slot = live.lock().await;
        let Some(s) = slot.as_ref().filter(|s| Weak::ptr_eq(&server, &Arc::downgrade(s))) else {
            return;
        };
        if activity.has_changed().unwrap_or(true) || s.signing_in() {
            continue;
        }
        // Keep the slot locked until even a stubborn process has been reaped.
        // A waiting caller must not start a second writer to the same home.
        s.peer.finish(Duration::from_secs(5)).await;
        slot.take();
        return;
    }
}
