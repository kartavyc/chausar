//! Only the local supervisor supplies control state and local approvals. A
//! remote sample is display data and cannot grant access or change any setting.
use super::{Counts, Filter, Preference, Totals};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Default)]
pub(super) struct State {
    pub(super) preference: Preference,
    pub(super) revision: u64,
    started: u64,
    sample: Option<(Instant, Totals)>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Display {
    Unknown,
    Local(Counts),
    All(Counts, Option<Totals>),
    Other(Counts, Option<Totals>),
}

const FRESH: Duration = Duration::from_secs(15);

impl State {
    pub(super) fn new(preference: Preference) -> Self {
        Self { preference, ..Self::default() }
    }

    pub(super) fn invalidate(&mut self) {
        self.revision += 1;
        self.started = 0;
        self.sample = None;
    }

    pub(super) fn disconnect(&mut self) {
        self.sample = None;
        self.started = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_micros() as u64;
    }

    pub(super) fn report(
        &mut self,
        revision: u64,
        started: u64,
        totals: Option<Totals>,
        now: Instant,
    ) -> Result<(), &'static str> {
        let filter = self.preference.filter;
        if !self.preference.enabled
            || filter == Filter::Local
            || self.revision != revision
            || started <= self.started
        {
            return Err("changed");
        }
        // A clear carries no remote counts. The publisher serializes events
        // in microseconds, so a burst or a clock correction can put its next
        // clear ahead of our wall clock. Do not retain a revoked sample or
        // let a future stamp prevent the next real reading.
        if totals.is_none() {
            let current = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
            self.started = self.started.max(started.min(current.as_micros() as u64));
            self.sample = None;
            return Ok(());
        }
        let wall = UNIX_EPOCH.checked_add(Duration::from_micros(started)).ok_or("changed")?;
        let age = SystemTime::now().duration_since(wall).map_err(|_| "changed")?;
        if age >= FRESH {
            return Err("changed");
        }
        if let Some(t) = totals
            && ((t.online == 0 && (t.running != 0 || t.waiting != 0 || t.approvals != 0))
                || (matches!(filter, Filter::Computer(_)) && (t.online != 1 || t.unavailable != 0)))
        {
            return Err("changed");
        }
        self.started = started;
        self.sample = totals.map(|t| (now.checked_sub(age).unwrap_or(now), t));
        Ok(())
    }

    pub(super) fn display(&self, local: Option<Counts>, now: Instant) -> Display {
        let Some(local) = local else { return Display::Unknown };
        // Mac sleep can pause the monotonic clock while the wall clock advances.
        let fresh = self
            .sample
            .filter(|(at, _)| {
                now.saturating_duration_since(*at) < FRESH
                    && SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .is_ok_and(|wall| wall.saturating_sub(Duration::from_micros(self.started)) < FRESH)
            })
            .map(|(_, t)| t);
        match self.preference.filter {
            Filter::Local => Display::Local(local),
            Filter::All => Display::All(local, fresh),
            Filter::Computer(_) => Display::Other(local, fresh),
        }
    }
}

