//! One shared picture per visit. A viewer names its connection-local watch and
//! asks for the picture after the last one it displayed. No per-viewer JPEG queue.
use super::*;
use crate::handoff::changed;
use chausar_kernel::kernel::ClientConnection;
use tokio::time::{Duration, Instant};

const IDLE: Duration = Duration::from_secs(30);
const HEARTBEAT: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(super) struct Stream {
    // Serialize only starting/stopping Chrome. Waiting for a frame never owns this or tab control.
    setup: AsyncMutex<()>,
    viewers: Mutex<HashMap<String, Viewer>>,
    legacy: AtomicUsize,
    reaping: AtomicBool,
    serial: AtomicU64,
    changed: tokio::sync::Notify,
    scroll: Mutex<Option<tokio::task::AbortHandle>>,
}

struct Viewer {
    request: Arc<AsyncMutex<()>>,
    connection: ClientConnection,
    until: Instant,
}

impl LiveTab {
    pub(crate) fn viewer_open(&self, name: &str) -> bool {
        lock(&self.stream.viewers)
            .get(name)
            .is_some_and(|v| v.connection.is_open() && v.until > Instant::now())
    }

    pub(crate) fn check_viewer(&self, c: &Ctx, viewer: Option<&str>) -> Result<()> {
        if let Some(name) = viewer {
            let open = c.client_connection().ok_or_else(changed)?;
            let viewers = lock(&self.stream.viewers);
            if self.protected()
                || !viewers.get(name).is_some_and(|v| v.connection.matches(open) && v.until > Instant::now())
            {
                return Err(changed());
            }
        }
        Ok(())
    }

