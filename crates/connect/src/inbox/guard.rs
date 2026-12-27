//! The last look before a message leaves. Outreach judges the whole message earlier, but someone
//! can be put on the do-not-contact list, or take back their agreement, while an account is being
//! checked. Outreach supplies this answer from the same records, the way careers guards bookings.
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{Code, Ctx, Error, Ms, Result};

/// `(records, workspace, channel, recipient, purpose, now)`: an error means nothing is sent.
pub type LastLook = fn(&Connection, &str, &str, &str, Option<&str>, Ms) -> Result<()>;
pub struct SendGuard(pub LastLook);

/// Call inside the read made just before the request, with nothing awaited in between.
pub(super) fn last_look(
    ctx: &Ctx,
    db: &Connection,
    channel: &str,
    to: &str,
    purpose: Option<&str>,
) -> Result<()> {
    let guard = ctx.k.ext::<SendGuard>().ok_or_else(|| {
        Error::new(Code::Unavailable, "The outreach checks did not answer, so nothing was sent.")
            .recovery("Try again in a moment.")
    })?;
    (guard.0)(db, ctx.workspace()?, channel, to, purpose, ctx.k.now())
}
