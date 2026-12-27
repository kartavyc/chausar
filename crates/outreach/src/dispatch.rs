//! What may have changed about a person between the checks and the moment a message leaves: the
//! do-not-contact list and their agreement. Read only, from the caller's own snapshot, and for its
//! workspace alone. The rest of `preflight` (limits, wording, account) was settled just before.

use crate::address::{Address, consent_channel};
use crate::{consent, limits, preflight, settings};
use chausar_connect::inbox::EmailSend;
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{Code, Ctx, Error, Result};

pub fn last_look(
    ctx: &Ctx,
    c: &Connection,
    channel: &str,
    to: &str,
    purpose: Option<&str>,
    email: Option<&EmailSend<'_>>,
) -> Result<()> {
    let ws = ctx.workspace()?;
    let code = settings::code(c, ws)?;
    let who = Address::parse_in(to, Some(channel), code.as_deref())?;
    if preflight::barred_on(c, ws, channel, &who)?.is_some() {
        return Err(match who {
            Address::Phone(_) => {
                stopped(Error::new(Code::Denied, "This number is on the do-not-contact list."))
            }
            _ => stopped(Error::new(Code::Denied, "They asked not to be contacted.")),
        });
    }
    let name = consent::purpose_name(purpose.unwrap_or("direct"))?;
    let purpose = settings::purpose(c, ws, &name)?;
    let consent_channel = consent_channel(channel);
    let exact = who.exact();
    let q = consent::Question {
        purpose: &purpose.name,
        channel: Some(&consent_channel),
        exact_key: Some(&exact),
        about: None,
        version: None,
        now: ctx.k.now(),
    };
    let answer = consent::check(c, ws, Some(&who), &q)?;
    // As in `preflight`: what they wrote after saying stop may still be answered.
    if answer.withdrawn && limits::last_heard(c, ws, &who.key())? <= answer.record.and_then(|r| r.evidence.at)
    {
        return Err(stopped(Error::new(Code::Denied, "They asked not to be contacted.")));
    }
    if let Some(email) = email
        && let Some(why) =
            crate::sequence::release::at_dispatch(&ctx.k, c, ws, channel, &who, &purpose.name, email)?
    {
        return Err(crate::sequence::release::refused(&why));
    }
    Ok(())
}

/// The reason on the list is the owner's note, so it is not copied into a receipt.
fn stopped(why: Error) -> Error {
    why.recovery("Change the message or the recipient. Do not look for another way to send it.")
}
