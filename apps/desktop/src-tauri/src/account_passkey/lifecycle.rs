//! Each native window opening has a ticket. Closing invalidates it independently
//! of the worker that serializes engine calls and owns the pending attempt.
use std::sync::{Arc, Mutex};

pub(super) struct WindowLifetime(Mutex<Option<Arc<()>>>);

impl Default for WindowLifetime {
    fn default() -> Self {
        Self(Mutex::new(Some(Arc::new(()))))
    }
}

#[derive(Clone)]
pub(super) struct WindowTicket {
    lifetime: Arc<WindowLifetime>,
    opening: Arc<()>,
}

impl WindowLifetime {
    pub(super) fn ticket(self: &Arc<Self>) -> Option<WindowTicket> {
        let opening = self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
        Some(WindowTicket { lifetime: self.clone(), opening })
    }

    pub(super) fn close(self: &Arc<Self>) -> Option<WindowTicket> {
        let opening = self.0.lock().unwrap_or_else(|e| e.into_inner()).take()?;
        Some(WindowTicket { lifetime: self.clone(), opening })
    }

    pub(super) fn reopen(&self) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(|| Arc::new(()));
    }
}

impl WindowTicket {
    pub(super) fn matches(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.opening, &other.opening)
    }

    pub(super) fn is_current(&self) -> bool {
        self.while_current(|| ()).is_some()
    }

    // Use only for short local work. The window event never waits for engine HTTP.
    pub(super) fn while_current<T>(&self, f: impl FnOnce() -> T) -> Option<T> {
        let opening = self.lifetime.0.lock().unwrap_or_else(|e| e.into_inner());
        opening.as_ref().filter(|opening| Arc::ptr_eq(opening, &self.opening)).map(|_| f())
    }
}

pub(super) struct AttemptSlot<A>(Mutex<Option<(WindowTicket, A)>>);

impl<A> Default for AttemptSlot<A> {
    fn default() -> Self {
        Self(Mutex::new(None))
    }
}

impl<A> AttemptSlot<A> {
    pub(super) fn run<T>(
        &self,
        window: &WindowTicket,
        cancel: impl FnOnce(A),
        work: impl FnOnce(&mut Option<(WindowTicket, A)>) -> T,
    ) -> Option<T> {
        let mut current = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if !window.is_current() {
            return None;
        }
        // A new request may reach the worker before cleanup for a closed window.
        if current.as_ref().is_some_and(|(owner, _)| !owner.is_current())
            && let Some((_, attempt)) = current.take()
        {
            cancel(attempt);
        }
        window.is_current().then(|| work(&mut current))
    }

    pub(super) fn cleanup(&self, closed: &WindowTicket, cancel: impl FnOnce(A)) {
        let mut current = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if current.as_ref().is_some_and(|(owner, _)| owner.matches(closed))
            && let Some((_, attempt)) = current.take()
        {
            cancel(attempt);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_discards_work_queued_before_a_same_window_reopen() {
        let lifetime = Arc::new(WindowLifetime::default());
        let start = lifetime.ticket().unwrap();
        let finish = lifetime.ticket().unwrap();
        let slot = AttemptSlot::<()>::default();
        slot.run(&finish, |_| panic!("cancelled"), |current| *current = Some((finish.clone(), ())));
        assert!(lifetime.close().unwrap().matches(&start));
        assert!(lifetime.ticket().is_none());
        lifetime.reopen();

        for queued in [&start, &finish] {
            assert_eq!(slot.run(queued, |_| panic!("cancelled"), |_| panic!("ran")), None::<()>);
        }
    }

    #[test]
    fn deferred_cleanup_cancels_the_closed_attempt_once() {
        let lifetime = Arc::new(WindowLifetime::default());
        let old = lifetime.ticket().unwrap();
        let slot = AttemptSlot::default();
        slot.run(&old, |_| panic!("cancelled"), |current| *current = Some((old.clone(), "old")));
        let closed = lifetime.close().unwrap();
        assert!(lifetime.close().is_none());
        lifetime.reopen();

        let mut cancelled = Vec::new();
        slot.cleanup(&closed, |attempt| cancelled.push(attempt));
        slot.cleanup(&closed, |attempt| cancelled.push(attempt));
        assert_eq!(cancelled, ["old"]);
    }

    #[test]
    fn a_close_during_begin_prevents_the_browser_launch() {
        let lifetime = Arc::new(WindowLifetime::default());
        let window = lifetime.ticket().unwrap();
        let slot = AttemptSlot::<()>::default();
        let result = slot.run(
            &window,
            |_| panic!("cancelled"),
            |_| {
                // Simulate a close while the worker is waiting for the begin reply.
                lifetime.close().unwrap();
                window.while_current(|| panic!("opened browser"))
            },
        );
        assert_eq!(result, Some(None::<()>));
    }

    #[test]
    fn new_opening_cancels_the_old_attempt_before_work_and_survives_delayed_cleanup() {
        let lifetime = Arc::new(WindowLifetime::default());
        let old = lifetime.ticket().unwrap();
        let slot = AttemptSlot::default();
        slot.run(&old, |_| panic!("cancelled"), |current| *current = Some((old.clone(), "old")));
        let closed = lifetime.close().unwrap();
        lifetime.reopen();
        let new = lifetime.ticket().unwrap();
        let cancelled = std::cell::Cell::new(false);
        slot.run(
            &new,
            |attempt| {
                assert_eq!(attempt, "old");
                cancelled.set(true);
            },
            |current| {
                assert!(cancelled.get());
                *current = Some((new.clone(), "new"));
            },
        );

        slot.cleanup(&closed, |_| panic!("cancelled the new attempt"));
        let current = slot.run(
            &new,
            |_| panic!("cancelled"),
            |current| current.as_ref().map(|(owner, attempt)| (owner.matches(&new), *attempt)),
        );
        assert_eq!(current, Some(Some((true, "new"))));
    }

    #[test]
    fn close_during_old_attempt_cleanup_discards_the_waiting_request() {
        let old = Arc::new(WindowLifetime::default());
        let new = Arc::new(WindowLifetime::default());
        let ticket = old.ticket().unwrap();
        let slot = AttemptSlot::default();
        slot.run(&ticket, |_| panic!("cancelled"), |current| *current = Some((ticket.clone(), 1)));
        old.close().unwrap();

        let result = slot.run(
            &new.ticket().unwrap(),
            |attempt| {
                assert_eq!(attempt, 1);
                new.close().unwrap();
            },
            |_| panic!("settled"),
        );
        assert_eq!(result, None::<()>);
    }
}
