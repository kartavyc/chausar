//! One rule for every saved secret that leaves Chausar: a key, token, password or client secret goes
//! only over an encrypted address (`https://`), or over plain `http://` to this computer itself
//! (`localhost`, `127.0.0.1`, `::1`). Nothing else: not another machine on the owner's network,
//! not after a redirect, not when the address was changed after the secret was saved.
//!
//! Every place that sends one asks here at the moment of sending, with the address it is about to
//! use: connectors and their sign-in, MCP servers reached by address, model providers, and
//! `workflows.http` (which is also how webhooks go out).

use crate::Url;
use chausar_kernel::{Code, Error, Result};
use std::net::IpAddr;

/// This computer itself, by name or by address.
pub fn this_computer(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(d)) => d.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(a)) => IpAddr::V4(a).is_loopback(),
        Some(url::Host::Ipv6(a)) => a.is_loopback(),
        None => false,
    }
}

/// Whether a saved secret may be sent to this address. Refused with a sentence for the owner.
pub fn may_carry(url: &Url) -> Result<()> {
    let host = url.host_str().unwrap_or_default().trim_matches(['[', ']']).to_string();
    match url.scheme() {
        "https" => Ok(()),
        "http" if this_computer(url) => Ok(()),
        "http" => Err(Error::new(
            Code::Denied,
            format!(
                "A saved key is never sent to {host} over plain http, where anyone on the way could read it."
            ),
        )
        .recovery("Use its https:// address. Plain http is only for this computer itself.")
        .data(serde_json::json!({"host": host, "unencrypted": true}))),
        _ => Err(Error::invalid("A saved key is only sent to an https:// address.")
            .recovery("Use its https:// address. Plain http is only for this computer itself.")),
    }
}

/// The same for an address as text, as it was typed or stored.
pub fn may_carry_text(text: &str) -> Result<()> {
    let url = Url::parse(text.trim()).map_err(|_| {
        Error::invalid("That is not a web address.").recovery("It should start with https://.")
    })?;
    may_carry(&url)
}

/// Redirects for a client that carries a saved secret: at most five, each one on the same site
/// as the one before and allowed to carry it, or none at all.
pub fn redirects() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|a| {
        let same = a.previous().last().is_some_and(|f| f.origin() == a.url().origin());
        if same && a.previous().len() < 5 && may_carry(a.url()).is_ok() { a.follow() } else { a.stop() }
    })
}
