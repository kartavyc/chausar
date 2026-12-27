//! A passive check of the engine's own desktop. Never list windows, request
//! OS access or echo app paths, device names or adapter errors to a peer.
use crate::platform::Permissions;
use crate::{desktop, ops, sessions};
use chausar_kernel::{Code, Ctx, Error, Result};

fn picture(p: &Permissions) -> Option<Error> {
    Some(match p.platform.as_str() {
        "linux" | "windows" if !p.screen => {
            Error::new(Code::NotAllowedNow, "This host cannot share window pictures on Windows or Linux.")
        }
        "macos" if !p.control => Error::new(
            Code::NotAllowedNow,
            "On the Mac running Chausar, open System Settings, then Privacy & Security, then Accessibility.",
        ),
        "macos" if !p.screen => Error::new(
            Code::NotAllowedNow,
            "On the Mac running Chausar, allow Screen & System Audio Recording in Privacy & Security, then reopen Chausar.",
        ),
        _ if !p.control || !p.screen => Error::new(
            Code::NotAllowedNow,
            "Check screen and app permissions on the computer running Chausar.",
        ),
        _ => return None,
    })
}

pub(crate) fn issue(c: &Ctx, permissions: &Permissions) -> Result<Option<String>> {
    let ws = c.workspace()?;
    if desktop::Access::start(c).is_err() {
        return Ok(Some(desktop::locked().message));
    }
    if let Some(guide) = picture(permissions) {
        crate::view::discard(&c.k);
        return Ok(Some(guide.message));
    }
    c.read(|db| {
        if sessions::shared(c, db, ws)? {
            return Ok(Some("Window sharing needs an idle computer and an unshared workspace.".into()));
        }
        if !crate::view::available(&c.k, db, ws)? {
            return Ok(Some("Computer control is stopped or already in use.".into()));
        }
        if !db.prepare_cached("SELECT 1 FROM computer_apps WHERE workspace_id=? AND allowed=1")?.exists([ws])? {
            return Ok(Some(Error::new(Code::NotAllowedNow, "No apps are allowed on this host. Check Computer control in Settings on the computer running Chausar.").message));
        }
        Ok(None)
    })
}

pub(crate) async fn require_picture(c: &Ctx) -> Result<()> {
    let n = c.k.ext::<ops::Native>().ok_or_else(|| Error::internal("missing computer"))?;
    desktop::Access::start(c)?;
    let p = ops::blocking(move || Ok(n.0.permissions())).await?;
    if let Some(problem) = picture(&p) {
        crate::view::discard(&c.k);
        return Err(problem);
    }
    Ok(())
}
