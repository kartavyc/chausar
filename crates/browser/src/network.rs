//! A fixed proxy for the page requests of a new, isolated Chrome profile.
//! The host owner supplies one trusted endpoint. The engine never takes a
//! list of fallbacks, arbitrary switches, PAC scripts or embedded credentials.
use chausar_kernel::{Actor, Code, Ctx, Effect, Error, Op, Result, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::net::IpAddr;
use url::{Host, Url};

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NetworkProfile {
    name: String,
    proxy: String,
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::new(Effect::Admin, "browser.profile_network", "Create a browser profile on a company network")
            .ui_only(),
        |c: Ctx, i: NetworkProfile| async move {
            if !matches!(c.actor, Actor::Owner) || c.is_paired() {
                return Err(Error::new(
                    Code::Denied,
                    "Set up a company network on the computer hosting Chausar.",
                ));
            }
            let proxy = verified(&i.proxy)?;
            crate::ops::create_profile(&c, &i.name, true, Some(&proxy))
        },
    );
}

fn bad() -> Error {
    Error::invalid("Enter one HTTPS proxy address without a login, path or extra settings.")
        .recovery("Use the address your network administrator gave you. A local proxy on this computer can also use HTTP.")
}

/// Parse, validate and reconstruct a single endpoint. Reject ambiguous shorthand,
/// including user info and characters Chromium treats as rule separators.
pub fn verified(raw: &str) -> Result<String> {
    let raw = raw.trim();
    let base = raw.strip_prefix("https://").or_else(|| raw.strip_prefix("http://")).ok_or_else(bad)?;
    let authority = base.strip_suffix('/').unwrap_or(base);
    if raw.len() > 512
        || authority.is_empty()
        || authority.ends_with(':')
        || !authority.bytes().all(|b| b.is_ascii_alphanumeric() || b".-:[]".contains(&b))
    {
        return Err(bad());
    }
    let u = Url::parse(raw).map_err(|_| bad())?;
    let host = u.host().ok_or_else(bad)?;
    let loopback = match host {
        Host::Domain(name) => {
            if name.split('.').any(|part| {
                part.is_empty() || part.len() > 63 || part.starts_with('-') || part.ends_with('-')
            }) {
                return Err(bad());
            }
            false
        }
        Host::Ipv4(ip) => IpAddr::V4(ip).is_loopback(),
        Host::Ipv6(ip) => IpAddr::V6(ip).is_loopback(),
    };
    if u.scheme() != "https" && !loopback {
        return Err(bad());
    }
    let port = u.port_or_known_default().filter(|p| *p > 0).ok_or_else(bad)?;
    let canonical = format!("{host}:{port}");
    if !authority.eq_ignore_ascii_case(&canonical) && !authority.eq_ignore_ascii_case(&host.to_string()) {
        return Err(bad());
    }
    Ok(format!("{}://{}", u.scheme(), canonical))
}

pub fn failed(e: &str) -> bool {
    e.contains("ERR_PROXY_")
        || e.contains("ERR_TUNNEL_CONNECTION_FAILED")
        || e.contains("ERR_NO_SUPPORTED_PROXIES")
}
pub fn unavailable() -> Error {
    Error::unavailable("This browser profile could not reach its company network.").recovery(
        "Check the proxy connection, then reopen the page. Chausar will not switch to a direct connection.",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_one_unambiguous_endpoint() {
        for invalid in [
            "",
            "https://",
            "http://example.org",
            "https://example.org:0",
            "https://example.org:8000,direct://",
            "https://a;direct://",
            "https://a?b",
            "https://a/b",
            "https://a/../",
            "https://a#b",
            "https://user:password@a",
            "https://@a",
            "https://a\nb",
            "direct://",
            "http://127.1:8800",
            "https://a:080",
            "https://a:",
            "https://a:99999",
        ] {
            assert!(verified(invalid).is_err(), "{invalid:?}");
        }
        assert_eq!(verified("https://Office.example/").unwrap(), "https://office.example:443");
        assert_eq!(verified("http://[::1]:9080").unwrap(), "http://[::1]:9080");
    }
}
