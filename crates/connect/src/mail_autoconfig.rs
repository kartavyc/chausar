//! An owner can ask for public setup hints while signing in. No mailbox login,
//! probing the returned servers, secret access or change to the connection.
use crate::connection::{self, ConnectionState};
use crate::removal::Review;
use chausar_files::documents::xml::Element;
use chausar_kernel::{Ctx, Effect, Error, Op, Result, Setup, address};
use chausar_net::{Answer, Guard, Request, Url};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::time::Duration;

const DEADLINE: Duration = Duration::from_secs(5);
const LIMIT: usize = 128 * 1024;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MailLookup {
    connection_id: String,
    /// The installation revision supplied by connections.get.
    review: String,
    domain: String,
}

#[derive(Serialize, JsonSchema, Debug)]
struct MailSuggestion {
    source: String,
    imap_host: String,
    imap_port: u16,
    smtp_host: String,
    smtp_port: u16,
}

fn hostname(raw: &str) -> Option<String> {
    // Reject URL syntax, alternate IP representations and local DNS suffixes.
    // Require the exact ASCII name the owner sees, including any punycode.
    if raw.len() > 253 || !raw.is_ascii() {
        return None;
    }
    let name = address::domain(raw).ok()?;
    if !name.eq_ignore_ascii_case(raw)
        || matches!(name.rsplit('.').next()?, "localhost" | "local" | "internal" | "lan" | "onion" | "home")
        || name.ends_with(".home.arpa")
        || !matches!(url::Host::parse(&name).ok()?, url::Host::Domain(_))
    {
        return None;
    }
    Some(name)
}

fn server(provider: &Element, tag: &str, protocol: &str) -> Option<(String, u16)> {
    provider.children.iter().find_map(|node| {
        if node.name != tag || !node.attributes.iter().any(|(k, v)| k == "type" && v == protocol) {
            return None;
        }
        let field = |key: &str| {
            let mut values = node.children.iter().filter(|child| child.name == key);
            let value = values.next()?.leaf()?;
            values.next().is_none().then_some(value)
        };
        let host = hostname(field("hostname")?)?;
        let port = field("port")?.parse().ok()?;
        // The mail adapter uses implicit TLS on 993 and 465 and requires
        // STARTTLS otherwise. Never reinterpret the published security mode.
        match (protocol, port, field("socketType")?) {
            ("imap", 993, "SSL")
            | ("smtp", 465, "SSL")
            | ("imap", 143, "STARTTLS")
            | ("smtp", 587, "STARTTLS") => Some((host, port)),
            _ => None,
        }
    })
}

fn parse(bytes: &[u8], domain: &str, source: &str) -> Option<MailSuggestion> {
    let root = Element::parse(bytes)?;
    if root.name != "clientConfig" {
        return None;
    }
    // Never combine entries from different providers or different documents.
    root.children.iter().find_map(|p| {
        if p.name != "emailProvider"
            || !p.children.iter().any(|item| {
                item.name == "domain" && item.leaf().is_some_and(|d| d.eq_ignore_ascii_case(domain))
            })
        {
            return None;
        }
        let (imap_host, imap_port) = server(p, "incomingServer", "imap")?;
        let (smtp_host, smtp_port) = server(p, "outgoingServer", "smtp")?;
        Some(MailSuggestion { source: source.into(), imap_host, imap_port, smtp_host, smtp_port })
    })
}

fn check(ctx: &Ctx, input: &MailLookup) -> Result<()> {
    ctx.read(|db| {
        let snapshot = db.unchecked_transaction()?;
        let review = Review::require(ctx, &snapshot)?;
        let row = connection::get(&snapshot, ctx.workspace()?, &input.connection_id)?;
        if row.connector != "mail"
            || row.state != ConnectionState::SigningIn
            || row.config["plain"] == true
            || row.orphaned
            || row.account.as_ref().is_some_and(|a| {
                a.email
                    .as_deref()
                    .unwrap_or(&a.id)
                    .rsplit_once('@')
                    .is_none_or(|(_, domain)| !domain.eq_ignore_ascii_case(&input.domain))
            })
            || review.connection(&row)? != input.review
        {
            return Err(Error::conflict("This connection changed during the check. Review it again."));
        }
        Ok(())
    })
}

async fn lookup<F: Future<Output = Result<Answer>>>(
    ctx: &Ctx,
    input: MailLookup,
    fetch: impl Fn(Request) -> F,
) -> Result<Option<MailSuggestion>> {
    let domain =
        hostname(&input.domain).ok_or_else(|| Error::invalid("Check the mail server sign-in details."))?;
    // Only disclose the domain to the directory if both first-party locations fail.
    for path in [
        format!("https://autoconfig.{domain}/mail/config-v1.1.xml"),
        format!("https://{domain}/.well-known/autoconfig/mail/config-v1.1.xml"),
        format!("https://autoconfig.thunderbird.net/v1.1/{domain}"),
    ] {
        check(ctx, &input)?;
        let Ok(url) = Url::parse(&path) else { continue };
        let mut request = Request::get(url.clone());
        request.timeout = DEADLINE;
        request.max_bytes = LIMIT;
        // The outer deadline also covers DNS and all same-origin redirects.
        if let Ok(Ok(answer)) = tokio::time::timeout(DEADLINE, fetch(request)).await
            && answer.status == 200
            && answer.url.origin() == url.origin()
            && let Some(suggestion) = parse(&answer.body, &domain, url.host_str().unwrap_or_default())
        {
            check(ctx, &input)?;
            return Ok(Some(suggestion));
        }
    }
    Ok(None)
}

pub(crate) fn register(s: &mut Setup) {
    s.ops.add(
        Op::new(Effect::Fetch, "connections.mail_autoconfig", "Find mail servers").ui_only().owner_only(),
        |ctx: Ctx, input: MailLookup| async move {
            lookup(&ctx, input, |request| async move {
                chausar_net::send_same_origin(request, &Guard::default()).await
            })
            .await
        },
    );
}

#[cfg(test)]
mod tests;
