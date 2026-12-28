//! A Standard Webhooks delivery signs its ID as well as the time and exact request bytes.
use super::{FRESH, Refusal};
use axum::http::HeaderMap;
use base64::{Engine, engine::general_purpose::STANDARD};
use chausar_kernel::{Ms, SECOND};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

const WEBHOOK: [&str; 3] = ["webhook-id", "webhook-timestamp", "webhook-signature"];
const SVIX: [&str; 3] = ["svix-id", "svix-timestamp", "svix-signature"];

pub(super) fn present(h: &HeaderMap) -> bool {
    WEBHOOK[1..].iter().chain(&SVIX).any(|name| h.contains_key(*name))
}

pub(super) fn verify(secret: &str, h: &HeaderMap, body: &[u8], now: Ms) -> Result<String, Refusal> {
    let family = |names: [&str; 3]| names.iter().any(|name| h.contains_key(*name));
    let names = match (family(WEBHOOK), family(SVIX)) {
        (true, false) => WEBHOOK,
        (false, true) => SVIX,
        _ => return Err(Refusal::Wrong),
    };
    let one = |name: &str| {
        let mut values = h.get_all(name).iter();
        let value = values.next()?.to_str().ok()?;
        values.next().is_none().then_some(value)
    };
    let [Some(id), Some(time), Some(list)] = names.map(one) else { return Err(Refusal::Wrong) };
    if id.is_empty()
        || id.len() > 300
        || !id.bytes().all(|b| b.is_ascii_graphic() && !matches!(b, b'.' | b','))
        || time.len() > 12
        || !time.bytes().all(|b| b.is_ascii_digit())
        || list.len() > 4096
    {
        return Err(Refusal::Wrong);
    }
    let at = time.parse::<i64>().map_err(|_| Refusal::Wrong)?;
    if (now / SECOND).abs_diff(at) > (FRESH / SECOND) as u64 {
        return Err(Refusal::Old);
    }

    // Some senders use the supplied text literally. Standard SDKs decode whsec_ keys.
    let decoded =
        secret.strip_prefix("whsec_").and_then(|s| STANDARD.decode(s).ok()).filter(|k| k.len() >= 16);
    let mut verified = false;
    for key in std::iter::once(secret.as_bytes()).chain(decoded.as_deref()) {
        let mut mac = Hmac::<Sha256>::new_from_slice(key).map_err(|_| Refusal::Wrong)?;
        mac.update(id.as_bytes());
        mac.update(b".");
        mac.update(time.as_bytes());
        mac.update(b".");
        mac.update(body);
        // Compare all rotation candidates, even after a match.
        for entry in list.split_ascii_whitespace() {
            if let Some(tag) = entry.strip_prefix("v1,").and_then(|s| STANDARD.decode(s).ok()) {
                verified |= mac.clone().verify_slice(&tag).is_ok();
            }
        }
    }
    verified.then(|| id.to_owned()).ok_or(Refusal::Wrong)
}
