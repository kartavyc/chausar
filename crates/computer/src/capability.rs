//! Passive checks of the host. Never list windows, request OS access or echo
//! app paths, device names or adapter errors to a peer.
use crate::platform::{Capture, Computer, Guide, Permissions, ax_guide, screen_guide};
use crate::{desktop, ops, sessions};
use chausar_kernel::{Code, Ctx, Error, Result};

pub(crate) fn host_recovery(error: Error) -> Error {
    error.recovery("Open Chausar on the computer you want to control and go to Settings, then Computer control. A server connection uses the server’s desktop, when it has one.")
}

pub(crate) fn no_x11() -> Error {
    host_recovery(Error::unavailable(
        "The computer running Chausar has no X11 display. If it is a server without a desktop, connect to Chausar on a computer that has the app you need. If it has a desktop, choose an X11 session when signing in there.",
    ))
}

fn wayland(p: &Permissions) -> bool {
    p.platform == "linux" && p.guidance.iter().any(|g| g.permission == "wayland")
}

pub(crate) fn control(p: &Permissions) -> Result<()> {
    if p.control {
        return Ok(());
    }
    Err(match p.platform.as_str() {
        "macos" => Error::missing(
            "permission",
            "Computer control needs Accessibility permission on the Mac running Chausar.",
        )
        .recovery("On the Mac running Chausar, open System Settings, then Privacy & Security, then Accessibility, and turn on Chausar."),
        "linux" if wayland(p) => Error::unavailable(
            "The computer running Chausar uses Wayland. On that computer’s sign-in screen, choose an X11 or Xorg session and reopen Chausar.",
        ),
        "linux" => no_x11(),
        _ => Error::unavailable("Computer control is unavailable on the machine running Chausar.")
            .recovery("Check Settings, then Computer control, on the computer running Chausar."),
    })
}

pub(crate) fn screen(p: &Permissions) -> Result<()> {
    if p.screen {
        return Ok(());
    }
    Err(match p.platform.as_str() {
        "macos" => Error::missing(
            "permission",
            "On the Mac running Chausar, open System Settings and allow Screen & System Audio Recording under Privacy & Security, then reopen Chausar.",
        ),
        "linux" | "windows" => {
            Error::unavailable("This host cannot share window pictures on Windows or Linux.")
        }
        _ => Error::unavailable("Screen capture is unavailable on the machine running Chausar."),
    })
}

pub(crate) fn picture(p: &Permissions) -> Result<()> {
    control(p)?;
    screen(p)
}

/// Return only built-in recovery text. Native settings links belong to the local owner.
pub(crate) fn guidance(p: &mut Permissions, host: bool) {
    let mut guides = Vec::new();
    if let Err(problem) = control(p) {
        guides.push(if p.platform == "macos" {
            ax_guide()
        } else {
            Guide {
                permission: if wayland(p) { "wayland" } else { "session" }.into(),
                steps: problem.message,
                settings_url: None,
            }
        });
    } else if p.platform == "windows" {
        guides.push(crate::platform::windows::admin_guide());
    }
    if let Err(problem) = screen(p) {
        guides.push(if p.platform == "macos" {
            screen_guide()
        } else {
            Guide { permission: "window".into(), steps: problem.message, settings_url: None }
        });
    }
    if !host {
        for guide in &mut guides {
            guide.settings_url = None;
        }
    }
    p.guidance = guides;
}

pub(crate) fn has_allowed_apps(db: &rusqlite::Connection, ws: &str) -> Result<bool> {
    Ok(db.prepare_cached("SELECT 1 FROM computer_apps WHERE workspace_id=? AND allowed=1")?.exists([ws])?)
}

pub(crate) fn no_allowed_apps() -> Error {
    Error::new(
        Code::NotAllowedNow,
        "No apps are allowed on this host. Check Computer control in Settings on the computer running Chausar.",
    )
}

pub(crate) fn sharing(c: &Ctx, db: &rusqlite::Connection, ws: &str) -> Result<()> {
    if sessions::shared(c, db, ws)? {
        return Err(Error::new(
            Code::NotAllowedNow,
            "Window sharing needs an idle computer and an unshared workspace.",
        ));
    }
    sessions::available_for_sharing(db, ws)?;
    if !crate::view::available(&c.k, db, ws)? {
        return Err(Error::new(Code::NotAllowedNow, "Window sharing is unavailable in this workspace."));
    }
    Ok(())
}

pub(crate) fn issue(c: &Ctx, permissions: &Permissions, session: &Result<()>) -> Result<Option<String>> {
    if let Err(e) = session {
        return if e.code == Code::NotAllowedNow { Ok(Some(e.message.clone())) } else { Err(e.clone()) };
    }
    if let Err(problem) = picture(permissions) {
        crate::view::discard(&c.k);
        crate::task::window::invalidate(&c.k);
        // Status exposes one translated sentence. For missing Accessibility,
        // the instruction names both the host and the exact settings.
        return Ok(Some(if permissions.platform == "macos" && !permissions.control {
            problem.recovery.unwrap_or(problem.message)
        } else {
            problem.message
        }));
    }
    let ws = c.workspace()?;
    match c.read(|db| {
        sharing(c, db, ws)?;
        if !has_allowed_apps(db, ws)? {
            return Err(no_allowed_apps());
        }
        Ok(())
    }) {
        Ok(()) => Ok(None),
        Err(e) if e.code == Code::NotAllowedNow => Ok(Some(e.message)),
        Err(e) => Err(e),
    }
}

pub(crate) async fn require_picture(c: &Ctx) -> Result<()> {
    let n = c.k.ext::<ops::Native>().ok_or_else(|| Error::internal("missing computer"))?;
    let access = desktop::Access::start(c)?;
    let p = ops::blocking(move || Ok(n.0.permissions())).await?;
    access.check(c)?;
    picture(&p).inspect_err(|_| {
        crate::view::discard(&c.k);
        crate::task::window::invalidate(&c.k);
    })
}

pub(crate) fn capture(computer: &dyn Computer, target: Capture<'_>) -> Result<Vec<u8>> {
    computer.screenshot(target).or_else(|_| {
        screen(&computer.permissions())?;
        Err(Error::unavailable("Chausar could not capture a picture on the computer running it.").recovery(
            "Ask the person at that computer to check that the display is awake and the window is open.",
        ))
    })
}
