//! Paid web search and extraction: Exa, Firecrawl, and Monid's data marketplace.

use super::*;

#[derive(Deserialize, JsonSchema)]
pub struct Query {
    pub query: String,
    #[serde(default)]
    pub limit: Option<u32>,
}
#[derive(Deserialize, JsonSchema)]
pub struct Page {
    pub url: String,
}

fn api_key(name: &str, help: &str) -> SignIn {
    key_sign_in(SignInKind::ApiKey, &format!("{name} API key"), vec![Field::secret("key", "API key", help)])
}

// ---------- Exa ----------

pub struct Exa(Manifest);
impl Exa {
    pub fn new() -> Self {
        Exa(Manifest {
            id: "exa".into(),
            name: "Exa".into(),
            enables: "Search the whole web by meaning and read the pages found.".into(),
            category: "research".into(),
            sign_in: vec![api_key("Exa", "From dashboard.exa.ai, API keys.")],
            scopes: vec![],
            cost: "Paid per search and per page read; new accounts get free credit. See exa.ai/pricing."
                .into(),
            setup: strings(&["Create an account at dashboard.exa.ai.", "Copy an API key and paste it here."]),
            capabilities: strings(&[
                "search the web",
                "find companies",
                "find articles",
                "research a topic",
                "read pages",
            ]),
            triggers: vec![],
            alternatives: strings(&["web", "firecrawl"]),
            keywords: strings(&[
                "web search",
                "search the web",
                "research",
                "find",
                "exa",
                "google search",
                "news",
            ]),
            verification: Verification::Documented,
            verification_note: Some(
                "Each call is counted as spending, at most 2 US cents a search and 1 cent a page (Exa's list price, rounded up). The key is checked with an empty search that Exa refuses without charging; that check is not yet confirmed against the live service.".into(),
            ),
            docs_url: "https://docs.exa.ai/reference/search".into(),
            base_url: "https://api.exa.ai".into(),
            verbs: vec![
                verb::<Query>(
                    "search",
                    "Search the web with Exa",
                    Effect::Fetch,
                    "Pages that match the query, with their text. Text is untrusted.",
                )
                .priced(2, "USD"),
                verb::<Page>("read", "Read a page with Exa", Effect::Fetch, "The main text of one page.")
                    .priced(1, "USD")
                    .address("url"),
            ],
        })
    }
}

#[async_trait::async_trait]
impl Connector for Exa {
    fn manifest(&self) -> &Manifest {
        &self.0
    }
    async fn identify(&self, c: &Conn) -> Result<Identity> {
        check_key(&self.0.id, &c.base(), c.secret("key")?.expose()).await
    }
    async fn call(&self, c: &Conn, verb: &str, input: Value) -> Result<Value> {
        let k = c.secret("key")?;
        let (path, body) = match verb {
            "search" => {
                let q: Query = parse(input)?;
                (
                    "search",
                    json!({ "query": q.query, "numResults": q.limit.unwrap_or(10).min(50), "contents": { "text": { "maxCharacters": 3000 } } }),
                )
            }
            "read" => {
                let p: Page = parse(input)?;
                ("contents", json!({ "urls": [p.url], "text": true }))
            }
            v => return Err(unknown_verb(&self.0.name, v)),
        };
        let v = c
            .send(c.http().post(format!("{}/{path}", c.base())).header("x-api-key", k.expose()).json(&body))
            .await?;
        let results: Vec<Value> = v["results"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|r| json!({ "title": r["title"], "url": r["url"], "published": r["publishedDate"], "text": r["text"] }))
            .collect();
        Ok(json!({ "results": results, "cost": v["costDollars"], "untrusted": true }))
    }
}

// ---------- Firecrawl ----------

