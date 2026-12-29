use super::*;
use chausar_kernel::{DAY, Money};
use std::collections::{BTreeMap, HashSet};

pub(super) fn pay(range: &Value, currency: &Value, period: &Value) -> Option<String> {
    let code = currency.as_str()?.trim().to_ascii_uppercase();
    let unit = period.as_str()?.trim();
    if unit.is_empty() || code.len() != 3 || !code.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let amount = |v: &Value| {
        let raw = v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string());
        let m = Money::parse(&raw, &code).ok()?;
        (m.minor > 0).then_some((m, raw))
    };
    let min = range.get("min").unwrap_or(&range["minValue"]);
    let max = range.get("max").unwrap_or(&range["maxValue"]);
    let quoted = match (min.is_null(), max.is_null()) {
        (false, false) => {
            let (lo, a) = amount(min)?;
            let (hi, b) = amount(max)?;
            if lo.minor > hi.minor {
                return None;
            }
            format!("{a} to {b}")
        }
        (false, true) => format!("from {}", amount(min)?.1),
        (true, false) => format!("up to {}", amount(max)?.1),
        _ => amount(&range["value"])?.1,
    };
    Some(format!("{quoted} {code} ({unit})"))
}

pub fn deadline(v: &Value) -> Option<i64> {
    let s = v.as_str()?.trim();
    let at = date(s)?;
    // A date without a time includes that calendar day.
    if s.len() == 10 { at.checked_add(DAY - 1) } else { Some(at) }
}

fn exclude(p: &Posting, i: &List, now: i64) -> Option<&'static str> {
    if p.closed || p.valid_through.is_some_and(|at| at < now) {
        return Some("closed");
    }
    let Some(at) = p.posted_at else { return Some("undated") };
    if at > now || at < now.saturating_sub(i64::from(i.max_age_days.unwrap_or(60)) * DAY) {
        return Some("outside_window");
    }
    if p.title.trim().is_empty()
        || p.external_id.trim().is_empty()
        || p.external_id == "null"
        || !url::Url::parse(&p.url).is_ok_and(|u| {
            matches!(u.scheme(), "http" | "https")
                && u.host_str().is_some()
                && u.username().is_empty()
                && u.password().is_none()
        })
    {
        return Some("invalid");
    }
    if i.freelance_only && p.contract_evidence.is_none() {
        return Some("contract_unconfirmed");
    }
    if i.worldwide_remote_only && !p.worldwide_remote {
        return Some("worldwide_unconfirmed");
    }
    if let Some(s) = &i.search {
        let hay = format!("{} {}", p.title, p.location.as_deref().unwrap_or_default()).to_lowercase();
        if !s.to_lowercase().split_whitespace().all(|w| hay.contains(w)) {
            return Some("search");
        }
    }
    None
}

pub(super) fn report(all: Vec<Posting>, complete: bool, i: &List, now: i64) -> Value {
    let seen = all.len();
    let mut reasons = BTreeMap::<_, usize>::new();
    let mut ids = HashSet::new();
    let mut kept = Vec::new();
    for mut p in all {
        let body = p.description.as_deref().unwrap_or_default();
        p.contract_evidence =
            evidence::contract_quote(p.employment_type.as_deref(), &p.title, body).map(str::to_owned);
        p.worldwide_remote = evidence::worldwide(
            p.remote,
            p.applicant_locations.as_deref().or(p.location.as_deref()).unwrap_or(""),
            &p.title,
            body,
        );
        if let Some(reason) = exclude(&p, i, now) {
            *reasons.entry(reason).or_default() += 1;
        } else if ids.insert(p.external_id.clone()) {
            kept.push(p);
        } else {
            *reasons.entry("duplicate").or_default() += 1;
        }
    }
    kept.sort_by_key(|p| std::cmp::Reverse(p.posted_at));
    let matched = kept.len();
    kept.truncate(i.limit.unwrap_or(500).min(5000));
    json!({"postings": kept, "seen": seen, "matched": matched, "skipped": seen - kept.len(),
        "excluded": reasons, "truncated": matched > kept.len(), "complete": complete,
        "checked_at": now, "untrusted": true})
}

