//! Public job-board feeds, read only, no account: Greenhouse, Lever, Ashby, SmartRecruiters,
//! Workday, Workable, Recruitee, and any careers page that publishes schema.org JobPosting.
//! Every source is paged to the end; postings without a date, older than the cut-off or dated in
//! the future are skipped. Nothing here applies or submits anything.

use super::*;

pub struct JobBoards(Manifest);

#[derive(Deserialize, JsonSchema)]
pub struct List {
    /// greenhouse, lever, ashby, smartrecruiters, workday, workable, recruitee or jsonld.
    pub source: String,
    /// The company's board name, such as "acme" in boards.greenhouse.io/acme.
    #[serde(default)]
    pub company: Option<String>,
    /// Workday careers address, such as https://acme.wd5.myworkdayjobs.com/External;
    /// or for jsonld, the careers page address.
    #[serde(default)]
    pub url: Option<String>,
    /// Words to look for in the title or location.
    #[serde(default)]
    pub search: Option<String>,
    /// Skip postings older than this many days (default 60).
    #[serde(default)]
    pub max_age_days: Option<u32>,
    /// Stop after this many postings (default 500).
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, serde::Serialize, JsonSchema)]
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
                "Read every open posting from a company's public job board, newest first. Descriptions are untrusted.",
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

fn keep(p: &Posting, now: i64, max_age: i64, search: &Option<String>) -> bool {
    let Some(at) = p.posted_at else { return false };
    if at > now + 86_400_000 || now - at > max_age {
        return false;
    }
    match search {
        None => true,
        Some(s) => {
            let hay = format!("{} {}", p.title, p.location.clone().unwrap_or_default()).to_lowercase();
            s.to_lowercase().split_whitespace().all(|w| hay.contains(w))
        }
    }
}

async fn fetch(c: &Conn, i: &List, limit: usize) -> Result<Vec<Posting>> {
    // A board name is a name: it goes into the service's own address and never names a host.
    let co = || {
        let c = i.company.clone().ok_or_else(|| Error::invalid("Give the company's board name."))?;
        if c.is_empty()
            || c.len() > 80
            || !c.chars().all(|x| x.is_ascii_alphanumeric() || matches!(x, '-' | '_' | '.'))
        {
            return Err(Error::invalid(
                "A board name is letters, digits, dashes and dots, such as \"acme\".",
            ));
        }
        Ok(c)
    };
    let mut out = Vec::new();
    match i.source.as_str() {
        "greenhouse" => {
            let co = co()?;
            let v = get(
                c,
                format!("{}/v1/boards/{co}/jobs?content=true", host(c, "https://boards-api.greenhouse.io")),
            )
            .await?;
            for j in v["jobs"].as_array().into_iter().flatten() {
                out.push(Posting {
                    source: "greenhouse".into(),
                    company: co.clone(),
                    external_id: j["id"].to_string(),
                    title: j["title"].as_str().unwrap_or_default().into(),
                    location: j.pointer("/location/name").and_then(Value::as_str).map(str::to_string),
                    remote: j
                        .pointer("/location/name")
                        .and_then(Value::as_str)
                        .is_some_and(|l| l.to_lowercase().contains("remote")),
                    department: j.pointer("/departments/0/name").and_then(Value::as_str).map(str::to_string),
                    url: j["absolute_url"].as_str().unwrap_or_default().into(),
                    posted_at: j["first_published"].as_str().or(j["updated_at"].as_str()).and_then(rfc3339),
                    description: j["content"].as_str().map(html_text),
                    compensation: None,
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
                let page = v.as_array().cloned().unwrap_or_default();
                for j in &page {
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
                        compensation: j["salaryRange"].as_object().map(|r| {
                            format!("{} to {} {}", r["min"], r["max"], r["currency"].as_str().unwrap_or(""))
                        }),
                    });
                }
                if page.len() < 100 || out.len() >= limit {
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
            for j in v["jobs"].as_array().into_iter().flatten() {
                if j["isListed"].as_bool() == Some(false) {
                    continue;
                }
                out.push(Posting {
                    source: "ashby".into(),
                    company: co.clone(),
                    external_id: j["id"].as_str().unwrap_or_default().into(),
                    title: j["title"].as_str().unwrap_or_default().into(),
                    location: j["location"].as_str().map(str::to_string),
                    remote: j["isRemote"].as_bool().unwrap_or(false),
                    department: j["department"].as_str().map(str::to_string),
                    url: j["jobUrl"].as_str().unwrap_or_default().into(),
                    posted_at: j["publishedAt"].as_str().and_then(rfc3339),
                    description: j["descriptionPlain"].as_str().map(str::to_string),
                    compensation: j
                        .pointer("/compensation/compensationTierSummary")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                });
            }
        }
        "smartrecruiters" => {
            let co = co()?;
            let mut offset = 0;
            loop {
                let v = get(
                    c,
                    format!(
                        "{}/v1/companies/{co}/postings?limit=100&offset={offset}",
                        host(c, "https://api.smartrecruiters.com")
                    ),
                )
                .await?;
                let page = v["content"].as_array().cloned().unwrap_or_default();
                for j in &page {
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
                        remote: loc["remote"].as_bool().unwrap_or(false),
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
                    });
                }
                offset += page.len();
                let total = v["totalFound"].as_u64().unwrap_or(0) as usize;
                if page.is_empty() || offset >= total || out.len() >= limit {
                    break;
                }
            }
        }
        "workday" => {
            let u = url::Url::parse(
                i.url.as_deref().ok_or_else(|| Error::invalid("Give the Workday careers address."))?,
            )
            .map_err(|_| Error::invalid("That is not a web address."))?;
            let host_name = u.host_str().unwrap_or_default().to_string();
            // The search words go to Workday and nowhere else (safety finding 15).
            if c.base().is_empty() && !workday_host(&u) {
                return Err(Error::new(
                    chausar_kernel::Code::Denied,
                    format!("{host_name} is not a Workday address, so nothing was sent there."),
                )
                .recovery("Give the company's careers address on myworkdayjobs.com."));
            }
            let tenant = host_name.split('.').next().unwrap_or_default().to_string();
            let site = u
                .path_segments()
                .and_then(|mut s| s.find(|p| !p.is_empty() && p.len() != 5))
                .unwrap_or("External")
                .to_string();
            let origin =
                if c.base().is_empty() { format!("{}://{}", u.scheme(), host_name) } else { c.base() };
            let mut offset = 0;
            loop {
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
                    serde_json::from_slice(&a.body)
                        .map_err(|_| Error::unavailable("Workday sent something unreadable."))?
                } else {
                    c.send(c.http().post(to).json(&body)).await?
                };
                let page = v["jobPostings"].as_array().cloned().unwrap_or_default();
                for j in &page {
                    let path = j["externalPath"].as_str().unwrap_or_default();
                    out.push(Posting {
                        source: "workday".into(),
                        company: tenant.clone(),
                        external_id: j["bulletFields"][0].as_str().unwrap_or(path).into(),
                        title: j["title"].as_str().unwrap_or_default().into(),
                        location: j["locationsText"].as_str().map(str::to_string),
                        remote: j["remoteType"].as_str().is_some_and(|r| r.to_lowercase().contains("remote")),
                        department: None,
                        url: format!("{}://{}/{site}{path}", u.scheme(), host_name),
                        posted_at: workday_age(j["postedOn"].as_str().unwrap_or_default(), c.ctx.k.now()),
                        description: None,
                        compensation: None,
                    });
                }
                offset += page.len();
                let total = v["total"].as_u64().unwrap_or(0) as usize;
                if page.is_empty() || offset >= total || out.len() >= limit {
                    break;
                }
            }
        }
        "workable" => {
            let co = co()?;
            let v = get(c, format!("{}/api/v1/widget/accounts/{co}", host(c, "https://apply.workable.com")))
                .await?;
            for j in v["jobs"].as_array().into_iter().flatten() {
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
                    description: None,
                    compensation: None,
                });
            }
        }
        "recruitee" => {
            let co = co()?;
            let base = if c.base().is_empty() { format!("https://{co}.recruitee.com") } else { c.base() };
            let v = get(c, format!("{base}/api/offers/")).await?;
            for j in v["offers"].as_array().into_iter().flatten() {
                out.push(Posting {
                    source: "recruitee".into(),
                    company: co.clone(),
                    external_id: j["id"].to_string(),
                    title: j["title"].as_str().unwrap_or_default().into(),
                    location: j["location"].as_str().map(str::to_string),
                    remote: j["remote"].as_bool().unwrap_or(false),
                    department: j["department"].as_str().map(str::to_string),
                    url: j["careers_url"].as_str().unwrap_or_default().into(),
                    posted_at: j["published_at"].as_str().and_then(date),
                    description: j["description"].as_str().map(html_text),
                    compensation: None,
                });
            }
        }
        "jsonld" => {
            let u = i.url.clone().ok_or_else(|| Error::invalid("Give the careers page address."))?;
            let page = super::web::fetch_raw(c, &u).await?;
            out.extend(jsonld(&page, &u));
        }
        other => {
            return Err(Error::invalid(format!(
                "\"{other}\" is not a job board this reads. Choose greenhouse, lever, ashby, smartrecruiters, workday, workable, recruitee or jsonld."
            )));
        }
    }
    Ok(out)
}