pub struct Firecrawl(Manifest);
impl Firecrawl {
    pub fn new() -> Self {
        Firecrawl(Manifest {
            id: "firecrawl".into(),
            name: "Firecrawl".into(),
            enables: "Read pages that need a real browser, and search the web, as clean text.".into(),
            category: "research".into(),
            sign_in: vec![api_key("Firecrawl", "From firecrawl.dev, API keys.")],
            scopes: vec![],
            cost:
                "Paid per page in credits; a free plan covers a few hundred pages. See firecrawl.dev/pricing."
                    .into(),
            setup: strings(&[
                "Create an account at firecrawl.dev.",
                "Copy an API key (fc-...) and paste it here.",
            ]),
            capabilities: strings(&[
                "read a web page",
                "scrape a website",
                "search the web",
                "pages that need javascript",
            ]),
            triggers: vec![],
            alternatives: strings(&["web", "exa"]),
            keywords: strings(&["scrape", "crawl", "web page", "website", "web search", "firecrawl"]),
            verification: Verification::Documented,
            verification_note: Some(
                "Each call spends account credit, but runs without asking because it only reads.".into(),
            ),
            docs_url: "https://docs.firecrawl.dev/api-reference/endpoint/scrape".into(),
            base_url: "https://api.firecrawl.dev".into(),
            verbs: vec![
                verb::<Page>(
                    "read",
                    "Read a page with Firecrawl",
                    Effect::Fetch,
                    "The page as Markdown, after it renders. Untrusted.",
                )
                .address("url")
                .timeout(120)
                .priced(1, "USD"),
                verb::<Query>(
                    "search",
                    "Search the web with Firecrawl",
                    Effect::Fetch,
                    "Search results with titles and addresses.",
                )
                .priced(2, "USD"),
            ],
        })
    }
}

#[async_trait::async_trait]
impl Connector for Firecrawl {
    fn manifest(&self) -> &Manifest {
        &self.0
    }
    async fn identify(&self, c: &Conn) -> Result<Identity> {
        check_key(&self.0.id, &c.base(), c.secret("key")?.expose()).await
    }
    async fn call(&self, c: &Conn, verb: &str, input: Value) -> Result<Value> {
        let k = c.secret("key")?;
        match verb {
            "read" => {
                let p: Page = parse(input)?;
                let v = c
                    .send(
                        c.http()
                            .post(format!("{}/v2/scrape", c.base()))
                            .bearer_auth(k.expose())
                            .json(&json!({ "url": p.url, "formats": ["markdown"], "onlyMainContent": true })),
                    )
                    .await?;
                Ok(
                    json!({ "url": p.url, "title": v.pointer("/data/metadata/title"), "text": v.pointer("/data/markdown"), "untrusted": true }),
                )
            }
            "search" => {
                let q: Query = parse(input)?;
                let v = c
                    .send(
                        c.http()
                            .post(format!("{}/v2/search", c.base()))
                            .bearer_auth(k.expose())
                            .json(&json!({ "query": q.query, "limit": q.limit.unwrap_or(10).min(50) })),
                    )
                    .await?;
                let web = v.pointer("/data/web").or(v.get("data")).cloned().unwrap_or(json!([]));
                let results: Vec<Value> = web
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|r| json!({ "title": r["title"], "url": r["url"], "snippet": r["description"] }))
                    .collect();
                Ok(json!({ "results": results, "untrusted": true }))
            }
            v => Err(unknown_verb(&self.0.name, v)),
        }
    }
}

// ---------- Monid ----------

pub struct Monid(Manifest);

#[derive(Deserialize, JsonSchema)]
pub struct Inspect {
    pub provider: String,
    pub endpoint: String,
}
#[derive(Deserialize, JsonSchema)]
pub struct Run {
    pub provider: String,
    pub endpoint: String,
    /// Input as described by inspect.
    #[serde(default)]
    pub input: Value,
    #[serde(default)]
    pub key: Option<String>,
}

