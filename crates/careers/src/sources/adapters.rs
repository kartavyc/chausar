//! One reader per job board. Each turns a board's own format into the same `Posting`, and says
//! whether it saw the whole list, because only a complete list may close a role.

use super::fetch::{ReadError, Reader};
use super::website;
use crate::{text, time};
use chausar_connect::adapters::jobboards::{deadline, evidence::with_employment};
use chausar_kernel::{Money, Ms};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Platform {
    Greenhouse,
    Lever,
    Ashby,
    Smartrecruiters,
    Workable,
    Recruitee,
    /// Any careers page that marks up its jobs with schema.org JobPosting.
    Website,
    /// Found somewhere else, such as a search. Not read on a schedule.
    Other,
}
impl Platform {
    /// Boards that list every open job, so a job missing from them is closed.
    pub fn is_board(self) -> bool {
        !matches!(self, Platform::Website | Platform::Other)
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Platform::Greenhouse => "greenhouse",
            Platform::Lever => "lever",
            Platform::Ashby => "ashby",
            Platform::Smartrecruiters => "smartrecruiters",
            Platform::Workable => "workable",
            Platform::Recruitee => "recruitee",
            Platform::Website => "website",
            Platform::Other => "other",
        }
    }
}

/// Where each board's public API lives. Tests point these at a server on this machine.
#[derive(Debug, Clone)]
pub struct Bases {
    pub greenhouse: String,
    pub lever: String,
    pub ashby: String,
    pub smartrecruiters: String,
    pub workable: String,
    /// `{slug}` is replaced.
    pub recruitee: String,
    /// Allow addresses on this machine. Tests only.
    pub local: bool,
}
impl Default for Bases {
    fn default() -> Self {
        // A debug build can be pointed at job boards on this computer, to walk a running engine
        // through a week (`tests/engine/week.py`). A release build always reads the real ones.
        if cfg!(debug_assertions)
            && let Some(at) = std::env::var("CHAUSAR_CAREERS_BOARDS_AT").ok().filter(|a| !a.is_empty())
        {
            return Bases::all_at(&at);
        }
        Bases {
            greenhouse: "https://boards-api.greenhouse.io".into(),
            lever: "https://api.lever.co".into(),
            ashby: "https://api.ashbyhq.com".into(),
            smartrecruiters: "https://api.smartrecruiters.com".into(),
            workable: "https://apply.workable.com".into(),
            recruitee: "https://{slug}.recruitee.com".into(),
            local: false,
        }
    }
}
impl Bases {
    pub fn all_at(base: &str) -> Self {
        let b = |p: &str| format!("{base}/{p}");
        Bases {
            greenhouse: b("greenhouse"),
            lever: b("lever"),
            ashby: b("ashby"),
            smartrecruiters: b("sr"),
            workable: b("workable"),
            recruitee: b("recruitee/{slug}"),
            local: true,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Posting {
    pub title: String,
    pub city: String,
    pub remote: Option<&'static str>,
    pub url: String,
    pub external_id: Option<String>,
    pub posted_at: Option<Ms>,
    pub valid_through: Option<Ms>,
    pub text: String,
    /// Yearly, in the currency's smallest unit.
    pub salary: Option<AnnualPay>,
    pub field: Option<String>,
    /// The board's id, when the text needs a second request.
    pub detail: Option<String>,
}
impl Posting {
    pub fn has_url(&self) -> bool {
        chausar_net::Url::parse(&self.url).is_ok_and(|url| {
            matches!(url.scheme(), "http" | "https")
                && url.host_str().is_some()
                && url.username().is_empty()
                && url.password().is_none()
        })
    }
}
#[derive(Debug, Default)]
pub struct Reading {
    /// The first page or endpoint that supplied the list.
    pub page: String,
    pub postings: Vec<Posting>,
    pub pages: u32,
    /// The whole list was read.
    pub complete: bool,
}

/// Recognise a board from any of its addresses.
pub fn detect(url: &str) -> Option<(Platform, String)> {
    let host = text::domain(url);
    let path = url.split_once("://").map_or(url, |x| x.1).split_once('/').map_or("", |x| x.1);
    let path = path.split(['?', '#']).next()?;
    let mut parts = path.split('/').filter(|p| !p.is_empty());
    let mut first = || parts.next().map(str::to_string);
    let found = |p, s: Option<String>| s.filter(|s| !s.is_empty()).map(|s| (p, s));
    match host.as_str() {
        "boards.greenhouse.io" | "job-boards.greenhouse.io" | "job-boards.eu.greenhouse.io" => {
            match first() {
                Some(s) if s == "embed" => url
                    .split_once('?')
                    .and_then(|(_, query)| {
                        query.split('#').next()?.split('&').find_map(|p| p.strip_prefix("for="))
                    })
                    .and_then(|name| found(Platform::Greenhouse, Some(name.into()))),
                s => found(Platform::Greenhouse, s),
            }
        }
        "boards-api.greenhouse.io" => {
            found(Platform::Greenhouse, path.strip_prefix("v1/boards/")?.split('/').next().map(Into::into))
        }
        "jobs.lever.co" => found(Platform::Lever, first()),
        "jobs.ashbyhq.com" => found(Platform::Ashby, first()),
        "jobs.smartrecruiters.com" | "careers.smartrecruiters.com" => {
            found(Platform::Smartrecruiters, first())
        }
        "apply.workable.com" => found(Platform::Workable, first().filter(|s| s != "j")),
        h if h.ends_with(".recruitee.com") => {
            found(Platform::Recruitee, h.strip_suffix(".recruitee.com").map(Into::into))
        }
        h if h.ends_with(".workable.com") => {
            found(Platform::Workable, h.strip_suffix(".workable.com").map(Into::into))
        }
        _ => None,
    }
}
/// Whether this could be what an employer is called on a board. Boards give out short names, so a
/// sentence, an email address or a long number is not one.
pub fn is_name(slug: &str) -> bool {
    let s = slug.replace("%20", "-");
    let words = s.split(['-', '_', '.']).filter(|w| !w.is_empty()).count();
    s.len() <= 40
        && (1..=4).contains(&words)
        && s.chars().filter(char::is_ascii_digit).count() <= 6
        && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
}
fn safe(slug: &str) -> Result<&str, ReadError> {
    if !slug.is_empty()
        && slug.len() <= 100
        && slug.chars().all(|c| c.is_ascii_alphanumeric() || "-_.%".contains(c))
    {
        Ok(slug)
    } else {
        Err(ReadError::Refused("That board name does not look right.".into()))
    }
}

pub async fn read(r: &Reader, b: &Bases, platform: Platform, slug: &str) -> Result<Reading, ReadError> {
    match platform {
        Platform::Greenhouse => greenhouse(r, &b.greenhouse, safe(slug)?).await,
        Platform::Lever => lever(r, &b.lever, safe(slug)?).await,
        Platform::Ashby => ashby(r, &b.ashby, safe(slug)?).await,
        Platform::Smartrecruiters => smart(r, &b.smartrecruiters, safe(slug)?).await,
        Platform::Workable => workable(r, &b.workable, safe(slug)?).await,
        Platform::Recruitee => recruitee(r, &b.recruitee.replace("{slug}", safe(slug)?)).await,
        Platform::Website => website::read(r, slug).await,
        Platform::Other => Ok(Reading::default()),
    }
}

fn list<'a>(v: &'a Value, key: &str) -> Result<&'a Vec<Value>, ReadError> {
    if key.is_empty() { v.as_array() } else { v[key].as_array() }
        .ok_or_else(|| ReadError::Shape("the list of jobs is missing".into()))
}
fn s(v: &Value) -> String {
    v.as_str().map(|x| x.trim().to_string()).unwrap_or_default()
}
fn posting_id(v: &Value) -> Option<String> {
    v.as_str()
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .or_else(|| v.as_u64().map(|id| id.to_string()))
}
/// Advertised lower and upper bounds in minor units, and their currency.
/// A missing bound is unknown. Never copy the other bound into it.
pub type AnnualPay = (Option<i64>, Option<i64>, String);

/// Monthly, hourly and unclear figures are left out instead of guessed.
pub fn yearly(min: &Value, max: &Value, currency: &str, period: &str) -> Option<AnnualPay> {
    if !matches!(
        period.trim().to_ascii_lowercase().as_str(),
        "year"
            | "yearly"
            | "1 year"
            | "annual"
            | "annually"
            | "yr"
            | "per-year-salary"
            | "per year"
            | "per_year"
    ) {
        return None;
    }
    let cur = currency.trim().to_ascii_uppercase();
    let amount = |v: &Value| -> Option<Option<i64>> {
        if v.is_null() {
            return Some(None);
        }
        let raw = v.as_str().map(str::to_owned).unwrap_or_else(|| v.to_string());
        let m = Money::parse(&raw, &cur).ok()?;
        (m.minor > 0).then_some(Some(m.minor))
    };
    let (lo, hi) = (amount(min)?, amount(max)?);
    if lo.is_none() && hi.is_none() || lo.zip(hi).is_some_and(|(a, b)| a > b) {
        return None;
    }
    Some((lo, hi, cur))
}

async fn greenhouse(r: &Reader, base: &str, slug: &str) -> Result<Reading, ReadError> {
    let page = format!("{base}/v1/boards/{slug}/jobs?content=true");
    let v = r.json(&page).await?;
    let postings = list(&v, "jobs")?
        .iter()
        .map(|j| {
            let place = s(&j["location"]["name"]);
            Posting {
                title: s(&j["title"]),
                remote: text::remote_of(&format!("{place} {}", s(&j["title"])), None, None),
                city: place,
                url: s(&j["absolute_url"]),
                external_id: posting_id(&j["id"]),
                // `updated_at` moves with every edit, so it is not a posting date.
                posted_at: time::parse(&j["first_published"]),
                valid_through: deadline(&j["application_deadline"]),
                text: text::strip_html(&s(&j["content"])),
                field: j["departments"][0]["name"].as_str().map(Into::into),
                ..Default::default()
            }
        })
        .collect::<Vec<_>>();
    let complete = v["meta"]["total"].as_u64().is_none_or(|t| t as usize == postings.len());
    Ok(Reading { page, postings, pages: 1, complete })
}

async fn lever(r: &Reader, base: &str, slug: &str) -> Result<Reading, ReadError> {
    const STEP: usize = 100;
    let mut out = Reading {
        page: format!("{base}/v0/postings/{slug}?mode=json&limit={STEP}&skip=0"),
        ..Default::default()
    };
    while out.pages < 50 {
        let v = r
            .json(&format!("{base}/v0/postings/{slug}?mode=json&limit={STEP}&skip={}", out.postings.len()))
            .await?;
        let page = list(&v, "")?;
        out.pages += 1;
        for j in page {
            let place = s(&j["categories"]["location"]);
            let mut body = s(&j["descriptionPlain"]);
            for l in j["lists"].as_array().into_iter().flatten() {
                body.push_str(&format!("\n{}\n{}", s(&l["text"]), text::strip_html(&s(&l["content"]))));
            }
            let pay = &j["salaryRange"];
            out.postings.push(Posting {
                title: s(&j["text"]),
                remote: text::remote_of(&place, j["workplaceType"].as_str(), None),
                city: place,
                url: s(&j["hostedUrl"]),
                external_id: posting_id(&j["id"]),
                posted_at: time::parse(&j["createdAt"]),
                text: with_employment(&j["categories"]["commitment"], body),
                salary: yearly(
                    &pay["min"],
                    &pay["max"],
                    pay["currency"].as_str().unwrap_or(""),
                    pay["interval"].as_str().unwrap_or(""),
                ),
                field: j["categories"]["team"].as_str().map(Into::into),
                ..Default::default()
            });
        }
        if page.len() < STEP {
            out.complete = true;
            break;
        }
    }
    Ok(out)
}

async fn ashby(r: &Reader, base: &str, slug: &str) -> Result<Reading, ReadError> {
    let page = format!("{base}/posting-api/job-board/{slug}?includeCompensation=true");
    let v = r.json(&page).await?;
    let postings = list(&v, "jobs")?
        .iter()
        .filter(|j| j["isListed"] != false)
        .map(|j| {
            let pay = j["compensation"]["summaryComponents"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|c| {
                    j["shouldDisplayCompensationOnJobPostings"] != false && c["compensationType"] == "Salary"
                })
                .cloned()
                .unwrap_or_default();
            let place = s(&j["location"]);
            Posting {
                title: s(&j["title"]),
                remote: text::remote_of(&place, j["workplaceType"].as_str(), j["isRemote"].as_bool()),
                city: place,
                url: s(&j["jobUrl"]),
                external_id: posting_id(&j["id"]),
                posted_at: time::parse(&j["publishedAt"]),
                text: with_employment(&j["employmentType"], s(&j["descriptionPlain"])),
                salary: yearly(
                    &pay["minValue"],
                    &pay["maxValue"],
                    pay["currencyCode"].as_str().unwrap_or(""),
                    pay["interval"].as_str().unwrap_or(""),
                ),
                field: j["department"].as_str().map(Into::into),
                ..Default::default()
            }
        })
        .collect();
    Ok(Reading { page, postings, pages: 1, complete: true })
}

async fn smart(r: &Reader, base: &str, slug: &str) -> Result<Reading, ReadError> {
    let mut out = Reading {
        page: format!("{base}/v1/companies/{slug}/postings?limit=100&offset=0"),
        ..Default::default()
    };
    while out.pages < 50 {
        let v = r
            .json(&format!("{base}/v1/companies/{slug}/postings?limit=100&offset={}", out.postings.len()))
            .await?;
        let page = list(&v, "content")?;
        out.pages += 1;
        for j in page {
            let id =
                posting_id(&j["id"]).ok_or_else(|| ReadError::Shape("a job identifier is missing".into()))?;
            let place = &j["location"];
            out.postings.push(Posting {
                title: s(&j["name"]),
                city: s(&place["city"]),
                remote: text::remote_of(
                    &s(&place["fullLocation"]),
                    if place["hybrid"] == true { Some("hybrid") } else { None },
                    place["remote"].as_bool(),
                ),
                url: format!("https://jobs.smartrecruiters.com/{slug}/{id}"),
                external_id: posting_id(&j["id"]),
                posted_at: time::parse(&j["releasedDate"]),
                field: j["department"]["label"].as_str().map(Into::into),
                text: with_employment(&j["typeOfEmployment"]["label"], String::new()),
                detail: Some(id),
                ..Default::default()
            });
        }
        let total = v["totalFound"]
            .as_u64()
            .ok_or_else(|| ReadError::Shape("the job count is missing".into()))? as usize;
        if page.is_empty() || out.postings.len() >= total {
            out.complete = out.postings.len() >= total;
            break;
        }
    }
    Ok(out)
}
/// The text of one SmartRecruiters job, which its list leaves out.
pub async fn smart_text(r: &Reader, b: &Bases, slug: &str, id: &str) -> Result<String, ReadError> {
    let v =
        r.json(&format!("{}/v1/companies/{}/postings/{}", b.smartrecruiters, safe(slug)?, safe(id)?)).await?;
    let parts = &v["jobAd"]["sections"];
    Ok(["jobDescription", "qualifications", "additionalInformation", "companyDescription"]
        .iter()
        .map(|k| text::strip_html(&s(&parts[*k]["text"])))
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join("\n"))
}

async fn workable(r: &Reader, base: &str, slug: &str) -> Result<Reading, ReadError> {
    let page = format!("{base}/api/v1/widget/accounts/{slug}?details=true");
    let v = r.json(&page).await?;
    let postings = list(&v, "jobs")?
        .iter()
        .map(|j| Posting {
            title: s(&j["title"]),
            city: s(&j["city"]),
            remote: text::remote_of("", None, j["telecommuting"].as_bool()),
            url: s(&j["url"]),
            external_id: posting_id(&j["shortcode"]),
            posted_at: time::parse(&j["published_on"]).or_else(|| time::parse(&j["created_at"])),
            text: with_employment(&j["employment_type"], text::strip_html(&s(&j["description"]))),
            field: j["department"].as_str().map(Into::into),
            ..Default::default()
        })
        .collect();
    Ok(Reading { page, postings, pages: 1, complete: true })
}

async fn recruitee(r: &Reader, base: &str) -> Result<Reading, ReadError> {
    let page = format!("{base}/api/offers/");
    let v = r.json(&page).await?;
    let postings = list(&v, "offers")?
        .iter()
        .filter(|j| j["status"].as_str().is_none_or(|x| x == "published"))
        .map(|j| {
            let pay = &j["salary"];
            Posting {
                title: s(&j["title"]),
                city: s(&j["city"]),
                remote: text::remote_of(
                    "",
                    if j["hybrid"] == true { Some("hybrid") } else { None },
                    j["remote"].as_bool(),
                ),
                url: s(&j["careers_url"]),
                external_id: posting_id(&j["id"]),
                posted_at: time::parse(&j["published_at"]),
                text: with_employment(
                    &j["employment_type_code"],
                    format!(
                        "{}\n{}",
                        text::strip_html(&s(&j["description"])),
                        text::strip_html(&s(&j["requirements"]))
                    )
                    .trim()
                    .to_string(),
                ),
                salary: yearly(
                    &pay["min"],
                    &pay["max"],
                    pay["currency"].as_str().unwrap_or(""),
                    pay["period"].as_str().unwrap_or(""),
                ),
                field: j["department"].as_str().map(Into::into),
                ..Default::default()
            }
        })
        .collect();
    Ok(Reading { page, postings, pages: 1, complete: true })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn boards_are_recognised_from_their_addresses() {
        for (u, p, s) in [
            ("https://boards.greenhouse.io/orbitlabs/jobs/1", Platform::Greenhouse, "orbitlabs"),
            (
                "https://boards.greenhouse.io/embed/job_board?for=orbitlabs&b=1",
                Platform::Greenhouse,
                "orbitlabs",
            ),
            ("https://jobs.lever.co/orbitlabs", Platform::Lever, "orbitlabs"),
            ("https://jobs.ashbyhq.com/orbitlabs/abc", Platform::Ashby, "orbitlabs"),
            ("https://careers.smartrecruiters.com/OrbitLabs", Platform::Smartrecruiters, "OrbitLabs"),
            ("https://apply.workable.com/orbitlabs/", Platform::Workable, "orbitlabs"),
            ("https://orbitlabs.recruitee.com/o/x", Platform::Recruitee, "orbitlabs"),
        ] {
            assert_eq!(detect(u), Some((p, s.to_string())), "{u}");
        }
        assert_eq!(detect("https://orbitlabs.example/careers"), None);
        assert_eq!(detect("https://apply.workable.com/j/ABC"), None);
    }
    #[test]
    fn only_yearly_pay_is_kept() {
        assert_eq!(
            yearly(&json!(2500000), &json!("3500000"), "INR", "per-year-salary"),
            Some((Some(250_000_000), Some(350_000_000), "INR".into()))
        );
        assert_eq!(yearly(&json!(90), &json!(120), "USD", "per-hour-wage"), None);
        assert_eq!(yearly(&json!(90), &json!(120), "USD", "2 years"), None);
        assert_eq!(yearly(&json!(120), &json!(90), "USD", "annual"), None);
        assert_eq!(yearly(&json!("100.501"), &json!(120), "USD", "annual"), None);
        assert_eq!(yearly(&json!(null), &json!(null), "INR", "year"), None);
        assert_eq!(
            yearly(&json!(5_000_000), &json!(null), "JPY", "1 YEAR"),
            Some((Some(5_000_000), None, "JPY".into()))
        );
    }
    #[test]
    fn a_board_name_holds_a_name_and_nothing_more() {
        for ok in ["orbitlabs", "OrbitLabs", "orbit-labs-2024", "Orbit%20Labs", "orbit.example"] {
            assert!(is_name(ok), "{ok}");
        }
        for no in [
            "",
            "asha%40kaveri.example",
            "asha-of-kaveri-owes-forty-two-thousand",
            "asha-9876543210",
            "owes 42000",
            "ashamehtaofkaveritextilesowesfortytwothousand",
        ] {
            assert!(!is_name(no), "{no}");
        }
    }
    #[test]
    fn odd_board_names_are_refused() {
        assert!(safe("../admin").is_err() && safe("").is_err() && safe("orbit-labs").is_ok());
    }
}