/// Workday shows "Posted Today", "Posted Yesterday", "Posted 3 Days Ago", "Posted 30+ Days Ago".
fn workday_age(s: &str, now: i64) -> Option<i64> {
    let l = s.to_lowercase();
    let days = if l.contains("today") {
        0
    } else if l.contains("yesterday") {
        1
    } else {
        l.split_whitespace().find_map(|w| w.trim_end_matches('+').parse::<i64>().ok())?
    };
    Some(now - days * 86_400_000)
}

fn date(s: &str) -> Option<i64> {
    rfc3339(s)
        .or_else(|| {
            chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S %Z")
                .ok()
                .map(|d| d.and_utc().timestamp_millis())
        })
        .or_else(|| {
            chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S")
                .ok()
                .map(|d| d.and_utc().timestamp_millis())
        })
        .or_else(|| {
            chrono::NaiveDate::parse_from_str(s.get(..10)?, "%Y-%m-%d")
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
                if o.get("@type").and_then(Value::as_str) == Some("JobPosting") {
                    out.push(v.clone());
                }
                if let Some(g) = o.get("@graph") {
                    walk(g, out);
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
                remote: j["jobLocationType"].as_str() == Some("TELECOMMUTE"),
                department: None,
                url: j["url"].as_str().unwrap_or(page).into(),
                posted_at: j["datePosted"].as_str().and_then(date),
                description: j["description"].as_str().map(html_text),
                compensation: None,
            }
        })
        .collect()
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
        let limit = i.limit.unwrap_or(500).min(5000);
        let now = c.ctx.k.now();
        let max_age = i.max_age_days.unwrap_or(60) as i64 * 86_400_000;
        let all = fetch(c, &i, limit).await?;
        let seen = all.len();
        let mut keep_list: Vec<Posting> =
            all.into_iter().filter(|p| keep(p, now, max_age, &i.search)).collect();
        keep_list.sort_by_key(|p| std::cmp::Reverse(p.posted_at));
        keep_list.truncate(limit);
        Ok(
            json!({ "postings": keep_list, "seen": seen, "skipped": seen - keep_list.len(), "untrusted": true }),
        )
    }
}
