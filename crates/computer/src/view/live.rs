//! The host drives capture while its review surface is visible. A viewer
//! can only take the latest screened picture, never cause a capture.
use super::*;
use crate::platform::{App, Computer, Window};
use std::time::{Duration, Instant};

pub(super) const DURATION: i64 = 15_000;
const HEARTBEAT: i64 = 3_000;

#[derive(Clone)]
pub(super) struct Target {
    app: App,
    window: Window,
    generation: u64,
}

impl Target {
    pub(super) fn pin(computer: &dyn Computer, app: &App, id: u32) -> Result<Self> {
        let windows = computer.windows()?;
        let window = windows.iter().find(|w| w.id == id).ok_or_else(changed)?;
        if !window.belongs_to(app)
            || !window.unique_in(&windows)
            || window.title.as_deref().is_none_or(|s| s.trim().is_empty())
        {
            return Err(changed());
        }
        let generation =
            computer.live_view().and_then(|v| v.generation(app, window, false)).ok_or_else(changed)?;
        Ok(Self { app: app.clone(), window: window.clone(), generation })
    }

    pub(super) fn label(&self) -> String {
        format!(
            "{} · {} · #{}",
            self.app.name,
            self.window.title.as_deref().unwrap_or_default(),
            self.window.id
        )
    }

    fn current(&self, computer: &dyn Computer, sharing: bool) -> bool {
        computer.live_view().and_then(|v| v.generation(&self.app, &self.window, sharing))
            == Some(self.generation)
    }

    fn inspect(&self, computer: &dyn Computer, sharing: bool) -> Result<()> {
        let permission = computer.permissions();
        if !self.current(computer, sharing)
            || !permission.screen
            || !permission.control
            || safety::blocked(&self.app).is_some()
            || !computer.apps()?.contains(&self.app)
            || !self.window.unique_in(&computer.windows()?)
        {
            return Err(changed());
        }
        Ok(())
    }

    pub(super) fn picture(
        &self,
        computer: &dyn Computer,
        sharing: bool,
        authorize: impl FnOnce() -> Result<()>,
    ) -> Result<Vec<u8>> {
        self.inspect(computer, sharing)?;
        let bytes = crate::pictures::screened_window(computer, &self.app, &self.window, || {
            // Listing windows and reading the accessibility tree can block.
            // Stop, expiry or revocation during either must prevent capture,
            // even if the native window and the review surface are unchanged.
            authorize()?;
            computer.live_view().ok_or_else(changed)?.capture_window(
                &self.app,
                &self.window,
                self.generation,
                sharing,
            )
        })?;
        self.inspect(computer, sharing)?;
        if bytes.len() > 12 * 1024 * 1024 || !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err(changed());
        }
        Ok(bytes)
    }
}

pub(super) struct Stream {
    id: String,
    preview: String,
    target: Target,
    began: Instant,
    last: (i64, Instant),
    frame: Option<String>,
    delivered: u32,
}

pub(super) fn valid(k: &Kernel, db: &Connection, s: &Session) -> Result<bool> {
    let screen = display(k)?;
    let slot = screen.stream.lock().map_err(|_| changed())?;
    let Some(stream) = slot.as_ref() else { return Ok(false) };
    let (last, tick) = stream.last;
    Ok(stream.id == s.id
        && stream.began.elapsed() < Duration::from_millis(DURATION as u64)
        && tick.elapsed() < Duration::from_millis(HEARTBEAT as u64)
        && k.now() >= last
        && k.now() < last + HEARTBEAT
        && sessions::allowed(db, &s.ws, &safety::key(&stream.target.app))?
        && k.ext::<ops::Native>().is_some_and(|n| stream.target.current(&*n.0, true)))
}

pub(super) fn allow(c: &Ctx, tx: &Tx, s: &Session, target: Target, preview: String) -> Result<()> {
    if !c.k.ext::<ops::Native>().is_some_and(|n| target.current(&*n.0, true)) {
        return Err(changed());
    }
    tx.advance::<ViewMachine>(&s.id, ViewEvent::AllowLive, None)?;
    audit(tx, &s.ws, "live_allowed")?;
    let began = Instant::now();
    *display(&c.k)?.stream.lock().map_err(|_| changed())? = Some(Stream {
        id: s.id.clone(),
        preview,
        target,
        began,
        last: (tx.now, began),
        frame: None,
        delivered: 0,
    });
    Ok(())
}

pub(super) async fn update(c: &Ctx, i: ViewApproval) -> Result<()> {
    let screen = display(&c.k)?;
    let _guard = screen.capture.try_lock().map_err(|_| changed())?;
    expire(&c.k)?;
    let target = c.read(|db| {
        check(c, db, &i.request, ViewState::Live)?;
        let mut slot = screen.stream.lock().map_err(|_| changed())?;
        let stream = slot.as_mut().filter(|v| i.live && v.preview == i.preview).ok_or_else(changed)?;
        // At most one new picture per second. No queue of future captures.
        if stream.last.0 + 1000 > c.k.now() {
            return Err(changed());
        }
        // Never leave a previous picture available while rechecking privacy.
        stream.frame = None;
        Ok(stream.target.clone())
    })?;
    let n = ops::native(c)?;
    // Never hold the writer or the picture slot across native work. A stop
    // that races this frame deletes the session before the second check.
    let guard = c.clone();
    let request = i.request.clone();
    let result = crate::desktop::read(c, move || {
        let bytes = target.picture(&*n.0, true, || {
            guard.read(|db| check(&guard, db, &request, ViewState::Live).map(|_| ()))
        });
        n.0.put_back();
        Ok(base64::engine::general_purpose::STANDARD.encode(bytes?))
    })
    .await;
    let saved = c.write(|tx| {
        if check(c, tx, &i.request, ViewState::Live).is_err() || result.is_err() {
            if current(tx)?.is_some_and(|s| s.id == i.request.id) {
                stop(&c.k, tx, None, "interrupted")?;
            }
            return Ok(false);
        }
        let mut slot = screen.stream.lock().map_err(|_| changed())?;
        let stream = slot.as_mut().ok_or_else(changed)?;
        stream.last = (tx.now, Instant::now());
        stream.frame = result.ok();
        Ok(true)
    })?;
    if saved { Ok(()) } else { Err(changed()) }
}

pub(super) fn collect(screen: &Display, tx: &Tx, s: &Session) -> Result<ViewFrame> {
    let mut slot = screen.stream.lock().map_err(|_| changed())?;
    let stream = slot.as_mut().ok_or_else(changed)?;
    let Some(base64) = stream.frame.take() else {
        return Ok(ViewFrame { base64: String::new() });
    };
    if stream.delivered == 0 {
        audit(tx, &s.ws, "live_started")?;
        screen.starts.fetch_add(1, Ordering::Relaxed);
    }
    stream.delivered += 1;
    Ok(ViewFrame { base64 })
}
