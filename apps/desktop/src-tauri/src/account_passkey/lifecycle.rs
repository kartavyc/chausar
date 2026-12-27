//! The window and its pending request are invalidated independently of the
//! worker that runs engine calls. Reopening never revives an earlier ticket.
use crate::engine::Conn;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Opening {
    identity: Arc<()>,
    attempt: Option<Arc<Attempt>>,
}

pub(super) struct WindowLifetime(Mutex<Option<Opening>>);

impl Default for WindowLifetime {
    fn default() -> Self {
        Self(Mutex::new(Some(Opening::default())))
    }
}

#[derive(Clone)]
pub(super) struct WindowTicket {
    lifetime: Arc<WindowLifetime>,
    opening: Arc<()>,
}

#[derive(Clone)]
pub(super) struct AttemptTicket {
    pub(super) window: WindowTicket,
    attempt: Arc<Attempt>,
}

struct Attempt {
    id: String,
    conn: Arc<Conn>,
}

impl WindowLifetime {
    pub(super) fn ticket(self: &Arc<Self>) -> Option<WindowTicket> {
        let opening = self.0.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.identity.clone();
        Some(WindowTicket { lifetime: self.clone(), opening })
    }

    pub(super) fn close_opening(self: &Arc<Self>) -> Option<WindowTicket> {
        let opening = self.0.lock().unwrap_or_else(|e| e.into_inner()).take()?.identity;
        Some(WindowTicket { lifetime: self.clone(), opening })
    }

    pub(super) fn reopen(&self) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Opening::default);
    }
}

impl WindowTicket {
    pub(super) fn matches(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.opening, &other.opening)
    }

    pub(super) fn is_current(&self) -> bool {
        self.with_opening(|_| ()).is_some()
    }

    // Only short local work belongs here. HTTP must never hold this lock.
    fn with_opening<T>(&self, work: impl FnOnce(&mut Opening) -> T) -> Option<T> {
        let mut opening = self.lifetime.0.lock().unwrap_or_else(|e| e.into_inner());
        opening.as_mut().filter(|opening| Arc::ptr_eq(&opening.identity, &self.opening)).map(work)
    }

    pub(super) fn start(&self, id: String, conn: Arc<Conn>) -> Result<AttemptTicket, &'static str> {
        self.with_opening(|opening| {
            if opening.attempt.as_ref().is_some_and(|attempt| Arc::ptr_eq(&attempt.conn, &conn)) {
                return Err("conflict");
            }
            let attempt = Arc::new(Attempt { id, conn });
            opening.attempt = Some(attempt.clone());
            Ok(AttemptTicket { window: self.clone(), attempt })
        })
        .ok_or("expired")?
    }

    pub(super) fn find(&self, id: &str) -> Option<AttemptTicket> {
        self.with_opening(|opening| {
            let attempt = opening.attempt.as_ref().filter(|attempt| attempt.id == id)?.clone();
            Some(AttemptTicket { window: self.clone(), attempt })
        })?
    }

    pub(super) fn cancel(&self, id: &str) -> Option<AttemptTicket> {
        self.with_opening(|opening| {
            let attempt = opening.attempt.take_if(|attempt| attempt.id == id)?;
            Some(AttemptTicket { window: self.clone(), attempt })
        })?
    }
}

impl AttemptTicket {
    pub(super) fn matches(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.attempt, &other.attempt)
    }

    pub(super) fn conn(&self) -> &Arc<Conn> {
        &self.attempt.conn
    }

    fn owns(&self, opening: &Opening) -> bool {
        opening.attempt.as_ref().is_some_and(|attempt| Arc::ptr_eq(attempt, &self.attempt))
    }

    pub(super) fn is_current(&self) -> bool {
        self.while_current(|| ()).is_some()
    }

    pub(super) fn while_current<T>(&self, work: impl FnOnce() -> T) -> Option<T> {
        self.window.with_opening(|opening| self.owns(opening).then(work))?
    }

    pub(super) fn retire(&self) -> bool {
        self.window
            .with_opening(|opening| {
                if !self.owns(opening) {
                    return false;
                }
                opening.attempt = None;
                true
            })
            .unwrap_or(false)
    }
}
