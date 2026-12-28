//! X11 only. XWayland does not confer permission to capture the compositor.
//! Use fixed executables, never a shell, the clipboard or a general screenshot portal.
use super::{MAX_BYTES, Region, run};
use std::process::Command;

const SESSION: &str = "/usr/bin/loginctl";
const SELECT: &str = "/usr/bin/slop";
const CAPTURE: &str = "/usr/bin/maim";

pub fn available() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_none()
        && std::env::var("XDG_SESSION_TYPE").as_deref() == Ok("x11")
        && std::env::var("DISPLAY").is_ok_and(|v| v.starts_with(':'))
        && [SESSION, SELECT, CAPTURE].iter().all(|p| std::path::Path::new(p).is_file())
}

fn active(display: &str, report: &str) -> bool {
    let Some(number) = display.strip_prefix(':') else { return false };
    let number = number.strip_suffix(".0").unwrap_or(number);
    !number.is_empty()
        && number.bytes().all(|b| b.is_ascii_digit())
        && report
            .lines()
            .any(|line| line == format!("Display=:{number}") || line == format!("Display=:{number}.0"))
        && ["Type=x11", "Active=yes", "Remote=no", "LockedHint=no"]
            .into_iter()
            .all(|expected| report.lines().any(|line| line == expected))
}

pub fn unlocked() -> bool {
    let Ok(display) = std::env::var("DISPLAY") else { return false };
    let Ok((Some(0), data)) = run(
        Command::new(SESSION).args([
            "show-session",
            "self",
            "--no-pager",
            "-p",
            "Type",
            "-p",
            "Display",
            "-p",
            "Active",
            "-p",
            "Remote",
            "-p",
            "LockedHint",
        ]),
        1024,
        3,
    ) else {
        return false;
    };
    std::str::from_utf8(&data).is_ok_and(|report| active(&display, report))
}

fn rectangle(data: &[u8]) -> Option<Region> {
    let mut values = std::str::from_utf8(data).ok()?.split_ascii_whitespace();
    let area = Region {
        x: values.next()?.parse::<u16>().ok()?.into(),
        y: values.next()?.parse::<u16>().ok()?.into(),
        width: values.next()?.parse().ok()?,
        height: values.next()?.parse().ok()?,
    };
    values.next().is_none().then_some(area)
}

pub fn pick(monitors: &[Region]) -> Result<Option<(Region, Vec<u8>)>, ()> {
    let (status, data) = run(Command::new(SELECT).args(["-t", "0", "-f", "%x %y %w %h"]), 128, 60)?;
    if status == Some(1) && data.is_empty() {
        return Ok(None);
    }
    let area = rectangle(&data).filter(|r| r.inside(monitors)).ok_or(())?;
    if status != Some(0) || !unlocked() {
        return Err(());
    }
    let geometry = format!("{}x{}+{}+{}", area.width, area.height, area.x, area.y);
    let (status, png) = run(Command::new(CAPTURE).args(["-u", "-f", "png", "-g", &geometry]), MAX_BYTES, 8)?;
    (status == Some(0)).then_some(Some((area, png))).ok_or(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn require_a_positive_same_local_unlocked_session() {
        let report = "Type=x11\nActive=yes\nRemote=no\nLockedHint=no\nDisplay=:0\n";
        assert!(active(":0.0", report));
        for display in [":1", "remote:0", ":", ":0.1"] {
            assert!(!active(display, report));
        }
        for field in report.lines() {
            assert!(!active(":0", &report.replace(field, "")));
        }
        assert!(!active(":0", &report.replace("LockedHint=no", "LockedHint=yes")));
    }

    #[test]
    fn reject_missing_or_ambiguous_geometry() {
        assert_eq!(rectangle(b"1 2 3 4\n"), Some(Region { x: 1, y: 2, width: 3, height: 4 }));
        for data in ["", "1 2 3", "1 2 3 4 5", "1 -2 3 4", "1 2 3 4;"] {
            assert!(rectangle(data.as_bytes()).is_none());
        }
    }
}
