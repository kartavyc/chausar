//! Resolve only public service hints. The fixed DNS-over-HTTPS endpoint uses
//! the same guarded client on all platforms. No shell, system resolver API or
//! network request to a host supplied in a DNS answer.
use super::{Answer, Discovery, MailSuggestion, Request, Result, hostname};
use serde::Deserialize;
use std::time::Duration;

const DEADLINE: Duration = Duration::from_millis(1500);
const LIMIT: usize = 32 * 1024;
const SRV: u16 = 33;
const MX: u16 = 15;

#[derive(Deserialize)]
struct Response {
    #[serde(rename = "Status")]
    status: u32,
    #[serde(rename = "TC")]
    truncated: bool,
    #[serde(rename = "Question")]
    question: [Question; 1],
    #[serde(rename = "Answer", default)]
    answers: Vec<Record>,
}

#[derive(Deserialize)]
struct Question {
    name: String,
    #[serde(rename = "type")]
    kind: u16,
}

#[derive(Deserialize)]
struct Record {
    name: String,
    #[serde(rename = "type")]
    kind: u16,
    data: String,
}

fn name(raw: &str) -> &str {
    raw.strip_suffix('.').unwrap_or(raw)
}

fn records(bytes: &[u8], query: &str, kind: u16) -> Option<Vec<String>> {
    let response: Response = serde_json::from_slice(bytes).ok()?;
    let [question] = response.question;
    if response.status != 0
        || response.truncated
        || question.kind != kind
        || !name(&question.name).eq_ignore_ascii_case(query)
        || response.answers.len() > 64
    {
        return None;
    }
    // Some hosted domains delegate a service with CNAME. Follow only the
    // connected chain in this answer, never unrelated records or extra requests.
    let mut owner = query;
    for _ in 0..=8 {
        let mut aliases =
            response.answers.iter().filter(|r| r.kind == 5 && name(&r.name).eq_ignore_ascii_case(owner));
        let data: Vec<_> = response
            .answers
            .iter()
            .filter(|r| r.kind == kind && name(&r.name).eq_ignore_ascii_case(owner))
            .map(|r| r.data.clone())
            .collect();
        let Some(alias) = aliases.next() else { return Some(data) };
        if aliases.next().is_some() || !data.is_empty() {
            return None;
        }
        owner = name(&alias.data);
        let target = if let Some((label, _)) = query.split_once("._tcp.") {
            let (alias_label, rest) = owner.split_once('.')?;
            let (protocol, domain) = rest.split_once('.')?;
            if !label.eq_ignore_ascii_case(alias_label) || !protocol.eq_ignore_ascii_case("_tcp") {
                return None;
            }
            domain
        } else {
            owner
        };
        if owner.len() > 253 || hostname(target).is_none() {
            return None;
        }
    }
    None
}

fn number(field: &str) -> Option<u16> {
    if !field.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    field.parse().ok()
}

struct Target {
    priority: u16,
    weight: u16,
    host: String,
    port: u16,
}

#[derive(Default)]
struct Service {
    disabled: bool,
    targets: Vec<Target>,
}

fn service(records: &[String], port: u16) -> Service {
    let mut targets = Vec::new();
    for data in records {
        let mut fields = data.split_ascii_whitespace();
        let (Some(priority), Some(weight), Some(published), Some(target), None) = (
            fields.next().and_then(number),
            fields.next().and_then(number),
            fields.next().and_then(number),
            fields.next(),
            fields.next(),
        ) else {
            continue;
        };
        // RFC 6186: a root target explicitly disables this service, even in
        // the presence of other records. Never reinterpret a TLS port as STARTTLS.
        if target == "." {
            return Service { disabled: true, targets: vec![] };
        }
        if published == port
            && let Some(host) = hostname(name(target))
        {
            targets.push(Target { priority, weight, host, port });
        }
    }
    Service { disabled: false, targets }
}

