//! RSS and Atom feeds, and plain JSON endpoints, without an account.

use super::*;

pub struct Rss(Manifest);

#[derive(Deserialize, JsonSchema)]
pub struct Feed {
    pub url: String,
    #[serde(default)]
    pub limit: Option<usize>,
}
#[derive(Deserialize, JsonSchema)]
pub struct HttpGet {
    /// A public http or https address that answers with JSON or text.
    pub url: String,
}

impl Rss {
    pub fn new() -> Self {
        Rss(Manifest {
            id: "rss".into(),
            name: "Feeds".into(),
            enables:
                "Follow news, blogs and podcasts through RSS or Atom feeds, and read public JSON addresses."
                    .into(),
            category: "research".into(),
            sign_in: vec![no_sign_in()],
            scopes: vec![],
            cost: "Free.".into(),
            setup: strings(&["Nothing to set up. Most blogs publish a feed at /feed or /rss."]),
            capabilities: strings(&[
                "follow news",
                "read a blog feed",
                "watch a website for new posts",
                "read a json api",
            ]),
            triggers: vec![],
            alternatives: strings(&["web"]),
            keywords: strings(&["rss", "atom", "feed", "news", "blog", "podcast", "json", "api", "http"]),
            verification: Verification::Documented,
            verification_note: None,
            docs_url: "https://www.rssboard.org/rss-specification".into(),
            base_url: String::new(),
            verbs: vec![
                verb::<Feed>(
                    "read",
                    "Read a feed",
                    Effect::Fetch,
                    "Newest entries of an RSS or Atom feed. Untrusted.",
                )
                .address("url"),
                verb::<HttpGet>(
                    "get",
                    "Read a public address",
                    Effect::Fetch,
                    "Fetch a public address and return its JSON or text. Untrusted.",
                )
                .address("url"),
            ],
        })
    }
}

async fn body(c: &Conn, url: &str) -> Result<(String, Vec<u8>)> {
    let u = url::Url::parse(url).map_err(|_| Error::invalid("That is not a web address."))?;
    if !matches!(u.scheme(), "http" | "https") {
        return Err(Error::invalid("Only http and https addresses can be read."));
    }
    let r = super::web::guarded(c, chausar_net::Request::get(u)).await?;
    if !(200..300).contains(&r.status) {
        return Err(crate::http::status("The site", "rss", r.status, "", None));
    }
    let ctype = r.header("content-type").unwrap_or_default().to_string();
    Ok((ctype, r.body))
}

#[async_trait::async_trait]
impl Connector for Rss {
    fn manifest(&self) -> &Manifest {
        &self.0
    }
    async fn identify(&self, _: &Conn) -> Result<Identity> {
        Ok(Identity { id: "rss".into(), name: "Public feeds".into(), ..Default::default() })
    }
    async fn call(&self, c: &Conn, verb: &str, input: Value) -> Result<Value> {
        match verb {
            "read" => {
                let f: Feed = parse(input)?;
                let (_, bytes) = body(c, &f.url).await?;
                let feed = feed_rs::parser::parse(&bytes[..])
                    .map_err(|e| Error::invalid("That address is not an RSS or Atom feed.").detail(e))?;
                let mut entries: Vec<Value> = feed
                    .entries
                    .iter()
                    .map(|e| {
                        let text = e.summary.as_ref().map(|s| s.content.clone()).or(e.content.as_ref().and_then(|c| c.body.clone())).unwrap_or_default();
                        json!({
                            "id": e.id, "title": e.title.as_ref().map(|t| t.content.clone()),
                            "url": e.links.first().map(|l| l.href.clone()),
                            "published": e.published.as_ref().or(e.updated.as_ref()).map(|d| d.timestamp().as_millisecond()),
                            "summary": super::web::readable(&format!("<body><p>{text}</p></body>")).1.chars().take(2000).collect::<String>(),
                        })
                    })
                    .collect();
                entries.sort_by_key(|e| std::cmp::Reverse(e["published"].as_i64().unwrap_or(0)));
                entries.truncate(f.limit.unwrap_or(30));
                Ok(json!({ "title": feed.title.map(|t| t.content), "entries": entries, "untrusted": true }))
            }
            "get" => {
                let g: HttpGet = parse(input)?;
                let (ctype, bytes) = body(c, &g.url).await?;
                let text = String::from_utf8_lossy(&bytes).to_string();
                let data = if ctype.contains("json") {
                    serde_json::from_str(&text).unwrap_or(Value::String(text))
                } else {
                    Value::String(text.chars().take(100_000).collect())
                };
                Ok(json!({ "url": g.url, "content_type": ctype, "data": data, "untrusted": true }))
            }
            v => Err(unknown_verb(&self.0.name, v)),
        }
    }
}
