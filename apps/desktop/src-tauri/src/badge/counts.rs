use std::collections::HashMap;
use std::time::{Duration, Instant};

const LEASE: Duration = Duration::from_secs(35);
const MAX: u32 = 9999;

#[derive(Clone, Copy)]
pub(super) struct Reading {
    pub unread: u32,
    pub local_owner: bool,
}

struct Sample {
    started: u64,
    checked: Instant,
    reading: Option<Reading>,
}

struct Session {
    number: u32,
    started: u64,
    server: String,
    reader: String,
}

#[derive(Default)]
pub(super) struct Counts {
    next: u32,
    main_hidden: bool,
    windows: HashMap<String, Session>,
    servers: HashMap<String, Sample>,
    pub needs: u32,
}

impl Counts {
    pub fn begin(&mut self, label: &str, server: String, reader: String, started: u64) -> Option<u32> {
        if (self.main_hidden && label == "main")
            || self.windows.get(label).is_some_and(|old| old.started > started)
        {
            return None;
        }
        self.next = self.next.checked_add(1)?;
        self.end(label, None);
        self.windows.insert(label.to_owned(), Session { number: self.next, started, server, reader });
        let server = &self.windows[label].server;
        if !self.one_reader(server) {
            self.servers.remove(server);
        }
        Some(self.next)
    }

    pub fn main_visible(&mut self, visible: bool) {
        self.main_hidden = !visible;
        if !visible {
            self.end("main", None);
        }
    }

    pub fn end(&mut self, label: &str, number: Option<u32>) {
        if self.windows.get(label).is_some_and(|s| number.is_none_or(|n| n == s.number))
            && let Some(session) = self.windows.remove(label)
            && !self.one_reader(&session.server)
        {
            self.servers.remove(&session.server);
        }
    }

    fn one_reader(&self, server: &str) -> bool {
        let mut readers = self.windows.values().filter(|s| s.server == server).map(|s| &s.reader);
        readers.next().is_some_and(|first| readers.all(|reader| reader == first))
    }

    pub fn report(
        &mut self,
        label: &str,
        number: u32,
        started: u64,
        reading: Option<Reading>,
        now: Instant,
    ) -> bool {
        let Some(session) = self.windows.get(label).filter(|s| s.number == number) else {
            return false;
        };
        // Multiple windows can read one server. Keep its latest reading, including a clear.
        // During a login change, wait for all windows on that server to agree on the reader.
        let server = &session.server;
        if started >= session.started
            && self.one_reader(server)
            && self.servers.get(server).is_none_or(|s| {
                started > s.started
                    || (started == s.started && reading.is_none())
                    || now.duration_since(s.checked) >= LEASE
            })
        {
            self.servers.insert(server.clone(), Sample { started, checked: now, reading });
        }
        true
    }

