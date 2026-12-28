//! Only the latest native response on this client. Never save headers, request
//! contents or keys. A restart, a replacement or an incomplete response starts cold.
use super::{Api, Kind};
use chausar_kernel::{MINUTE, Ms};
use reqwest::header::HeaderMap;
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
pub(super) struct Latest(Arc<Mutex<Option<Reading>>>);

struct Reading {
    workspace: String,
    model: String,
    at: Ms,
    until: Ms,
    remaining: u16,
}

impl Latest {
    pub(super) fn remaining(&self, workspace: &str, model: &str, now: Ms) -> Option<u16> {
        let saved = self.0.lock().ok()?;
        let r = saved.as_ref()?;
        (workspace == r.workspace && model == r.model && (r.at..r.until).contains(&now))
            .then_some(r.remaining)
    }
}

impl Api {
    pub(super) fn reports_quota(&self) -> bool {
        self.official && matches!(self.kind, Kind::OpenAi | Kind::Anthropic)
    }

    pub(super) fn observe_quota(&self, model: &str, headers: &HeaderMap, at: Ms) {
        if !self.reports_quota() {
            return;
        }
        let Some(workspace) = &self.workspace else { return };
        let Ok(mut saved) = self.quota.0.lock() else { return };
        *saved = limits(self.kind, headers, at).map(|(remaining, until)| Reading {
            workspace: workspace.clone(),
            model: model.into(),
            at,
            until,
            remaining,
        });
    }
}

/// Compare the tightest window in basis points. Never infer a reset from
/// usage alone or keep a reading beyond the first reset.
fn limits(kind: Kind, headers: &HeaderMap, at: Ms) -> Option<(u16, Ms)> {
    let read = |name: &str| {
        let mut entries = headers.get_all(name).iter();
        let value = entries.next()?.to_str().ok()?;
        entries.next().is_none().then_some(value)
    };
    let mut remaining = 10_000;
    let mut until = at.checked_add(MINUTE)?;
    let windows = match kind {
        Kind::OpenAi => &["requests", "tokens"][..],
        Kind::Anthropic
            if headers.keys().any(|h| {
                h.as_str().starts_with("anthropic-ratelimit-input-tokens-")
                    || h.as_str().starts_with("anthropic-ratelimit-output-tokens-")
            }) =>
        {
            &["requests", "input-tokens", "output-tokens"][..]
        }
        Kind::Anthropic => &["requests", "tokens"][..],
        _ => return None,
    };
    for window in windows {
        let field = |key: &str| match kind {
            Kind::OpenAi => read(&format!("x-ratelimit-{key}-{window}")),
            _ => read(&format!("anthropic-ratelimit-{window}-{key}")),
        };
        let limit = field("limit")?.parse::<u64>().ok()?;
        let left = field("remaining")?.parse::<u64>().ok()?;
        if limit == 0 || left > limit {
            return None;
        }
        let reset = field("reset")?;
        let end = match kind {
            Kind::OpenAi => at.checked_add(duration_ms(reset)?)?,
            _ => chrono::DateTime::parse_from_rfc3339(reset).ok()?.timestamp_millis(),
        };
        if end <= at {
            return None;
        }
        until = until.min(end);
        remaining = remaining.min((left.checked_mul(10_000)? / limit) as u16);
    }
    Some((remaining, until))
}

// OpenAI uses compact durations such as 1m2.5s or 250ms.
fn duration_ms(mut text: &str) -> Option<Ms> {
    let mut total = 0;
    for (suffix, scale) in [("d", 86_400_000), ("h", 3_600_000), ("m", 60_000), ("s", 1_000), ("ms", 1)] {
        let end = text.find(|c: char| !c.is_ascii_digit() && c != '.')?;
        let (number, rest) = text.split_at(end);
        if suffix == "m" && rest.starts_with("ms") {
            continue;
        }
        let Some(tail) = rest.strip_prefix(suffix) else { continue };
        let value = number.parse::<f64>().ok()? * f64::from(scale);
        if !value.is_finite() || value > 86_400_000.0 {
            return None;
        }
        total += value.floor() as Ms;
        text = tail;
        if text.is_empty() {
            return Some(total);
        }
    }
    None
}

#[cfg(test)]
mod tests;
