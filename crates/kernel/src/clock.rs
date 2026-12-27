//! Time is injected so timers, leases and schedules are testable.

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

/// Unix milliseconds. The only time representation in the database and on the wire.
pub type Ms = i64;
pub const SECOND: Ms = 1_000;
pub const MINUTE: Ms = 60 * SECOND;
pub const HOUR: Ms = 60 * MINUTE;
pub const DAY: Ms = 24 * HOUR;

#[derive(Clone, Default)]
pub enum Clock {
    #[default]
    System,
    Manual(Arc<AtomicI64>),
    /// The computer's clock moved by a fixed amount. Only for walking a running engine through days
    /// in a test (`CHAUSAR_CLOCK_SHIFT_MS`, honoured by debug builds alone).
    Shifted(Ms),
}

impl Clock {
    pub fn manual(start: Ms) -> Self {
        Clock::Manual(Arc::new(AtomicI64::new(start)))
    }
    pub fn now(&self) -> Ms {
        match self {
            Clock::System => chrono::Utc::now().timestamp_millis(),
            Clock::Manual(t) => t.load(Ordering::SeqCst),
            Clock::Shifted(by) => chrono::Utc::now().timestamp_millis() + by,
        }
    }
    /// Moves a manual clock forward. Does nothing to the system clock.
    pub fn advance(&self, by: Ms) {
        if let Clock::Manual(t) = self {
            t.fetch_add(by, Ordering::SeqCst);
        }
    }
}
