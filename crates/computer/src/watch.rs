//! The owner's hands. A listen-only tap sees every key and pointer event; ours carry a mark
//! (`platform::MARK` in the event's user data) and are ignored. What the owner does:
//!
//! - Escape twice within a second (a held key's repeats do not count), or Control+Option+Command+
//!   Period, stops Chausar's control at once.
//! - Any touch while Chausar is moving the real pointer stops that move, lets go of what it held,
//!   and hands the computer to the owner. While Chausar works in the background (pressing controls
//!   through accessibility, typing into one app), the owner's own work disturbs nothing.
//!
//! The double Escape and the mark follow DeskDive's `monitor.rs` (MIT or Apache-2.0, see
//! THIRD_PARTY.md).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const ESCAPE: i64 = 53;
pub const TWICE_WITHIN: Duration = Duration::from_secs(1);
/// After a pointer move ends, the pointer counts as Chausar's for this long.
pub const POINTER_GRACE_MS: u64 = 1500;

/// One event the tap saw.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Input {
    Key { code: i64, repeat: bool, stop_chord: bool, marked: bool },
    Pointer { marked: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Says {
    /// Stop control in every workspace.
    Stop,
    /// The owner took the pointer back: hand the computer over.
    Touched,
}

#[derive(Default)]
pub struct Watch {
    escape: Option<Instant>,
}

impl Watch {
    pub fn on(&mut self, i: Input, now: Instant, pointer_busy: bool) -> Option<Says> {
        match i {
            Input::Key { marked: true, .. } | Input::Pointer { marked: true } => None,
            Input::Key { stop_chord: true, .. } => Some(Says::Stop),
            Input::Key { code: ESCAPE, repeat: false, .. } => {
                if self.escape.is_some_and(|t| now.duration_since(t) <= TWICE_WITHIN) {
                    self.escape = None;
                    return Some(Says::Stop);
                }
                self.escape = Some(now);
                pointer_busy.then_some(Says::Touched)
            }
            Input::Key { code: ESCAPE, repeat: true, .. } => pointer_busy.then_some(Says::Touched),
            Input::Key { .. } => {
                self.escape = None;
                pointer_busy.then_some(Says::Touched)
            }
            Input::Pointer { .. } => pointer_busy.then_some(Says::Touched),
        }
    }
}

static BUSY_UNTIL: AtomicU64 = AtomicU64::new(0);
static TOUCHED: AtomicBool = AtomicBool::new(false);

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Chausar starts moving the real pointer.
pub fn pointer_begin() {
    TOUCHED.store(false, Ordering::SeqCst);
    BUSY_UNTIL.store(u64::MAX, Ordering::SeqCst);
}

/// Chausar is done with the real pointer; it stays Chausar's for a moment.
pub fn pointer_end() {
    BUSY_UNTIL.store(now_ms() + POINTER_GRACE_MS, Ordering::SeqCst);
}

pub fn pointer_busy() -> bool {
    BUSY_UNTIL.load(Ordering::SeqCst) > now_ms()
}

/// Called by the tap the moment the owner touches: whatever moves the pointer checks this.
pub fn touch() {
    TOUCHED.store(true, Ordering::SeqCst);
    BUSY_UNTIL.store(0, Ordering::SeqCst);
}

pub fn touched() -> bool {
    TOUCHED.load(Ordering::SeqCst)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn key(code: i64) -> Input {
        Input::Key { code, repeat: false, stop_chord: false, marked: false }
    }
    #[test]
    fn escape_twice_stops() {
        let mut w = Watch::default();
        let t = Instant::now();
        assert_eq!(w.on(key(ESCAPE), t, false), None);
        assert_eq!(w.on(key(ESCAPE), t + Duration::from_millis(400), false), Some(Says::Stop));
        // Too slow, a held key, ours, or another key between: not a stop.
        assert_eq!(w.on(key(ESCAPE), t + Duration::from_secs(3), false), None);
        assert_eq!(w.on(key(ESCAPE), t + Duration::from_secs(5), false), None);
        let held = Input::Key { code: ESCAPE, repeat: true, stop_chord: false, marked: false };
        assert_eq!(w.on(key(ESCAPE), t + Duration::from_secs(7), false), None);
        assert_eq!(w.on(held, t + Duration::from_millis(7100), false), None);
        // A repeat neither counts nor breaks a real second press.
        assert_eq!(w.on(key(ESCAPE), t + Duration::from_millis(7300), false), Some(Says::Stop));
        let ours = Input::Key { code: ESCAPE, repeat: false, stop_chord: false, marked: true };
        let mut w = Watch::default();
        assert_eq!(w.on(ours, t, false), None);
        assert_eq!(w.on(ours, t + Duration::from_millis(100), false), None);
        let mut w = Watch::default();
        w.on(key(ESCAPE), t, false);
        w.on(key(0), t + Duration::from_millis(100), false);
        assert_eq!(w.on(key(ESCAPE), t + Duration::from_millis(200), false), None);
        let chord = Input::Key { code: 47, repeat: false, stop_chord: true, marked: false };
        assert_eq!(Watch::default().on(chord, t, false), Some(Says::Stop));
    }
    #[test]
    fn a_touch_takes_the_pointer_back_only_while_chausar_moves_it() {
        let mut w = Watch::default();
        let t = Instant::now();
        assert_eq!(
            w.on(Input::Pointer { marked: false }, t, false),
            None,
            "background work is not disturbed"
        );
        assert_eq!(w.on(key(0), t, false), None);
        assert_eq!(w.on(Input::Pointer { marked: false }, t, true), Some(Says::Touched));
        assert_eq!(w.on(key(0), t, true), Some(Says::Touched));
        assert_eq!(w.on(Input::Pointer { marked: true }, t, true), None, "our own events");
    }
}
