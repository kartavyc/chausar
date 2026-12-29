//! Reading the web without an account: fetch a page and extract its readable text, and search
//! Wikipedia through its public API (allowed for automated use with an identifying User-Agent).

use super::*;

mod stock;

pub struct Web(Manifest);

#[derive(Deserialize, JsonSchema)]
pub struct Fetch {
    /// http or https address.
    pub url: String,
    /// Longest text to return (default 20000 characters).
    #[serde(default)]
    pub max_chars: Option<usize>,
    /// Exact product variant SKU, ID or full name. Returns only the observed availability.
    #[serde(default)]
    pub stock_variant: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
pub struct Search {
    pub query: String,
    #[serde(default)]
    pub limit: Option<u32>,
}

impl Web {
    pub fn new() -> Self {
        Web(Manifest {
            id: "web".into(),
            name: "Web pages".into(),
            enables: "Read any public web page as clean text, and search Wikipedia, without an account.".into(),
            category: "research".into(),
            sign_in: vec![no_sign_in()],
            scopes: vec![],
            cost: "Free.".into(),
            setup: strings(&["Nothing to set up. For whole-web search, connect Exa or Firecrawl."]),
            capabilities: strings(&["read a web page", "extract article text", "search wikipedia", "look up facts"]),
            triggers: vec![],
            alternatives: strings(&["exa", "firecrawl", "rss"]),
            keywords: strings(&["web page", "website", "read page", "fetch url", "wikipedia", "look up", "research", "web search", "search the web"]),
            verification: Verification::Documented,
            verification_note: Some("Search covers Wikipedia only: no general web search engine allows automated use without an account.".into()),
            docs_url: "https://www.mediawiki.org/wiki/API:Search".into(),
            base_url: "https://en.wikipedia.org".into(),
            verbs: vec![
                verb::<Fetch>("fetch", "Read a web page", Effect::Fetch, "Read a public page as untrusted text. Reuse exact links from the result. A new address with a query or personal data may need approval.").timeout(60).address("url"),
                verb::<Search>("search", "Search Wikipedia", Effect::Fetch, "Search Wikipedia articles. Returns titles, links and short snippets."),
            ],
        })
    }
}

/// Open an address that came from an agent, a page, a feed or a record: only public places,
/// checked again after every redirect (see `chausar_net`).
pub async fn guarded(c: &Conn, mut r: chausar_net::Request) -> Result<chausar_net::Answer> {
    if let Some(t) = c.row.config.get("timeout_seconds").and_then(Value::as_u64) {
        r.timeout = std::time::Duration::from_secs(t.max(1));
    }
    chausar_net::send(r, &c.guard()).await
}

/// Title and main text of an HTML page.
pub fn readable(html: &str) -> (Option<String>, String) {
    article(&scraper::Html::parse_document(html))
}

fn article(doc: &scraper::Html) -> (Option<String>, String) {
    let sel = |s: &str| scraper::Selector::parse(s).ok();
    let title = sel("meta[property='og:title']")
        .and_then(|s| doc.select(&s).next().and_then(|e| e.value().attr("content").map(str::to_string)))
        .or_else(|| {
            sel("title")
                .and_then(|s| doc.select(&s).next().map(|e| e.text().collect::<String>().trim().to_string()))
        })
        .filter(|t| !t.is_empty());
    let root = ["article", "main", "[role=main]", "body"]
        .iter()
        .filter_map(|s| sel(s))
        .find_map(|s| doc.select(&s).next());
    let Some(root) = root else { return (title, String::new()) };
    let skip = [
        "script", "style", "noscript", "nav", "footer", "header", "aside", "form", "svg", "button", "iframe",
    ];
    let blocks = [
        "p",
        "h1",
        "h2",
        "h3",
        "h4",
        "h5",
        "h6",
        "li",
        "pre",
        "blockquote",
        "td",
        "th",
        "dt",
        "dd",
        "figcaption",
    ];
    let mut out: Vec<String> = Vec::new();
    for node in root.descendants() {
        let Some(el) = scraper::ElementRef::wrap(node) else { continue };
        let name = el.value().name();
        if !blocks.contains(&name) {
            continue;
        }
        // Skip text inside unwanted containers and nested blocks (the outer block has it).
        let hidden = el.ancestors().filter_map(scraper::ElementRef::wrap).any(|a| {
            skip.contains(&a.value().name()) || (blocks.contains(&a.value().name()) && a.id() != el.id())
        });
        if hidden {
            continue;
        }
        let text = el.text().collect::<Vec<_>>().join(" ");
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() {
            continue;
        }
        let line = match name {
            "h1" => format!("# {text}"),
            "h2" => format!("## {text}"),
            "h3" | "h4" | "h5" | "h6" => format!("### {text}"),
            "li" => format!("- {text}"),
            _ => text,
        };
        out.push(line);
    }
    if out.is_empty() {
        let t = root.text().collect::<Vec<_>>().join(" ");
        out.push(t.split_whitespace().collect::<Vec<_>>().join(" "));
    }
    (title, out.join("\n\n"))
}

/// The body of a public page as text.
pub async fn fetch_raw(c: &Conn, url: &str) -> Result<String> {
    let v = fetch_inner(c, url).await?;
    Ok(v.3)
}

fn page_url(raw: &str) -> Result<url::Url> {
    let u = url::Url::parse(raw).map_err(|_| Error::invalid("That is not a web address."))?;
    if !matches!(u.scheme(), "http" | "https") {
        return Err(Error::invalid("Only http and https pages can be read."));
    }
    Ok(u)
}

pub(crate) fn public_url(raw: &str) -> Result<url::Url> {
    let u = page_url(raw)?;
    chausar_net::seen::check_page(&u)?;
    Ok(u)
}

async fn fetch_inner(c: &Conn, url: &str) -> Result<(u16, String, String, String)> {
    let u = if c.manifest.id == "web" { public_url(url)? } else { page_url(url)? };
    let mut req = chausar_net::Request::get(u.clone());
    req.headers.insert(
        "accept",
        reqwest::header::HeaderValue::from_static(
            "text/html,application/xhtml+xml,text/plain;q=0.9,*/*;q=0.5",
        ),
    );
    let r = if c.manifest.id == "web" {
        if let Some(t) = c.row.config.get("timeout_seconds").and_then(Value::as_u64) {
            req.timeout = std::time::Duration::from_secs(t.max(1));
        }
        chausar_net::send_page(req, &c.guard()).await?
    } else {
        guarded(c, req).await?
    };
    let ctype = r.header("content-type").unwrap_or("").to_lowercase();
    if !(200..300).contains(&r.status) {
        return Err(crate::http::status(u.host_str().unwrap_or("The site"), "web", r.status, "", None));
    }
    Ok((r.status, r.url.to_string(), ctype, r.text()))
}

pub async fn fetch_page(c: &Conn, url: &str, max: usize) -> Result<Value> {
    let (status, final_url, ctype, body) = fetch_inner(c, url).await?;
    let mut links = Vec::new();
    let (title, text) = if ctype.contains("html") || body.trim_start().starts_with('<') {
        let doc = scraper::Html::parse_document(&body);
        if let Ok(base) = url::Url::parse(&final_url) {
            links = page_links(&doc, &base, max.min(4096));
        }
        article(&doc)
    } else {
        (None, body)
    };
    let truncated = text.chars().count() > max;
    let text: String = text.chars().take(max).collect();
    let mut result = json!({ "url": url, "final_url": final_url, "status": status, "title": title, "text": text, "truncated": truncated, "untrusted": true });
    if !links.is_empty() {
        result["links"] = json!(links);
    }
    Ok(result)
}

// Keep exact, bounded source links alongside the text. The address ledger sees
// these after a successful read, so following a real listing does not consume
// the daily allowance for addresses an agent invented.
fn page_links(doc: &scraper::Html, page: &url::Url, mut budget: usize) -> Vec<String> {
    let mut links = Vec::new();
    let selector = |s| scraper::Selector::parse(s).expect("static selector");
    let base = doc
        .select(&selector("base[href]"))
        .next()
        .and_then(|b| page.join(b.attr("href")?).ok())
        .unwrap_or_else(|| page.clone());
    let skip = selector("form, [hidden], [aria-hidden=true], template, noscript, nav, footer, header");
    for a in doc.select(&selector("a[href]")).take(500) {
        if a.ancestors()
            .chain(std::iter::once(*a))
            .filter_map(scraper::ElementRef::wrap)
            .any(|parent| skip.matches(&parent))
            || a.attr("download").is_some()
            || a.attr("onclick").is_some()
            || !a.text().any(|s| !s.trim().is_empty())
        {
            continue;
        }
        let Some(link) = a.attr("href").and_then(|s| base.join(s).ok()) else { continue };
        if !chausar_net::seen::plain_link(page, &link)
            || link == *page
            || link.as_str().len() > budget
            || links.iter().any(|s| s == link.as_str())
        {
            continue;
        }
        budget -= link.as_str().len();
        links.push(link.to_string());
        if links.len() == 24 {
            break;
        }
    }
    links
}

#[async_trait::async_trait]
impl Connector for Web {
    fn manifest(&self) -> &Manifest {
        &self.0
    }
    async fn identify(&self, _: &Conn) -> Result<Identity> {
        Ok(Identity { id: "web".into(), name: "Public web".into(), ..Default::default() })
    }
    async fn call(&self, c: &Conn, verb: &str, input: Value) -> Result<Value> {
        match verb {
            "fetch" => {
                let i: Fetch = parse(input)?;
                public_url(&i.url)?;
                match i.stock_variant {
                    Some(variant) => stock::fetch(c, &i.url, &variant).await,
                    None => fetch_page(c, &i.url, i.max_chars.unwrap_or(20_000)).await,
                }
            }
            "search" => {
                let i: Search = parse(input)?;
                let v = c
                    .send(c.http().get(format!("{}/w/api.php", c.base())).query(&[
                        ("action", "query"),
                        ("list", "search"),
                        ("format", "json"),
                        ("srsearch", i.query.as_str()),
                        ("srlimit", &i.limit.unwrap_or(10).min(50).to_string()),
                    ]))
                    .await?;
                let base = c.base();
                let results: Vec<Value> = v
                    .pointer("/query/search")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .map(|r| {
                                let title = r["title"].as_str().unwrap_or_default();
                                let snippet = readable(&format!("<p>{}</p>", r["snippet"].as_str().unwrap_or_default())).1;
                                json!({ "title": title, "url": format!("{base}/wiki/{}", title.replace(' ', "_")), "snippet": snippet, "source": "wikipedia" })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                Ok(json!({ "results": results, "untrusted": true }))
            }
            v => Err(unknown_verb(&self.0.name, v)),
        }
    }
}