pub(super) fn labels(display: Display, hindi: bool) -> (String, String) {
    let t = |en, hi| if hindi { hi } else { en };
    let menu = |en| crate::locale::menu::t(hindi, en);
    let c = match display {
        Display::Unknown => return ("Chausar".into(), menu("Activity unavailable").into()),
        Display::Local(c) | Display::All(c, _) | Display::Other(c, _) => c,
    };
    let alert = if c.window_request {
        Some(menu("Window request"))
    } else if c.sharing {
        Some(menu("Window sharing on"))
    } else if c.busy {
        Some(menu("Computer in use"))
    } else if c.handover {
        Some(menu("You have control"))
    } else if c.control_unknown {
        Some(t("Control status unknown", "नियंत्रण की स्थिति अज्ञात है"))
    } else if c.approvals > 0 {
        Some(if matches!(display, Display::Local(_)) {
            t("Review needed", "समीक्षा करें")
        } else {
            t("Review needed on this Mac", "इस Mac पर समीक्षा करें")
        })
    } else {
        None
    };
    let local = t("This Mac", "यह Mac");
    let counts = |r, w, a| crate::tray::status::counts(r, w, a, hindi);
    let here = || counts(c.running, c.waiting, c.approvals);
    let (scope, detail) = match display {
        Display::Unknown => unreachable!(),
        Display::Local(_) => return (format!("Chausar · {}", alert.unwrap_or(local)), here()),
        Display::Other(_, other) => (
            t("Other computer", "दूसरा कंप्यूटर").to_owned(),
            other.map_or_else(
                || menu("Activity unavailable").to_owned(),
                |v| counts(v.running.into(), v.waiting.into(), v.approvals.into()),
            ),
        ),
        Display::All(_, None) => {
            (t("This Mac only · Others unavailable", "सिर्फ़ यह Mac · बाकी उपलब्ध नहीं").to_owned(), here())
        }
        Display::All(_, Some(v)) => {
            let n = u64::from(v.online) + 1;
            let total = n + u64::from(v.unavailable);
            let scope = if n < total {
                if hindi {
                    format!("{total} में से {n} कंप्यूटर")
                } else {
                    format!("{n} of {total} computers")
                }
            } else if n == 1 {
                local.to_owned()
            } else if hindi {
                format!("{n} कंप्यूटर")
            } else {
                format!("{n} computers")
            };
            (
                scope,
                counts(
                    c.running.saturating_add(v.running.into()),
                    c.waiting.saturating_add(v.waiting.into()),
                    c.approvals.saturating_add(v.approvals.into()),
                ),
            )
        }
    };
    let title = alert.map_or_else(|| format!("Chausar · {scope}"), |a| format!("{a} · {scope}"));
    (title, detail)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::activity::Request;

    const OTHER: Totals = Totals { online: 1, unavailable: 0, running: 2, waiting: 3, approvals: 4 };
    fn start() -> u64 {
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_micros() as u64 - 1000
    }

    #[test]
    fn readings_are_bound_to_opt_in_and_replaced_or_expired_without_hiding_local_alerts() {
        let mut state = State::new(Preference { filter: Filter::All, ..Preference::default() });
        let now = Instant::now();
        let s = start();
        let local = Some(Counts { running: 4, waiting: 2, approvals: 1, ..Counts::default() });
        assert!(state.report(0, s, Some(OTHER), now).is_err());
        state.preference.enabled = true;
        let partial = Totals { unavailable: 1, ..OTHER };
        state.report(0, s, Some(partial), now).unwrap();
        assert_eq!(
            labels(state.display(local, now), false),
            (
                "Review needed on this Mac · 2 of 3 computers".into(),
                "6 running · 5 waiting · 5 to review".into()
            )
        );
        assert!(labels(state.display(local, now + FRESH), false).0.contains("Others unavailable"));
        assert!(labels(state.display(None, now), false).1.contains("unavailable"));
        state.disconnect();
        assert!(state.report(0, s + 1, Some(OTHER), now).is_err());
        assert!(labels(state.display(local, now), false).0.contains("Others unavailable"));
        state.preference.filter = Filter::Computer([7; 32]);
        state.invalidate();
        assert!(state.report(0, s, Some(OTHER), now).is_err());
        assert!(state.report(1, s, Some(partial), now).is_err());
        state.report(1, s, Some(OTHER), now).unwrap();
        assert_eq!(labels(state.display(local, now), true).1, "2 जारी · 3 कतार में · 4 मंज़ूरी बाकी");
        for (flag, alert) in [
            (Counts { busy: true, ..Counts::default() }, "Computer in use"),
            (Counts { sharing: true, ..Counts::default() }, "Window sharing on"),
            (Counts { window_request: true, ..Counts::default() }, "Window request"),
            (Counts { handover: true, ..Counts::default() }, "You have control"),
            (Counts { control_unknown: true, ..Counts::default() }, "Control status unknown"),
        ] {
            assert!(labels(state.display(Some(flag), now), false).0.starts_with(alert));
        }
        state.report(1, s + 1, None, now).unwrap();
        assert!(state.report(1, s, Some(OTHER), now).is_err());
        assert!(labels(state.display(local, now), false).1.contains("unavailable"));
    }

    #[test]
    fn a_clock_step_can_never_keep_a_removed_computers_counts_visible() {
        let mut state =
            State::new(Preference { enabled: true, filter: Filter::All, ..Preference::default() });
        let now = Instant::now();
        let s = start();
        state.report(0, s, Some(OTHER), now).unwrap();
        assert!(state.report(1, u64::MAX, None, now).is_err());
        assert!(state.report(0, s - 1, None, now).is_err());
        assert!(state.report(0, u64::MAX, Some(OTHER), now).is_err());
        assert!(state.sample.is_some());
        state.report(0, u64::MAX, None, now).unwrap();
        assert!(state.sample.is_none());
        assert!(state.started < u64::MAX);
        assert!(state.report(0, s, Some(OTHER), now).is_err());
    }

    #[test]
    fn reports_cannot_carry_names_or_control_state() {
        let mut report = serde_json::json!({"kind":"report","revision":0,"started":1,
            "totals":{"running":1,"waiting":2,"approvals":3,"online":1,"unavailable":0}});
        assert!(serde_json::from_value::<Request>(report.clone()).is_ok());
        report["totals"]["busy"] = true.into();
        assert!(serde_json::from_value::<Request>(report.clone()).is_err());
        report["totals"] = serde_json::Value::Null;
        report["name"] = "Office".into();
        assert!(serde_json::from_value::<Request>(report).is_err());
    }
}