/// Workday shows "Posted Today", "Posted Yesterday", "Posted 3 Days Ago", "Posted 30+ Days Ago".
pub(super) fn workday_age(s: &str, now: i64) -> Option<i64> {
    let l = s.to_lowercase();
    let days = if l == "posted today" {
        0
    } else if l == "posted yesterday" {
        1
    } else {
        let raw = l.strip_prefix("posted ")?;
        let (n, unit) = raw.split_once(' ')?;
        if !matches!(unit, "day ago" | "days ago") {
            return None;
        }
        n.parse::<i64>().ok().filter(|n| *n >= 0)?
    };
    now.checked_sub(days.checked_mul(86_400_000)?)
}

pub(super) fn date(s: &str) -> Option<i64> {
    rfc3339(s)
        .or_else(|| {
            chrono::NaiveDateTime::parse_from_str(s.strip_suffix(" UTC")?, "%Y-%m-%d %H:%M:%S")
                .ok()
                .map(|d| d.and_utc().timestamp_millis())
        })
        .or_else(|| {
            chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S")
                .ok()
                .map(|d| d.and_utc().timestamp_millis())
        })
        .or_else(|| {
            chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d")
                .ok()
                .map(|d| d.and_hms_opt(0, 0, 0).unwrap_or_default().and_utc().timestamp_millis())
        })
}

/// schema.org JobPosting objects in a page's JSON-LD blocks.
pub fn jsonld(html: &str, page: &str) -> Vec<Posting> {
    let doc = scraper::Html::parse_document(html);
    let Ok(sel) = scraper::Selector::parse("script[type='application/ld+json']") else { return vec![] };
    let mut found = Vec::new();
    fn walk(v: &Value, out: &mut Vec<Value>) {
        match v {
            Value::Array(a) => a.iter().for_each(|x| walk(x, out)),
            Value::Object(o) => {
                if v["@type"] == "JobPosting"
                    || v["@type"].as_array().is_some_and(|a| a.iter().any(|t| t == "JobPosting"))
                {
                    out.push(v.clone());
                }
                for k in ["@graph", "itemListElement", "item", "mainEntity"] {
                    if let Some(g) = o.get(k) {
                        walk(g, out);
                    }
                }
            }
            _ => {}
        }
    }
    for s in doc.select(&sel) {
        if let Ok(v) = serde_json::from_str::<Value>(&s.text().collect::<String>()) {
            walk(&v, &mut found);
        }
    }
    found
        .iter()
        .map(|j| {
            let addr = j.pointer("/jobLocation/address").or(j.pointer("/jobLocation/0/address"));
            Posting {
                source: "jsonld".into(),
                company: j
                    .pointer("/hiringOrganization/name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .into(),
                external_id: j
                    .pointer("/identifier/value")
                    .map(|v| v.to_string().trim_matches('"').to_string())
                    .or(j["url"].as_str().map(str::to_string))
                    .unwrap_or_else(|| j["title"].as_str().unwrap_or_default().into()),
                title: j["title"].as_str().unwrap_or_default().into(),
                location: addr
                    .and_then(|a| a["addressLocality"].as_str().or(a["addressCountry"].as_str()))
                    .map(str::to_string),
                remote: j["jobLocationType"].as_str().is_some_and(|t| t.eq_ignore_ascii_case("telecommute")),
                department: None,
                url: url::Url::parse(page)
                    .ok()
                    .and_then(|base| base.join(j["url"].as_str().unwrap_or(page)).ok())
                    .map(String::from)
                    .unwrap_or_default(),
                posted_at: j["datePosted"].as_str().and_then(date),
                description: j["description"].as_str().map(html_text),
                compensation: pay(
                    &j["baseSalary"]["value"],
                    &j["baseSalary"]["currency"],
                    &j["baseSalary"]["value"]["unitText"],
                ),
                employment_type: evidence::labels(&j["employmentType"]),
                applicant_locations: evidence::labels(&j["applicantLocationRequirements"]),
                valid_through: deadline(&j["validThrough"]),
                ..Default::default()
            }
        })
        .collect()
}