    // Chromium can omit the last paint of a wheel gesture. Confirm once after
    // the burst, without holding up input or repeatedly capturing a still page.
    pub(crate) fn settle_scroll(self: &Arc<Self>, k: &Kernel) {
        if self.protected() || self.watching.load(Ordering::SeqCst) == 0 {
            return;
        }
        let mut pending = lock(&self.stream.scroll);
        if let Some(old) = pending.take() {
            old.abort();
        }
        let generation = self.control_generation.load(Ordering::SeqCst);
        let document = lock(&self.view_document).id.clone();
        let (k, weak) = (k.clone(), Arc::downgrade(self));
        let task = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(140)).await;
            let Some(t) = weak.upgrade() else { return };
            let current = || {
                !t.protected()
                    && t.watching.load(Ordering::SeqCst) > 0
                    && generation == t.control_generation.load(Ordering::SeqCst)
                    && document == lock(&t.view_document).id
                    && Hub::of(&k).ok().and_then(|h| h.live(&t.id)).is_some_and(|live| Arc::ptr_eq(&live, &t))
            };
            if current()
                && let Some(frame) = t.view_picture().await
                && current()
            {
                t.publish(&k, frame, false);
            }
        });
        *pending = Some(task.abort_handle());
    }

    pub(crate) async fn restart_cast(&self, person: bool) -> Result<bool> {
        let _setup = self.stream.setup.lock().await;
        if self.protected() || self.watching.load(Ordering::SeqCst) == 0 {
            return Ok(false);
        }
        crate::ops::screencast(self, person).await?;
        Ok(true)
    }

    pub(crate) fn has_picture(&self) -> bool {
        lock(&self.view_document).latest.is_some()
    }

    pub(crate) fn reset_view(&self) {
        *lock(&self.view_document) = view::ViewDocument::default();
        self.stream.changed.notify_waiters();
    }

    pub(crate) fn publish(&self, k: &Kernel, frame: Value, initial: bool) {
        let mut doc = lock(&self.view_document);
        if self.protected()
            || self.watching.load(Ordering::SeqCst) == 0
            || frame["document"] != doc.id
            || frame["data"].as_str().is_none_or(str::is_empty)
        {
            return;
        }
        if let Some(at) = frame["at"].as_f64() {
            if at <= doc.last_cast || (at * 1000.).floor() <= doc.since as f64 {
                return;
            }
            doc.last_cast = at;
        }
        let duplicate = doc.latest.as_ref().is_some_and(|(_, old)| {
            old["data"] == frame["data"] && old["width"] == frame["width"] && old["height"] == frame["height"]
        });
        // Older clients still need a first signal and explicit scroll confirmation.
        if self.stream.legacy.load(Ordering::SeqCst) > 0
            && (!duplicate || initial || frame["after_scroll"] == true)
        {
            k.signal(Some(&self.workspace_id), &self.id, "frame", frame.clone());
        }
        if !duplicate {
            let serial = self.stream.serial.fetch_add(1, Ordering::SeqCst) + 1;
            doc.latest = Some((serial, frame));
            self.stream.changed.notify_waiters();
        }
    }

    pub(crate) async fn next_frame(&self, c: &Ctx, viewer: &str, after: u64) -> Result<Value> {
        let _request = {
            let open = c.client_connection().ok_or_else(changed)?;
            let mut viewers = lock(&self.stream.viewers);
            let v = viewers
                .get_mut(viewer)
                .filter(|v| v.connection.matches(open) && v.until > Instant::now())
                .ok_or_else(changed)?;
            let permit = v.request.clone().try_lock_owned().map_err(|_| changed())?;
            v.until = Instant::now() + IDLE;
            permit
        };
        let until = Instant::now() + HEARTBEAT;
        let h = Hub::of(&c.k)?;
        let mut expired = false;
        loop {
            let ready = self.stream.changed.notified();
            self.check_viewer(c, Some(viewer))?;
            if !h.live(&self.id).is_some_and(|t| std::ptr::eq(self, t.as_ref())) {
                return Err(changed());
            }
            {
                let doc = lock(&self.view_document);
                if self.protected() {
                    return Err(changed());
                }
                if let Some((serial, frame)) = &doc.latest
                    && *serial > after
                {
                    return Ok(json!({"watching":true, "serial":serial, "frame":frame}));
                }
                if expired {
                    return Ok(json!({"watching":true, "serial":after}));
                }
            }
            expired = tokio::time::timeout_at(until, ready).await.is_err();
        }
    }

    pub(crate) async fn start_watch(
        self: &Arc<Self>,
        c: &Ctx,
        viewer: Option<&str>,
        person: bool,
    ) -> Result<()> {
        let _setup = self.stream.setup.lock().await;
        let connection = if let Some(name) = viewer {
            let viewers = lock(&self.stream.viewers);
            if name.is_empty() || name.len() > 80 || viewers.len() >= 64 || viewers.contains_key(name) {
                return Err(changed());
            }
            Some((name, c.client_connection().ok_or_else(changed)?.clone()))
        } else {
            None
        };
        if self.protected() {
            return Err(changed());
        }
        let first = self.watching.load(Ordering::SeqCst) == 0;
        if first {
            crate::ops::screencast(self, person).await?;
        }
        if self.protected() || connection.as_ref().is_some_and(|(_, client)| !client.is_open()) {
            if first {
                self.stop_cast().await;
            }
            return Err(changed());
        }
        if let Some((name, connection)) = connection {
            let mut viewers = lock(&self.stream.viewers);
            if !self.stream.reaping.swap(true, Ordering::SeqCst) {
                Self::expire_viewers(Arc::downgrade(self));
            }
            viewers.insert(
                name.to_owned(),
                Viewer { request: Default::default(), connection, until: Instant::now() + IDLE },
            );
        } else {
            self.stream.legacy.fetch_add(1, Ordering::SeqCst);
        }
        self.view_generation.fetch_add(1, Ordering::SeqCst);
        self.watching.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    async fn stop_cast(&self) {
        let _ = self.cdp.call(Some(&self.session), "Page.stopScreencast", json!({})).await;
    }

    async fn removed(&self, count: usize) {
        if count == 0 {
            return;
        }
        self.view_generation.fetch_add(1, Ordering::SeqCst);
        let last = self.watching.fetch_sub(count, Ordering::SeqCst) == count;
        // The last public viewer can leave after the private owner has started typing.
        if last && !self.protected() {
            self.reset_view();
        } else {
            self.stream.changed.notify_waiters();
        }
        if last {
            self.stop_cast().await;
        }
    }

    pub(crate) async fn stop_watch(&self, c: &Ctx, viewer: Option<&str>) -> Result<()> {
        let _setup = self.stream.setup.lock().await;
        if let Some(name) = viewer {
            let open = c.client_connection().ok_or_else(changed)?;
            let mut viewers = lock(&self.stream.viewers);
            let Some(v) = viewers.get(name) else { return Ok(()) };
            if !v.connection.matches(open) {
                return Err(changed());
            }
            viewers.remove(name);
        } else if self.stream.legacy.load(Ordering::SeqCst) > 0 {
            self.stream.legacy.fetch_sub(1, Ordering::SeqCst);
        } else {
            // A legacy leave also invalidates pending site reset reviews.
            self.view_generation.fetch_add(1, Ordering::SeqCst);
            return Ok(());
        }
        self.removed(1).await;
        Ok(())
    }

    fn expire_viewers(weak: Weak<Self>) {
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(2)).await;
                let Some(t) = weak.upgrade() else { return };
                let _setup = t.stream.setup.lock().await;
                let (removed, empty) = {
                    let mut viewers = lock(&t.stream.viewers);
                    let n = viewers.len();
                    viewers.retain(|_, v| v.connection.is_open() && v.until > Instant::now());
                    (n - viewers.len(), viewers.is_empty())
                };
                t.removed(removed).await;
                if empty {
                    t.stream.reaping.store(false, Ordering::SeqCst);
                    return;
                }
            }
        });
    }
}