// Use domain priority across services, preferring implicit TLS for ties.
// Only then apply RFC 2782 weights within that service and priority.
fn choose<'a>(
    implicit: &'a Service,
    starttls: &'a Service,
    draw: impl FnOnce(u32) -> u32,
) -> Option<&'a Target> {
    let best = |s: &Service| s.targets.iter().map(|t| t.priority).min();
    let (priority, service) = match (best(implicit), best(starttls)) {
        (None, None) => return None,
        (Some(a), Some(b)) if b < a => (b, starttls),
        (Some(a), _) => (a, implicit),
        (None, Some(b)) => (b, starttls),
    };
    let mut candidates: Vec<_> = service.targets.iter().filter(|t| t.priority == priority).collect();
    candidates.sort_by_key(|t| t.weight != 0);
    let total: u32 = candidates.iter().map(|t| u32::from(t.weight)).sum();
    if total == 0 {
        return candidates.get(draw(candidates.len() as u32 - 1) as usize).copied();
    }
    let ticket = draw(total);
    let mut sum = 0;
    candidates.into_iter().find(|t| {
        sum += u32::from(t.weight);
        sum >= ticket
    })
}

// Delivery hosts can be spam filters or backup relays. Use only the preferred
// tier and only as an index into Mozilla's directory, never as a login host.
// Some hosts have a different mailbox brand. Otherwise try the immediate
// parent only, without walking up arbitrary DNS suffixes.
fn provider(records: &[String], domain: &str) -> Option<String> {
    let mut exchanges = Vec::new();
    for data in records {
        let mut fields = data.split_ascii_whitespace();
        let preference = number(fields.next()?)?;
        let host = hostname(name(fields.next()?))?; // Also rejects null MX.
        if fields.next().is_some() {
            return None;
        }
        exchanges.push((preference, host));
    }
    let best = exchanges.iter().map(|(p, _)| *p).min()?;
    let mut selected = None;
    for (_, host) in exchanges.iter().filter(|(p, _)| *p == best) {
        let brand = match host.as_str() {
            "smtp.google.com"
            | "aspmx.l.google.com"
            | "alt1.aspmx.l.google.com"
            | "alt2.aspmx.l.google.com"
            | "alt3.aspmx.l.google.com"
            | "alt4.aspmx.l.google.com" => "gmail.com",
            "in1-smtp.messagingengine.com" | "in2-smtp.messagingengine.com" => "fastmail.com",
            _ => host.split_once('.')?.1,
        };
        if brand == domain || selected.is_some_and(|prior| prior != brand) {
            return None;
        }
        selected = Some(brand);
    }
    hostname(selected?)
}

impl<F, Fut> Discovery<'_, F>
where
    F: Fn(Request) -> Fut,
    Fut: Future<Output = Result<Answer>>,
{
    async fn query(&self, owner: &str, kind: u16) -> Result<Vec<String>> {
        if owner.len() > 253 {
            return Ok(vec![]);
        }
        let url = format!("https://dns.google/resolve?name={owner}&type={kind}&edns_client_subnet=0.0.0.0/0");
        Ok(self
            .read(&url, DEADLINE, LIMIT)
            .await?
            .and_then(|body| records(&body, owner, kind))
            .unwrap_or_default())
    }

    async fn srv(&self, domain: &str, label: &str, port: u16) -> Result<Service> {
        let records = self.query(&format!("_{label}._tcp.{domain}"), SRV).await?;
        Ok(service(&records, port))
    }

    pub(super) async fn lookup_dns(&self, domain: &str) -> Result<Option<MailSuggestion>> {
        let (imaps, imap, submissions, submission) = tokio::try_join!(
            self.srv(domain, "imaps", 993),
            self.srv(domain, "imap", 143),
            self.srv(domain, "submissions", 465),
            self.srv(domain, "submission", 587)
        )?;
        let draw = |max| rand::random_range(0..=max);
        if let (Some(incoming), Some(outgoing)) =
            (choose(&imaps, &imap, draw), choose(&submissions, &submission, draw))
        {
            return Ok(Some(MailSuggestion {
                source: format!("srv:{domain}"),
                imap_host: incoming.host.clone(),
                imap_port: incoming.port,
                smtp_host: outgoing.host.clone(),
                smtp_port: outgoing.port,
            }));
        }
        // Never fill half a pair with an unrelated provider's settings.
        if (imaps.disabled && imap.disabled) || (submissions.disabled && submission.disabled) {
            return Ok(None);
        }
        let Some(provider) = provider(&self.query(domain, MX).await?, domain) else { return Ok(None) };
        let Some(mut settings) = self.directory(&provider).await? else { return Ok(None) };
        let incoming = if settings.imap_port == 993 { imaps } else { imap };
        let outgoing = if settings.smtp_port == 465 { submissions } else { submission };
        if incoming.disabled || outgoing.disabled {
            return Ok(None);
        }
        settings.source = format!("mx:{provider}");
        Ok(Some(settings))
    }
}

#[cfg(test)]
mod tests;
