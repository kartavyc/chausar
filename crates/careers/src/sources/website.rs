//! Careers pages that describe their jobs with schema.org JobPosting. Reads the page, then the job
//! pages it links to on the same site.

use super::adapters::{Posting, Reading, yearly};
use super::fetch::{ReadError, Reader, origin, same_site};
use crate::text::{self, pat};
use crate::time;
use chausar_connect::adapters::jobboards::{
    deadline,
    evidence::{labels, with_employment},
};
use serde_json::Value;
use std::collections::BTreeSet;

const MAX_PAGES: usize = 25;
pat!(LD, r#"(?is)<script[^>]+type\s*=\s*["']?application/ld\+json["']?[^>]*>(.*?)</script>"#);
pat!(LINK, r#"(?i)<a\s[^>]*href\s*=\s*["']([^"'#]+)"#);
pat!(JOBISH, r"(?i)/(?:jobs?|careers?|openings?|positions?|vacanc(?:y|ies)|roles?|o)/[^/?]+");

pub async fn read(r: &Reader, home: &str) -> Result<Reading, ReadError> {
    let first = r.ok(home).await?;
    let site = origin(&first.url).ok_or_else(|| ReadError::Refused("That is not a web address.".into()))?;
    let closed = r.off_limits(&site).await;
    let allowed = |u: &str| {
        let path = u.strip_prefix(&site).unwrap_or("/");
        !closed.iter().any(|c| path.starts_with(c.as_str()))
    };
    if !allowed(&first.url) {
        return Err(ReadError::Refused(
            "The site asks automated readers to stay out of its careers page.".into(),
        ));
    }
    let mut out = Reading {
        page: first.url.clone(),
        postings: postings(&first.body, &first.url),
        pages: 1,
        complete: true,
    };
    let links = links(&first.body, &first.url);
    let want: Vec<_> = links.iter().filter(|l| allowed(l)).collect();
    for l in want.iter().take(MAX_PAGES) {
        match r.ok(l).await {
            Ok(p) => out.postings.extend(postings(&p.body, &p.url)),
            Err(ReadError::HumanCheck) => return Err(ReadError::HumanCheck),
            // One broken link must not close the jobs behind it.
            Err(_) => out.complete = false,
        }
        out.pages += 1;
    }
    out.complete &= want.len() <= MAX_PAGES;
    if out.postings.is_empty() {
        return Err(ReadError::Shape("the page does not describe its jobs in a form we can read".into()));
    }
    let mut seen = BTreeSet::new();
    out.postings.retain(|p| seen.insert((p.url.clone(), p.title.clone())));
    Ok(out)
}

fn links(html: &str, at: &str) -> BTreeSet<String> {
    let Ok(base) = reqwest::Url::parse(at) else { return BTreeSet::new() };
    LINK.captures_iter(html)
        .filter_map(|m| base.join(&text::unescape(&m[1])).ok())
        .filter(|u| same_site(u.as_str(), at) && JOBISH.is_match(u.path()) && u.as_str() != at)
        .map(Into::into)
        .collect()
}

/// Every JobPosting in a page, wherever it is nested.
pub fn postings(html: &str, at: &str) -> Vec<Posting> {
    let mut found = vec![];
    for m in LD.captures_iter(html) {
        // Sites paste raw line breaks into strings, which strict JSON refuses.
        let raw = m[1].trim().trim_start_matches("<!--").trim_end_matches("-->");
        if let Ok(v) = serde_json::from_str::<Value>(raw)
            .or_else(|_| serde_json::from_str(&raw.replace(['\n', '\r', '\t'], " ")))
        {
            walk(&v, &mut found);
        }
    }
    found.into_iter().filter_map(|j| posting(&j, at)).collect()
}
fn walk(v: &Value, out: &mut Vec<Value>) {
    match v {
        Value::Array(a) => a.iter().for_each(|x| walk(x, out)),
        Value::Object(o) => {
            let is = |t: &Value| {
                t == "JobPosting" || t.as_array().is_some_and(|a| a.iter().any(|x| x == "JobPosting"))
            };
            if o.get("@type").is_some_and(is) {
                out.push(v.clone());
            } else {
                ["@graph", "itemListElement", "item", "mainEntity"]
                    .iter()
                    .filter_map(|k| o.get(*k))
                    .for_each(|x| walk(x, out));
            }
        }
        _ => {}
    }
}
fn first(v: &Value) -> &Value {
    v.as_array().and_then(|a| a.first()).unwrap_or(v)
}
fn posting(j: &Value, at: &str) -> Option<Posting> {
    let title = text::unescape(j["title"].as_str().or(j["name"].as_str())?.trim());
    let url = j["url"]
        .as_str()
        .and_then(|u| reqwest::Url::parse(at).ok()?.join(u).ok())
        .map_or_else(|| at.to_string(), Into::into);
    let place = &first(&j["jobLocation"])["address"];
    let city = place["addressLocality"]
        .as_str()
        .or(place["addressRegion"].as_str())
        .or(place.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let remote = j["jobLocationType"].as_str().is_some_and(|t| t.eq_ignore_ascii_case("telecommute"));
    let pay = first(&j["baseSalary"]);
    let range = &pay["value"];
    Some(Posting {
        city: if remote { labels(&j["applicantLocationRequirements"]).unwrap_or(city) } else { city },
        remote: text::remote_of(&title, None, Some(remote)),
        url,
        external_id: None,
        posted_at: time::parse(&j["datePosted"]),
        text: with_employment(
            &j["employmentType"],
            text::strip_html(j["description"].as_str().unwrap_or("")),
        ),
        valid_through: deadline(&j["validThrough"]),
        salary: yearly(
            range.get("minValue").or_else(|| range.get("value")).unwrap_or(&Value::Null),
            range.get("maxValue").or_else(|| range.get("value")).unwrap_or(&Value::Null),
            pay["currency"].as_str().unwrap_or(""),
            range["unitText"].as_str().unwrap_or(""),
        ),
        field: j["occupationalCategory"].as_str().map(Into::into),
        detail: None,
        title,
    })
}
