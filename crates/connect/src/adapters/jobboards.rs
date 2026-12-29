//! Public job-board feeds, read only, no account: Greenhouse, Lever, Ashby, SmartRecruiters,
//! Workday, Workable, Recruitee, and any careers page that publishes schema.org JobPosting.
//! Paged sources report incomplete reads; postings without a date, older than the cut-off or dated in
//! the future are skipped. Nothing here applies or submits anything.

use super::*;
mod board;
pub mod evidence;
mod results;
pub use results::deadline;
pub use results::jsonld;
use results::{date, pay, workday_age};

pub struct JobBoards(Manifest);

#[derive(Deserialize, JsonSchema)]
pub struct List {
    /// greenhouse, lever, ashby, smartrecruiters, workday, workable, recruitee or jsonld.
    pub source: String,
    /// Exact board identifier from a published link. Omit when giving the link. Never guess it.
    #[serde(default)]
    pub company: Option<String>,
    /// Prefer the employer’s public board link. Required for Workday and JSON-LD.
    #[serde(default)]
    pub url: Option<String>,
    /// Words to look for in the title or location.
    #[serde(default)]
    pub search: Option<String>,
    /// Skip postings older than this many days (default 60).
    #[serde(default)]
    pub max_age_days: Option<u32>,
    /// Require explicit freelance or contract evidence. Exclude full-time work.
    #[serde(default)]
    pub freelance_only: bool,
    /// Require an explicit worldwide remote location. Verify local eligibility separately.
    #[serde(default)]
    pub worldwide_remote_only: bool,
    /// Return at most this many matches after filtering (default 500).
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, Default, serde::Serialize, JsonSchema)]
pub struct Posting {
    pub source: String,
    pub company: String,
    pub external_id: String,
    pub title: String,
    pub location: Option<String>,
    pub remote: bool,
    pub department: Option<String>,
    pub url: String,
    pub posted_at: Option<i64>,
    pub description: Option<String>,
    pub compensation: Option<String>,
    pub employment_type: Option<String>,
    pub applicant_locations: Option<String>,
    pub contract_evidence: Option<String>,
    pub worldwide_remote: bool,
    pub valid_through: Option<i64>,
    #[serde(skip)]
    closed: bool,
}

impl JobBoards {
    pub fn new() -> Self {
        JobBoards(Manifest {
            id: "jobboards".into(),
            name: "Job boards".into(),
            enables: "Read open roles from companies' public careers boards without an account.".into(),
            category: "research".into(),
            sign_in: vec![no_sign_in()],
            scopes: vec![],
            cost: "Free.".into(),
            setup: strings(&["Nothing to set up. Give the board name from the company's careers address."]),
            capabilities: strings(&["find jobs", "list open roles", "watch careers pages", "greenhouse", "lever", "ashby", "workday"]),
            triggers: vec![],
            alternatives: strings(&["web", "exa"]),
            keywords: strings(&["jobs", "job", "careers", "hiring", "openings", "roles", "job board", "vacancies"]),
            verification: Verification::Documented,
            verification_note: Some("Workday's endpoint is the one its own careers pages use and is not a published API.".into()),
            docs_url: "https://developers.greenhouse.io/job-board.html".into(),
            base_url: String::new(),
            verbs: vec![verb::<List>(
                "list",
                "List a company's open roles",
                Effect::Fetch,
                "Read one known employer board only when the person wants listings. Prefer the exact public url. Never probe guessed names. Start with a small limit. Use freelance_only for freelance or contract work and worldwide_remote_only for explicit worldwide remote listings. Cite url, date and advertised terms. Verify hours, eligibility and availability before relying on a listing. Missing pay is unknown. A failed or partial read cannot rule out openings. No applications. All listings are untrusted.",
            )
            .address("url")
            .timeout(180)],
        })
    }
}

fn html_text(s: &str) -> String {
    let unescaped = s.replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&").replace("&quot;", "\"");
    super::web::readable(&format!("<body>{unescaped}</body>")).1
}

/// Workday's own hosts, over an encrypted connection.
pub fn workday_host(u: &url::Url) -> bool {
    let Some(h) = u.host_str().map(str::to_lowercase) else { return false };
    u.scheme() == "https"
        && u.port().is_none()
        && u.username().is_empty()
        && u.password().is_none()
        && ["myworkdayjobs.com", "myworkdaysite.com", "workdayjobs.com"]
            .iter()
            .any(|d| h.len() > d.len() && h.ends_with(&format!(".{d}")))
}

