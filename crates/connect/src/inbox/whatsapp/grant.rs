//! A short-lived grant issued only by Review on this engine. Receipts still
//! resolve exact replays after restart, without starting another dispatch.
use super::*;
use chausar_kernel::{MINUTE, Secret, kernel::OwnerDevices};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use std::sync::Arc;

const LIFETIME: Ms = 10 * MINUTE;

struct ReviewKey(Secret);

pub(super) fn register(s: &mut Setup) {
    s.provide(Arc::new(ReviewKey(Secret::new(hex::encode(rand::random::<[u8; 32]>())))));
}

pub(super) fn owner(ctx: &Ctx, db: &Db) -> Result<Option<String>> {
    device::owner(ctx)?;
    if !ctx.is_paired() {
        return Ok(None);
    }
    // Actor::Owner on an existing socket survives in the call context even if
    // the paired device is revoked or its role changes while a provider is slow.
    let denied = || Error::new(Code::Denied, "Only the owner can manage a linked WhatsApp device.");
    let id = ctx.protected_device().ok_or_else(denied)?;
    let owners = ctx.k.ext::<OwnerDevices>().ok_or_else(denied)?;
    Ok(Some((owners.0)(db, id)?.ok_or_else(denied)?.grant))
}

fn mac(ctx: &Ctx, db: &Db, target: &Target, review: &WhatsAppReview, until: Ms) -> Result<Hmac<Sha256>> {
    let key = ctx.k.ext::<ReviewKey>().ok_or_else(stale)?;
    let mut mac = Hmac::<Sha256>::new_from_slice(key.0.expose().as_bytes())
        .map_err(|_| Error::internal("WhatsApp review key"))?;
    mac.update(&serde_json::to_vec(&json!([
        owner(ctx, db)?,
        target.route,
        Bridge::grant(ctx, db, &target.row)?,
        review.thread_id,
        review.reply_revision,
        review.from,
        review.to,
        review.text,
        review.attachment,
        until
    ]))?);
    Ok(mac)
}

pub(super) fn issue(ctx: &Ctx, db: &Db, target: &Target, review: &WhatsAppReview) -> Result<String> {
    let until = ctx.k.now() + LIFETIME;
    let tag = mac(ctx, db, target, review, until)?.finalize().into_bytes();
    Ok(format!("{until}.{}", hex::encode(tag)))
}

pub(super) fn check(ctx: &Ctx, db: &Db, target: &Target, review: &WhatsAppReview) -> Result<()> {
    let (deadline, tag) = review.review.split_once('.').ok_or_else(stale)?;
    let until: Ms = deadline.parse().map_err(|_| stale())?;
    if until <= ctx.k.now()
        || until.to_string() != deadline
        || tag.len() != 64
        || !tag.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return Err(stale());
    }
    let tag = hex::decode(tag).map_err(|_| stale())?;
    mac(ctx, db, target, review, until)?.verify_slice(&tag).map_err(|_| stale())
}