    pub fn value(&self, now: Instant) -> Option<i64> {
        let mut unread = 0u32;
        let mut local_owner = None;
        for (server, sample) in &self.servers {
            let Some(reading) = sample.reading.filter(|_| now.duration_since(sample.checked) < LEASE) else {
                continue;
            };
            unread = unread.saturating_add(reading.unread);
            if reading.local_owner {
                local_owner = Some(server);
            }
        }
        // The host's approvals are private to the local owner. The shared Dock
        // falls back to them only while all registered windows are on that host.
        let only_local_owner =
            local_owner.is_some_and(|server| self.windows.values().all(|s| &s.server == server));
        let count = if unread == 0 && only_local_owner { self.needs } else { unread };
        (count > 0).then_some(i64::from(count.min(MAX)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn begin(counts: &mut Counts, window: &str, server: &str, reader: &str, started: u64) -> u32 {
        counts.begin(window, server.into(), reader.into(), started).unwrap()
    }

    fn unread(n: u32) -> Option<Reading> {
        Some(Reading { unread: n, local_owner: false })
    }

    #[test]
    fn sums_servers_once_and_clears_each_after_its_last_window() {
        let now = Instant::now();
        let mut counts = Counts::default();
        let first = begin(&mut counts, "main", "a", "reader", 1);
        let second = begin(&mut counts, "main-1", "a", "reader", 2);
        let third = begin(&mut counts, "main-2", "b", "reader", 3);
        counts.report("main", first, 4, unread(2), now);
        counts.report("main-1", second, 5, unread(3), now);
        counts.report("main-2", third, 6, unread(4), now);
        assert_eq!(counts.value(now), Some(7));
        counts.end("main-1", None);
        assert_eq!(counts.value(now), Some(7));
        counts.end("main", None);
        assert_eq!(counts.value(now), Some(4));
        counts.end("main-2", None);
        assert_eq!(counts.value(now), None);
    }

    #[test]
    fn a_newer_clear_wins_and_an_unresponsive_report_expires() {
        let now = Instant::now();
        let mut counts = Counts::default();
        let first = begin(&mut counts, "main", "a", "reader", 1);
        let second = begin(&mut counts, "main-1", "a", "reader", 2);
        counts.report("main-1", second, 4, None, now);
        counts.report("main", first, 3, unread(6), now);
        counts.report("main", first, 4, unread(6), now);
        assert_eq!(counts.value(now), None);
        counts.report("main-1", second, 5, unread(u32::MAX), now);
        assert_eq!(counts.value(now), Some(9999));
        assert_eq!(counts.value(now + LEASE), None);
    }

    #[test]
    fn a_login_change_with_overlapping_windows_requires_a_fresh_agreed_read() {
        let now = Instant::now();
        let mut counts = Counts::default();
        let old = begin(&mut counts, "main", "a", "owner", 1);
        let remaining = begin(&mut counts, "main-1", "a", "owner", 2);
        counts.report("main", old, 3, unread(6), now);
        let new = begin(&mut counts, "main", "a", "member", 4);
        assert!(!counts.report("main", old, 5, unread(6), now));
        assert!(counts.begin("main", "a".into(), "owner".into(), 3).is_none());
        counts.end("main", Some(old));
        counts.report("main-1", remaining, 6, unread(6), now);
        counts.report("main", new, 7, unread(2), now);
        assert_eq!(counts.value(now), None);
        counts.end("main-1", None);
        assert_eq!(counts.value(now), None);
        counts.report("main", new, 8, unread(2), now);
        assert_eq!(counts.value(now), Some(2));
    }

    #[test]
    fn approval_fallback_requires_a_fresh_local_owner_and_zero_unread() {
        let now = Instant::now();
        let mut counts = Counts { needs: 8, ..Counts::default() };
        let owner = begin(&mut counts, "main", "local", "owner", 1);
        assert_eq!(counts.value(now), None);
        counts.report("main", owner, 2, Some(Reading { unread: 0, local_owner: true }), now);
        assert_eq!(counts.value(now), Some(8));
        let member = begin(&mut counts, "main-1", "remote", "member", 3);
        counts.report("main-1", member, 4, unread(0), now);
        assert_eq!(counts.value(now), None);
        counts.report("main-1", member, 5, unread(2), now);
        assert_eq!(counts.value(now), Some(2));
        counts.end("main", None);
        counts.report("main-1", member, 6, unread(0), now);
        assert_eq!(counts.value(now), None);
    }

    #[test]
    fn a_hidden_main_window_cannot_report_until_reopened() {
        let now = Instant::now();
        let mut counts = Counts::default();
        let old = begin(&mut counts, "main", "a", "reader", 1);
        counts.report("main", old, 2, unread(6), now);
        counts.main_visible(false);
        assert_eq!(counts.value(now), None);
        assert!(!counts.report("main", old, 3, unread(6), now));
        assert!(counts.begin("main", "a".into(), "reader".into(), 4).is_none());
        counts.main_visible(true);
        let reopened = begin(&mut counts, "main", "a", "reader", 5);
        counts.report("main", reopened, 6, unread(2), now);
        assert_eq!(counts.value(now), Some(2));
    }
}