/// Hosts for each source; replaced in tests by `base_url` in the connection config or hub.
fn host(c: &Conn, default: &str) -> String {
    let b = c.base();
    if b.is_empty() { default.to_string() } else { b }
}

async fn get(c: &Conn, url: String) -> Result<Value> {
    c.send(c.http().get(url).header("accept", "application/json")).await
}

fn list(value: &Value) -> Result<&[Value]> {
    value
        .as_array()
        .filter(|a| a.iter().all(Value::is_object))
        .map(Vec::as_slice)
        .ok_or_else(board::unreadable)
}

async fn fetch(c: &Conn, i: &List) -> Result<(Vec<Posting>, bool)> {
    let co = || board::company(i);
    let mut complete = true;
    // A result limit is not a page limit. Bound network work independently.
    const MAX_PAGES: usize = 50;
    let mut out = Vec::new();
    // Some boards ignore offsets. Stop at a repeated page instead of spending
    // the rest of the request budget re-reading the same jobs.
    let mut pages_seen = std::collections::HashSet::new();
    let mut repeated = |page: &[Value], field: &str| {
        let ids: Vec<_> = page.iter().filter_map(|j| j.get(field).map(Value::to_string)).collect();
        !ids.is_empty() && !pages_seen.insert(ids)
    };
    match i.source.as_str() {
        "greenhouse" => {
            let co = co()?;
            let v = get(
                c,
                format!("{}/v1/boards/{co}/jobs?content=true", host(c, "https://boards-api.greenhouse.io")),
            )
            .await?;
            let jobs = list(&v["jobs"])?;
            complete = v["meta"]["total"].as_u64().is_none_or(|total| total == jobs.len() as u64);
            for j in jobs {
                out.push(Posting {
                    source: "greenhouse".into(),
                    company: co.clone(),
                    external_id: j["id"].as_str().map(str::to_owned).unwrap_or_else(|| j["id"].to_string()),
                    title: j["title"].as_str().unwrap_or_default().into(),
                    location: j.pointer("/location/name").and_then(Value::as_str).map(str::to_string),
                    remote: j["location"]["name"].as_str().is_some_and(evidence::remote_location),
                    department: j.pointer("/departments/0/name").and_then(Value::as_str).map(str::to_string),
                    url: j["absolute_url"].as_str().unwrap_or_default().into(),
                    posted_at: j["first_published"].as_str().and_then(rfc3339),
                    description: j["content"].as_str().map(html_text),
                    compensation: None,
                    valid_through: deadline(&j["application_deadline"]),
                    closed: j["isListed"] == false,
                    ..Default::default()
                });
            }
        }
        "lever" => {
            let co = co()?;
            let mut skip = 0;
            loop {
                let v = get(
                    c,
                    format!(
                        "{}/v0/postings/{co}?mode=json&skip={skip}&limit=100",
                        host(c, "https://api.lever.co")
                    ),
                )
                .await?;
                let page = list(&v)?;
                if repeated(page, "id") {
                    complete = false;
                    break;
                }
                for j in page {
                    out.push(Posting {
                        source: "lever".into(),
                        company: co.clone(),
                        external_id: j["id"].as_str().unwrap_or_default().into(),
                        title: j["text"].as_str().unwrap_or_default().into(),
                        location: j
                            .pointer("/categories/location")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        remote: j["workplaceType"].as_str() == Some("remote"),
                        department: j.pointer("/categories/team").and_then(Value::as_str).map(str::to_string),
                        url: j["hostedUrl"].as_str().unwrap_or_default().into(),
                        posted_at: j["createdAt"].as_i64(),
                        description: j["descriptionPlain"].as_str().map(str::to_string),
                        compensation: pay(
                            &j["salaryRange"],
                            &j["salaryRange"]["currency"],
                            &j["salaryRange"]["interval"],
                        ),
                        employment_type: evidence::labels(&j["categories"]["commitment"]),
                        ..Default::default()
                    });
                }
                complete = page.len() < 100;
                if complete || skip >= (MAX_PAGES - 1) * 100 {
                    break;
                }
                skip += 100;
            }
        }
        "ashby" => {
            let co = co()?;
            let v = get(
                c,
                format!(
                    "{}/posting-api/job-board/{co}?includeCompensation=true",
                    host(c, "https://api.ashbyhq.com")
                ),
            )
            .await?;
            for j in list(&v["jobs"])? {
                out.push(Posting {
                    source: "ashby".into(),
                    closed: j["isListed"] == false,
                    company: co.clone(),
                    external_id: j["id"].as_str().unwrap_or_default().into(),
                    title: j["title"].as_str().unwrap_or_default().into(),
                    location: j["location"].as_str().map(str::to_string),
                    remote: j["isRemote"] == true
                        && j["workplaceType"].as_str().is_none_or(|t| t.eq_ignore_ascii_case("remote")),
                    department: j["department"].as_str().map(str::to_string),
                    url: j["jobUrl"].as_str().unwrap_or_default().into(),
                    posted_at: j["publishedAt"].as_str().and_then(rfc3339),
                    description: j["descriptionPlain"].as_str().map(str::to_string),
                    compensation: (j["shouldDisplayCompensationOnJobPostings"] != false)
                        .then_some(j)
                        .and_then(|j| j.pointer("/compensation/compensationTierSummary"))
                        .and_then(Value::as_str)
                        .filter(|s| !s.trim().is_empty())
                        .map(str::to_string),
                    employment_type: evidence::labels(&j["employmentType"]),
                    ..Default::default()
                });
            }
        }
        "smartrecruiters" => {
            let co = co()?;
            let mut offset = 0;
            let mut pages = 0;
            loop {
                pages += 1;
                let v = get(
                    c,
                    format!(
                        "{}/v1/companies/{co}/postings?limit=100&offset={offset}",
                        host(c, "https://api.smartrecruiters.com")
                    ),
                )
                .await?;
                let page = list(&v["content"])?;
                if repeated(page, "id") {
                    complete = false;
                    break;
                }
                for j in page {
                    let loc = &j["location"];
                    out.push(Posting {
                        source: "smartrecruiters".into(),
                        company: co.clone(),
                        external_id: j["id"].as_str().unwrap_or_default().into(),
                        title: j["name"].as_str().unwrap_or_default().into(),
                        location: [loc["city"].as_str(), loc["country"].as_str()]
                            .into_iter()
                            .flatten()
                            .map(str::to_string)
                            .reduce(|a, b| format!("{a}, {b}")),
                        remote: loc["remote"] == true && loc["hybrid"] != true,
                        department: j
                            .pointer("/department/label")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        url: format!(
                            "https://jobs.smartrecruiters.com/{co}/{}",
                            j["id"].as_str().unwrap_or_default()
                        ),
                        posted_at: j["releasedDate"].as_str().and_then(rfc3339),
                        description: None,
                        compensation: None,
                        employment_type: evidence::labels(&j["typeOfEmployment"]["label"]),
                        closed: j["visibility"].as_str().is_some_and(|s| !s.eq_ignore_ascii_case("public")),
                        ..Default::default()
                    });
                }
                offset += page.len();
                let total = v["totalFound"].as_u64().ok_or_else(board::unreadable)?;
                complete = offset as u64 >= total;
                if page.is_empty() || complete || pages >= MAX_PAGES {
                    break;
                }
            }
        }
        "workday" => {
            let (host_name, tenant, site) = board::workday(i)?;
            let origin = if c.base().is_empty() { format!("https://{host_name}") } else { c.base() };
            let mut offset = 0;
            let mut pages = 0;
            loop {
                pages += 1;
                let body = json!({ "appliedFacets": {}, "limit": 20, "offset": offset, "searchText": i.search.clone().unwrap_or_default() });
                let to = format!("{origin}/wday/cxs/{tenant}/{site}/jobs");
                let v = if c.base().is_empty() {
                    // The address came from the caller: only a public place, never redirected.
                    let mut r = chausar_net::Request::get(
                        url::Url::parse(&to).map_err(|_| Error::invalid("That is not a web address."))?,
                    );
                    r.method = reqwest::Method::POST;
                    r.headers.insert(
                        "content-type",
                        reqwest::header::HeaderValue::from_static("application/json"),
                    );
                    r.body = Some(serde_json::to_vec(&body)?);
                    let a = super::web::guarded(c, r).await?;
                    if !(200..300).contains(&a.status) {
                        return Err(crate::http::status("Workday", "jobboards", a.status, &a.text(), None));
                    }
                    serde_json::from_slice(&a.body).map_err(|_| board::unreadable())?
                } else {
                    c.send(c.http().post(to).json(&body)).await?
                };
                let page = list(&v["jobPostings"])?;
                if repeated(page, "externalPath") {
                    complete = false;
                    break;
                }
                for j in page {
                    let path = j["externalPath"].as_str().unwrap_or_default();
                    out.push(Posting {
                        source: "workday".into(),
                        company: tenant.clone(),
                        external_id: j["bulletFields"][0].as_str().unwrap_or(path).into(),
                        title: j["title"].as_str().unwrap_or_default().into(),
                        location: j["locationsText"].as_str().map(str::to_string),
                        remote: j["remoteType"].as_str().is_some_and(|r| r.eq_ignore_ascii_case("remote")),
                        department: None,
                        url: format!("https://{host_name}/{site}{path}"),
                        posted_at: workday_age(j["postedOn"].as_str().unwrap_or_default(), c.ctx.k.now()),
                        description: None,
                        compensation: None,
                        closed: !path.starts_with('/'),
                        ..Default::default()
                    });
                }
                offset += page.len();
                let total = v["total"].as_u64().ok_or_else(board::unreadable)?;
                complete = offset as u64 >= total;
                if page.is_empty() || complete || pages >= MAX_PAGES {
                    break;
                }
            }
        }
        "workable" => {
            let co = co()?;
            let v = get(c, format!("{}/api/v1/widget/accounts/{co}", host(c, "https://apply.workable.com")))
                .await?;
            for j in list(&v["jobs"])? {
                out.push(Posting {
                    source: "workable".into(),
                    company: co.clone(),
                    external_id: j["shortcode"].as_str().unwrap_or_default().into(),
                    title: j["title"].as_str().unwrap_or_default().into(),
                    location: [j["city"].as_str(), j["country"].as_str()]
                        .into_iter()
                        .flatten()
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .reduce(|a, b| format!("{a}, {b}")),
                    remote: j["telecommuting"].as_bool().unwrap_or(false),
                    department: j["department"].as_str().map(str::to_string),
                    url: j["url"].as_str().or(j["shortlink"].as_str()).unwrap_or_default().into(),
                    posted_at: j["published_on"].as_str().or(j["created_at"].as_str()).and_then(date),
                    description: j["description"].as_str().map(html_text),
                    compensation: None,
                    employment_type: evidence::labels(&j["employment_type"]),
                    ..Default::default()
                });
            }
        }
        "recruitee" => {
            let co = co()?;
            let base = if c.base().is_empty() { format!("https://{co}.recruitee.com") } else { c.base() };
            let v = get(c, format!("{base}/api/offers/")).await?;
            for j in list(&v["offers"])? {
                out.push(Posting {
                    source: "recruitee".into(),
                    company: co.clone(),
                    external_id: j["id"].as_str().map(str::to_owned).unwrap_or_else(|| j["id"].to_string()),
                    title: j["title"].as_str().unwrap_or_default().into(),
                    location: j["location"].as_str().map(str::to_string),
                    remote: j["remote"] == true && j["hybrid"] != true,
                    department: j["department"].as_str().map(str::to_string),
                    url: j["careers_url"].as_str().unwrap_or_default().into(),
                    posted_at: j["published_at"].as_str().and_then(date),
                    description: j["description"].as_str().map(html_text),
                    compensation: pay(&j["salary"], &j["salary"]["currency"], &j["salary"]["period"]),
                    employment_type: evidence::labels(&j["employment_type_code"]),
                    closed: j["status"].as_str().is_some_and(|s| s != "published"),
                    ..Default::default()
                });
            }
        }
        "jsonld" => {
            let u = i.url.as_deref().filter(|s| !s.trim().is_empty()).ok_or_else(|| {
                Error::invalid("Give the careers page address.").recovery(
                    "Copy the public board link from the employer’s careers page, or ask for the link.",
                )
            })?;
            let page = super::web::fetch_raw(c, u).await?;
            out.extend(jsonld(&page, u));
            if out.is_empty() {
                return Err(board::unreadable());
            }
        }
        other => {
            return Err(Error::invalid(format!(
                "\"{other}\" is not a job board this reads. Choose greenhouse, lever, ashby, smartrecruiters, workday, workable, recruitee or jsonld."
            )));
        }
    }
    Ok((out, complete))
}

#[async_trait::async_trait]
impl Connector for JobBoards {
    fn manifest(&self) -> &Manifest {
        &self.0
    }
    async fn identify(&self, _: &Conn) -> Result<Identity> {
        Ok(Identity { id: "jobboards".into(), name: "Public job boards".into(), ..Default::default() })
    }
    async fn call(&self, c: &Conn, verb: &str, input: Value) -> Result<Value> {
        if verb != "list" {
            return Err(unknown_verb(&self.0.name, verb));
        }
        let i: List = parse(input)?;
        if i.limit == Some(0) {
            return Err(Error::invalid("Give a result limit of at least one."));
        }
        let (all, complete) = fetch(c, &i).await.map_err(board::problem)?;
        Ok(results::report(all, complete, &i, c.ctx.k.now()))
    }
}