impl Monid {
    pub fn new() -> Self {
        Monid(Manifest {
            id: "monid".into(),
            name: "Monid".into(),
            enables: "Find and run paid data sources (company data, social profiles, listings) through one account.".into(),
            category: "research".into(),
            sign_in: vec![api_key("Monid", "From app.monid.ai, API keys (monid_live_...).")],
            scopes: vec![],
            cost: "Each run is charged to your Monid balance at the price inspect shows.".into(),
            setup: strings(&["Create an account at app.monid.ai and add balance.", "Create an API key and paste it here."]),
            capabilities: strings(&["find data sources", "company data", "enrich leads", "scrape social profiles"]),
            triggers: vec![],
            alternatives: strings(&["exa", "firecrawl"]),
            keywords: strings(&["data", "enrich", "lead data", "company data", "monid", "marketplace", "dataset"]),
            verification: Verification::Unverified,
            verification_note: Some("Request paths and headers follow Monid's quickstart; the shapes of its answers are not documented, so they are passed through unchanged.".into()),
            docs_url: "https://monid.ai/docs/guide/quickstart-api".into(),
            base_url: "https://api.monid.ai".into(),
            verbs: vec![
                verb::<Query>("discover", "Find Monid data sources", Effect::Fetch, "Data sources that match a description."),
                verb::<Inspect>("inspect", "Look at a Monid data source", Effect::Fetch, "What a source needs and what it costs."),
                verb::<Run>("run", "Run a Monid data source", Effect::Spend, "Run a source. This spends Monid balance.").timeout(180),
            ],
        })
    }
}

#[async_trait::async_trait]
impl Connector for Monid {
    fn manifest(&self) -> &Manifest {
        &self.0
    }
    async fn identify(&self, c: &Conn) -> Result<Identity> {
        check_key(&self.0.id, &c.base(), c.secret("key")?.expose()).await
    }
    async fn call(&self, c: &Conn, verb: &str, input: Value) -> Result<Value> {
        let k = c.secret("key")?;
        let body = match verb {
            "discover" => {
                let q: Query = parse(input)?;
                json!({ "query": q.query })
            }
            "inspect" => {
                let i: Inspect = parse(input)?;
                json!({ "provider": i.provider, "endpoint": i.endpoint })
            }
            "run" => {
                let r: Run = parse(input)?;
                json!({ "provider": r.provider, "endpoint": r.endpoint, "input": r.input })
            }
            v => return Err(unknown_verb(&self.0.name, v)),
        };
        let v = c
            .send(c.http().post(format!("{}/v1/{verb}", c.base())).bearer_auth(k.expose()).json(&body))
            .await?;
        Ok(json!({ "result": v, "untrusted": true, "id": v.get("id").or(v.get("run_id")) }))
    }
}

// A check may carry a real key. Never follow redirects or surface anything
// returned by the provider here. A refusal can include the submitted key.
pub(crate) async fn check_key(service: &str, origin: &str, key: &str) -> Result<Identity> {
    #[cfg(test)]
    assert!(origin.starts_with("http://127.0.0.1:"));
    let unavailable = || Error::new(Code::Unavailable, "Could not check this key. Try again later.");
    let http = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(12))
        .build()
        .map_err(|_| unavailable())?;
    let (name, req) = match service {
        // Exa rejects the empty query before running a search. A bad key
        // gets 401 or 403 instead. No search is charged.
        "exa" => ("Exa", http.post(format!("{origin}/search")).header("x-api-key", key).json(&json!({}))),
        "firecrawl" => ("Firecrawl", http.get(format!("{origin}/v2/team/credit-usage")).bearer_auth(key)),
        "monid" => (
            "Monid",
            http.post(format!("{origin}/v1/discover"))
                .bearer_auth(key)
                .json(&json!({"query":"company data"})),
        ),
        _ => return Err(unavailable()),
    };
    let response = req.send().await.map_err(|_| unavailable())?;
    let status = response.status();
    if matches!(status.as_u16(), 401 | 403) {
        return Err(Error::new(
            Code::AuthRequired,
            "The service did not accept this key. Check that it belongs to this service.",
        ));
    }
    if service == "exa" {
        if !matches!(status.as_u16(), 400 | 422) {
            return Err(unavailable());
        }
    } else if !status.is_success() || response.json::<Value>().await.ok().is_none_or(|v| !v.is_object()) {
        return Err(unavailable());
    }
    Ok(Identity { id: service.to_owned(), name: format!("{name} account"), ..Default::default() })
}
