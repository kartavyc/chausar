//! The last look before a message leaves. Outreach judges the whole message earlier, but someone
//! can be put on the do-not-contact list, or take back their agreement, while an account is being
//! checked. Outreach supplies this answer from the same records, the way careers guards bookings.
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{Code, Ctx, Error, Result};

/// The actual email at dispatch, including the inbox key used to identify a prepared message.
pub struct EmailSend<'a> {
    pub key: &'a str,
    pub from: &'a str,
    pub thread: &'a str,
    pub about: Option<(&'a str, &'a str)>,
    pub subject: &'a str,
    pub text: &'a str,
    /// One entry per attachment being sent. `None` means no workspace file could be verified.
    pub attachments: &'a [Option<crate::attach::Attached>],
}

/// An error means nothing is sent.
pub type LastLook = fn(&Ctx, &Connection, &str, &str, Option<&str>, Option<&EmailSend<'_>>) -> Result<()>;
pub struct SendGuard(pub LastLook);

/// Call inside the read made just before the request, with nothing awaited in between.
pub(super) fn last_look(
    ctx: &Ctx,
    db: &Connection,
    channel: &str,
    to: &str,
    purpose: Option<&str>,
    email: Option<&EmailSend<'_>>,
) -> Result<()> {
    let guard = ctx.k.ext::<SendGuard>().ok_or_else(|| {
        Error::new(Code::Unavailable, "The outreach checks did not answer, so nothing was sent.")
            .recovery("Try again in a moment.")
    })?;
    (guard.0)(ctx, db, channel, to, purpose, email)
}
