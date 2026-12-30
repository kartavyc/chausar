//! Native launch milestones are independent of sign-in. Keep only monotonic
//! elapsed times in diagnostics, never the launch URL, page ID or engine link.
use std::io::Write;
use std::sync::OnceLock;
use std::time::Instant;

/// Consume the requested launch target only on the first verified attachment.
/// A retry, deferred review or failed connection leaves it pending.
#[derive(Debug, PartialEq)]
pub(crate) enum Launch {
    Open(Option<String>),
    Relink,
}

impl Launch {
    pub fn route<T, E>(&mut self, connection: Result<Option<T>, E>) -> Result<Option<(Self, T)>, E> {
        Ok(connection?.map(|verified| (std::mem::replace(self, Self::Relink), verified)))
    }
}

pub(crate) struct Startup {
    start: Instant,
    target: OnceLock<String>,
    finished: OnceLock<()>,
}

pub(crate) enum Milestone<'a> {
    Setup,
    Connected(String),
    // A native navigation finishing does not imply a successful paint or
    // workspace load. A reload, second launch or auxiliary window isn't startup.
    Navigation { label: &'a str, local: bool },
}

impl Startup {
    pub fn new() -> Self {
        Self { start: Instant::now(), target: OnceLock::new(), finished: OnceLock::new() }
    }

    pub fn record(&self, event: Milestone<'_>) {
        self.write(event, Instant::now(), std::io::stderr());
    }

    fn write(&self, event: Milestone<'_>, at: Instant, mut out: impl Write) {
        let stage = match event {
            Milestone::Setup => "setup",
            Milestone::Connected(target) => {
                if self.target.set(target).is_err() {
                    return;
                }
                "engine"
            }
            Milestone::Navigation { label, local: true }
                if self.target.get().is_some_and(|target| target == label)
                    && self.finished.set(()).is_ok() =>
            {
                "navigation"
            }
            Milestone::Navigation { .. } => return,
        };
        let ms = at.saturating_duration_since(self.start).as_millis();
        let _ = writeln!(out, "desktop_startup {stage}_ms={ms}");
    }
}

#[cfg(test)]
mod tests {
    use super::{Milestone::*, Startup};
    use std::time::Duration;

    #[test]
    fn a_deferred_or_repeated_failure_keeps_the_original_launch_until_attachment() {
        for target in [None, Some("page-app-fixture".to_string())] {
            let mut launch = super::Launch::Open(target.clone());
            for _ in 0..2 {
                assert_eq!(launch.route::<(), _>(Err("unsafe")), Err("unsafe"));
                assert_eq!(launch.route::<(), ()>(Ok(None)), Ok(None));
            }
            assert_eq!(launch.route::<_, ()>(Ok(Some(1))), Ok(Some((super::Launch::Open(target), 1))));
            assert_eq!(launch.route::<_, ()>(Ok(Some(2))), Ok(Some((super::Launch::Relink, 2))));
        }
    }

    #[test]
    fn launch_needs_no_sign_in_and_only_counts_the_first_local_finish_after_attach() {
        let startup = Startup::new();
        let mut out = Vec::new();
        let mut record =
            |event, ms| startup.write(event, startup.start + Duration::from_millis(ms), &mut out);
        record(Setup, 8);
        record(Navigation { label: "main", local: true }, 10);
        record(Connected("main".into()), 30);
        record(Navigation { label: "compact", local: true }, 40);
        record(Navigation { label: "main-2", local: true }, 50);
        record(Navigation { label: "main", local: false }, 80);
        record(Navigation { label: "main", local: true }, 120);
        record(Connected("main".into()), 2500);
        record(Navigation { label: "main", local: true }, 3000);
        assert_eq!(
            out,
            b"desktop_startup setup_ms=8\ndesktop_startup engine_ms=30\ndesktop_startup navigation_ms=120\n"
        );
    }

    #[test]
    fn page_launcher_timing_excludes_other_pages_and_identifiers() {
        let startup = Startup::new();
        let mut out = Vec::new();
        let at = startup.start + Duration::from_millis(94);
        startup.write(Connected("page-app-private".into()), startup.start, &mut out);
        for label in ["main", "page-app-other"] {
            startup.write(Navigation { label, local: true }, startup.start, &mut out);
        }
        startup.write(Navigation { label: "page-app-private", local: true }, at, &mut out);
        assert_eq!(out, b"desktop_startup engine_ms=0\ndesktop_startup navigation_ms=94\n");
    }
}
