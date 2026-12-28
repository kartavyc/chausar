//! X11 only. XWayland does not confer permission to capture the compositor.
//! Use fixed executables, never a shell, the clipboard or a general screenshot portal.
use super::{MAX_BYTES, Region, run};
use crate::rendering::external;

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
    // Exactly one value for every requested property. A second display or
    // conflicting lock state is not positive evidence of an unlocked session.
    report.lines().count() == 5
        && !number.is_empty()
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
        external(SESSION).args([
            "show-session",
            // Apps launched by the user service manager may have no session
            // scope. Resolve the caller's graphical session in that case, and
            // still require its exact local X11 display and unlocked state.
            "auto",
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
    pick_with(monitors, run, unlocked)
}

fn pick_with(
    monitors: &[Region],
    mut execute: impl FnMut(&mut std::process::Command, usize, u64) -> Result<(Option<i32>, Vec<u8>), ()>,
    unlocked: impl FnOnce() -> bool,
) -> Result<Option<(Region, Vec<u8>)>, ()> {
    let (status, data) = execute(external(SELECT).args(["-t", "0", "-f", "%x %y %w %h"]), 128, 60)?;
    if status == Some(1) && data.is_empty() {
        return Ok(None);
    }
    let area = rectangle(&data).filter(|r| r.inside(monitors)).ok_or(())?;
    if status != Some(0) || !unlocked() {
        return Err(());
    }
    let geometry = format!("{}x{}+{}+{}", area.width, area.height, area.x, area.y);
    let (status, png) = execute(external(CAPTURE).args(["-u", "-f", "png", "-g", &geometry]), MAX_BYTES, 8)?;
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
        assert!(!active(":0", &format!("{report}LockedHint=yes")));
        assert!(!active(":0", &format!("{report}Display=:1")));
    }

    const DISPLAY: Region = Region { x: 0, y: 0, width: 1280, height: 720 };

    #[test]
    fn cancellation_lock_and_invalid_choices_never_start_capture() {
        for (status, output, unlocked, cancelled) in [
            (Some(1), "", true, true),
            (None, "3 4 32 32", true, false),
            (Some(0), "3 4 32 32", false, false),
            (Some(0), "0 0 1280 720", true, false),
            (Some(0), "1279 4 32 32", true, false),
            (Some(0), "3 4 0 0", true, false),
        ] {
            let result = pick_with(
                &[DISPLAY],
                |cmd, _, _| {
                    assert_eq!(cmd.get_program(), SELECT);
                    Ok((status, output.as_bytes().to_vec()))
                },
                || unlocked,
            );
            if cancelled {
                assert_eq!(result, Ok(None));
            } else {
                assert!(result.is_err());
            }
        }
    }

    #[test]
    fn only_the_interactive_selection_is_passed_to_the_capture_tool() {
        let image = include_bytes!("../../../icons/32x32.png");
        let mut calls = 0;
        let result = pick_with(
            &[DISPLAY],
            |cmd, limit, _| {
                calls += 1;
                if calls == 1 {
                    assert_eq!(cmd.get_program(), SELECT);
                    assert!(cmd.get_args().eq(["-t", "0", "-f", "%x %y %w %h"]));
                    return Ok((Some(0), b"17 8 32 32".to_vec()));
                }
                assert_eq!(cmd.get_program(), CAPTURE);
                assert!(cmd.get_args().eq(["-u", "-f", "png", "-g", "32x32+17+8"]));
                assert_eq!(limit, MAX_BYTES);
                Ok((Some(0), image.to_vec()))
            },
            || true,
        );
        assert_eq!(calls, 2);
        assert_eq!(result, Ok(Some((Region { x: 17, y: 8, width: 32, height: 32 }, image.to_vec()))));
    }

    #[test]
    fn reject_missing_or_ambiguous_geometry() {
        assert_eq!(rectangle(b"1 2 3 4\n"), Some(Region { x: 1, y: 2, width: 3, height: 4 }));
        for data in ["", "1 2 3", "1 2 3 4 5", "1 -2 3 4", "1 2 3 4;"] {
            assert!(rectangle(data.as_bytes()).is_none());
        }
    }
}
