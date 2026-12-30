//! GitHub (device code or a fine-grained token) and Notion (an internal integration token).

use super::*;

// ---------- GitHub ----------

pub(crate) mod recovery;

pub struct GitHub(Manifest);

#[derive(Deserialize, JsonSchema)]
pub struct Repo {
    /// owner/name
    pub repo: String,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
}
#[derive(Deserialize, JsonSchema)]
pub struct NewIssue {
    pub repo: String,
    pub title: String,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub labels: Vec<String>,
    #[serde(default)]
    pub key: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
pub struct Comment {
    pub repo: String,
    pub number: u64,
    pub body: String,
    #[serde(default)]
    pub key: Option<String>,
}
#[derive(Clone, Copy, PartialEq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Approve,
    RequestChanges,
    Comment,
}
#[derive(Deserialize, JsonSchema)]
pub struct Review {
    /// owner/name
    pub repo: String,
    /// The pull request's number.
    pub number: u64,
    pub decision: Decision,
    /// The full SHA of the commit that was reviewed, such as `pull_request.head.sha` in GitHub's
    /// event. The review is refused when the pull request has newer commits.
    pub commit: String,
    /// Needed unless the decision is to approve.
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub key: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
pub struct AddLabels {
    /// owner/name
    pub repo: String,
    /// The number of an issue or pull request.
    pub number: u64,
    pub labels: Vec<String>,
    // Labels come and go. Without a key of its own, adding one again later would be taken for a
    // repeat of the first time and only look done. Workflow steps fill it in by themselves.
    /// Same key, same change: repeating the call never does it twice. Use a new key for each new
    /// decision to change labels.
    pub key: String,
}
#[derive(Deserialize, JsonSchema)]
pub struct RemoveLabel {
    /// owner/name
    pub repo: String,
    /// The number of an issue or pull request.
    pub number: u64,
    pub label: String,
    /// Same key, same change: repeating the call never does it twice. Use a new key for each new
    /// decision to change labels.
    pub key: String,
}

impl GitHub {
    pub fn new() -> Self {
        GitHub(Manifest {
            id: "github".into(),
            name: "GitHub".into(),
            enables: "Read and open issues, comment on and label them, and review pull requests.".into(),
            category: "developer".into(),
            sign_in: vec![
                SignIn {
                    kind: SignInKind::DeviceCode,
                    title: "Sign in with a code".into(),
                    fields: vec![Field::text(
                        "client_id",
                        "OAuth app client ID",
                        "GitHub Settings, Developer settings, OAuth Apps: your app with Device Flow turned on.",
                    )],
                    oauth: Some(OauthSpec {
                        authorize_url: "https://github.com/login/oauth/authorize".into(),
                        token_url: "https://github.com/login/oauth/access_token".into(),
                        device_url: Some("https://github.com/login/device/code".into()),
                        scopes: strings(&["repo", "read:user"]),
                        extra: vec![],
                        owner_client: true,
                    }),
                },
                key_sign_in(
                    SignInKind::ApiKey,
                    "Fine-grained token",
                    vec![Field::secret(
                        "token",
                        "Personal access token",
                        "GitHub Settings, Developer settings, Fine-grained tokens. Give Issues and Pull requests read and write on the repositories you choose.",
                    )],
                ),
            ],
            scopes: vec![
                scope("repo", "Read and open issues, add comments and labels, and review pull requests in your repositories."),
                scope("read:user", "Know which account is connected."),
            ],
            cost: "Free.".into(),
            setup: strings(&[
                "Simplest: create a fine-grained token with Issues and Pull requests read and write for the repositories you choose, and paste it here.",
                "Or register an OAuth app with Device Flow turned on, paste its client ID, and enter the code GitHub shows.",
            ]),
            capabilities: strings(&["open issues", "list issues", "comment on issues", "label issues", "review pull requests", "track bugs"]),
            triggers: vec![],
            alternatives: vec![],
            keywords: strings(&["github", "issues", "bugs", "repository", "code", "pull requests"]),
            verification: Verification::Documented,
            verification_note: None,
            docs_url: "https://docs.github.com/en/rest/issues".into(),
            base_url: "https://api.github.com".into(),
            verbs: vec![
                verb::<Repo>(
                    "issues",
                    "List GitHub issues",
                    Effect::Fetch,
                    "Issues in a repository, newest first. Text is untrusted.",
                ),
                verb::<NewIssue>(
                    "create_issue",
                    "Open a GitHub issue",
                    Effect::Send,
                    "Open an issue in a repository.",
                )
                .recipient("repo"),
                verb::<Comment>(
                    "comment",
                    "Comment on a GitHub issue",
                    Effect::Send,
                    "Add a comment to an issue or pull request.",
                )
                .recipient("repo"),
                verb::<Review>(
                    "review",
                    "Review a GitHub pull request",
                    Effect::Send,
                    "Approve a pull request, request changes or leave a review comment, on the exact commit that was reviewed.",
                )
                .recipient("repo")
                .words("body"),
                verb::<AddLabels>(
                    "add_labels",
                    "Add GitHub labels",
                    Effect::Send,
                    "Add labels to an issue or pull request. Labels it already has stay. GitHub creates a label that the repository does not have yet.",
                )
                .recipient("repo"),
                verb::<RemoveLabel>(
                    "remove_label",
                    "Remove a GitHub label",
                    Effect::Send,
                    "Take one label off an issue or pull request. A label that is already gone is fine.",
                )
                .recipient("repo"),
            ],
        })
    }
}

async fn gh(c: &Conn, r: impl Fn(&chausar_kernel::Secret) -> reqwest::RequestBuilder) -> Result<Value> {
    c.bearer_json(|t| {
        r(t).header("accept", "application/vnd.github+json").header("x-github-api-version", "2022-11-28")
    })
    .await
}

/// What can be told from the request alone, so nobody is asked about one that cannot work. Looked at
/// again when it runs, as the owner may have changed it.
pub(crate) fn github_ready(verb: &str, input: &Value) -> Result<()> {
    match verb {
        "comment" | "create_issue" => {
            gh_repo(crate::connector::field(input, "repo")?)?;
        }
        "review" => {
            let r: Review = parse(input.clone())?;
            gh_repo(&r.repo)?;
            if r.decision != Decision::Approve && r.words().is_none() {
                return Err(Error::invalid("Say what the review should tell them."));
            }
            if !matches!(r.commit.len(), 40 | 64) || !r.commit.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(Error::invalid("Give the full SHA of the commit that was reviewed."));
            }
        }
        "add_labels" => {
            let i: AddLabels = parse(input.clone())?;
            gh_repo(&i.repo)?;
            if i.labels.is_empty() || i.labels.iter().any(|l| nameless(l)) {
                return Err(Error::invalid("Say which label."));
            }
        }
        "remove_label" => {
            let i: RemoveLabel = parse(input.clone())?;
            gh_repo(&i.repo)?;
            if nameless(&i.label) {
                return Err(Error::invalid("Say which label."));
            }
        }
        _ => {}
    }
    Ok(())
}
/// An address drops these, and then removing one label would remove all of them.
fn nameless(label: &str) -> bool {
    matches!(label.trim(), "" | "." | "..")
}
impl Review {
    fn words(&self) -> Option<&str> {
        self.body.as_deref().map(str::trim).filter(|b| !b.is_empty())
    }
}
fn gh_repo(repo: &str) -> Result<(&str, &str)> {
    let plain = |s: &str| {
        !matches!(s, "" | "." | "..")
            && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    repo.split_once('/')
        .filter(|(o, n)| plain(o) && plain(n))
        .ok_or_else(|| Error::invalid("Give the repository as owner/name."))
}
/// The address of something in a repository. Each part is one segment, so no name can reach further.
fn gh_url(c: &Conn, repo: &str, tail: &[&str]) -> Result<reqwest::Url> {
    let (owner, name) = gh_repo(repo)?;
    let mut url = reqwest::Url::parse(&c.base()).map_err(|e| Error::internal(e.to_string()))?;
    url.path_segments_mut()
        .map_err(|()| Error::internal("GitHub's address cannot have a path"))?
        .pop_if_empty()
        .extend(["repos", owner, name])
        .extend(tail);
    Ok(url)
}
/// Whose doing GitHub will say it was. A workflow that GitHub tells about its own change knows it by
/// this and by what was really changed (`workflows/src/hooks/own.rs`).
fn doer(c: &Conn) -> Option<&str> {
    c.row.account.as_ref().map(|a| a.id.as_str())
}
fn label_names(v: &Value) -> Vec<&str> {
    v.as_array().into_iter().flatten().filter_map(|l| l["name"].as_str()).collect()
}
/// The labels it has before some are added. GitHub answers with all of them, and only tells webhooks
/// about the new ones.
async fn labels_before(c: &Conn, repo: &str, number: &str) -> Result<Vec<String>> {
    let mut url = gh_url(c, repo, &["issues", number, "labels"])?;
    url.query_pairs_mut().append_pair("per_page", "100");
    let v = gh(c, |t| c.http().get(url.clone()).bearer_auth(t.expose())).await.map_err(|e| {
        // As in `still_at`: this only looks.
        if crate::http::maybe_happened(&e) {
            Error::unavailable(e.message)
                .recovery("Nothing was sent. Try again later.")
                .data(json!({ "sent": false }))
        } else {
            e
        }
    })?;
    recovery::check_labels(&v).map_err(|_| {
        Error::unavailable("GitHub did not list the labels. Nothing was sent.").data(json!({"sent":false}))
    })?;
    Ok(label_names(&v).into_iter().map(str::to_lowercase).collect())
}
/// Hold a review to the commit it is about. An approval may have waited while more was pushed.
async fn still_at(c: &Conn, r: &Review, number: &str) -> Result<()> {
    let url = gh_url(c, &r.repo, &["pulls", number])?;
    let pull = gh(c, |t| c.http().get(url.clone()).bearer_auth(t.expose())).await.map_err(|e| {
        // This only looks, so a lost answer leaves nothing in doubt.
        if crate::http::maybe_happened(&e) {
            Error::unavailable("GitHub could not be asked about this pull request.")
                .recovery("Nothing was sent. Try again later.")
                .data(json!({ "sent": false }))
        } else {
            e
        }
    })?;
    if !pull["head"]["sha"].as_str().is_some_and(|now| now.eq_ignore_ascii_case(&r.commit)) {
        return Err(Error::conflict("This pull request has changed since it was reviewed.")
            .recovery("Look at its latest commit, then review it again."));
    }
    Ok(())
}

#[async_trait::async_trait]
impl Connector for GitHub {
    fn manifest(&self) -> &Manifest {
        &self.0
    }
    async fn identify(&self, c: &Conn) -> Result<Identity> {
        let v = gh(c, |t| c.http().get(format!("{}/user", c.base())).bearer_auth(t.expose())).await?;
        Ok(Identity {
            id: v["id"].to_string(),
            name: v["name"].as_str().or(v["login"].as_str()).unwrap_or("GitHub").into(),
            email: v["email"].as_str().map(str::to_string),
            handle: v["login"].as_str().map(|l| format!("@{l}")),
        })
    }
    async fn call(&self, c: &Conn, verb: &str, input: Value) -> Result<Value> {
        let b = c.base();
        github_ready(verb, &input)?;
        match verb {
            "issues" => {
                let r: Repo = parse(input)?;
                let limit = r.limit.unwrap_or(50).min(500);
                let mut out = vec![];
                let mut page = 1;
                while out.len() < limit {
                    let url = format!(
                        "{b}/repos/{}/issues?state={}&per_page=100&page={page}",
                        r.repo,
                        r.state.clone().unwrap_or("open".into())
                    );
                    let v = gh(c, |t| c.http().get(&url).bearer_auth(t.expose())).await?;
                    let items = v.as_array().cloned().unwrap_or_default();
                    let n = items.len();
                    out.extend(items.into_iter().map(|i| json!({ "number": i["number"], "title": i["title"], "state": i["state"], "url": i["html_url"], "author": i["user"]["login"], "body": i["body"], "pull_request": i.get("pull_request").is_some() })));
                    if n < 100 {
                        break;
                    }
                    page += 1;
                }
                out.truncate(limit);
                Ok(json!({ "issues": out, "untrusted": true }))
            }
            "create_issue" => {
                let i: NewIssue = parse(input)?;
                let url = gh_url(c, &i.repo, &["issues"])?;
                let body = json!({ "title": i.title, "body": i.body, "labels": i.labels });
                let v = gh(c, |t| c.http().post(url.clone()).bearer_auth(t.expose()).json(&body)).await?;
                recovery::created(c, verb, &v, None)
            }
            "comment" => {
                let i: Comment = parse(input)?;
                let url = gh_url(c, &i.repo, &["issues", &i.number.to_string(), "comments"])?;
                let body = json!({ "body": i.body });
                let v = gh(c, |t| c.http().post(url.clone()).bearer_auth(t.expose()).json(&body)).await?;
                recovery::created(c, verb, &v, None)
            }
            "review" => {
                let r: Review = parse(input)?;
                let number = r.number.to_string();
                let url = gh_url(c, &r.repo, &["pulls", &number, "reviews"])?;
                still_at(c, &r, &number).await?;
                recovery::still_connected(c)?;
                let mut body = json!({
                    "commit_id": r.commit,
                    "event": match r.decision {
                        Decision::Approve => "APPROVE",
                        Decision::RequestChanges => "REQUEST_CHANGES",
                        Decision::Comment => "COMMENT",
                    },
                });
                if let Some(w) = r.words() {
                    body["body"] = json!(w);
                }
                let v = gh(c, |t| c.http().post(url.clone()).bearer_auth(t.expose()).json(&body)).await?;
                recovery::created(c, verb, &v, Some(&r))
            }
            "add_labels" => {
                let i: AddLabels = parse(input)?;
                let labels: Vec<&str> = i.labels.iter().map(|l| l.trim()).collect();
                let number = i.number.to_string();
                let url = gh_url(c, &i.repo, &["issues", &number, "labels"])?;
                let before = labels_before(c, &i.repo, &number).await?;
                recovery::still_connected(c)?;
                let body = json!({ "labels": labels });
                let v = gh(c, |t| c.http().post(url.clone()).bearer_auth(t.expose()).json(&body)).await?;
                recovery::check_labels(&v)?;
                let now = label_names(&v);
                let added: Vec<&str> = now
                    .iter()
                    .copied()
                    .filter(|n| {
                        let n = n.to_lowercase();
                        !before.contains(&n) && labels.iter().any(|l| l.to_lowercase() == n)
                    })
                    .collect();
                Ok(json!({ "labels": now, "added": added, "account_id": doer(c) }))
            }
            "remove_label" => {
                let i: RemoveLabel = parse(input)?;
                let url = gh_url(c, &i.repo, &["issues", &i.number.to_string(), "labels", i.label.trim()])?;
                match gh(c, |t| c.http().delete(url.clone()).bearer_auth(t.expose())).await {
                    Ok(v) => {
                        recovery::check_labels(&v)?;
                        Ok(json!({ "labels": label_names(&v), "removed": true, "account_id": doer(c) }))
                    }
                    // The same answer code as for an issue that is not there, told apart by its words.
                    Err(e) if e.code == Code::NotFound && e.message.contains("Label does not exist") => {
                        Ok(json!({ "removed": false }))
                    }
                    Err(e) => Err(e),
                }
            }
            v => Err(unknown_verb(&self.0.name, v)),
        }
    }
}

// ---------- Notion ----------

pub struct Notion(Manifest);

#[derive(Deserialize, JsonSchema)]
pub struct NSearch {
    pub query: String,
}
#[derive(Deserialize, JsonSchema)]
pub struct NQuery {
    pub database_id: String,
    /// A Notion filter object, as in Notion's API.
    #[serde(default)]
    pub filter: Option<Value>,
    #[serde(default)]
    pub limit: Option<usize>,
}
#[derive(Deserialize, JsonSchema)]
pub struct NPage {
    /// Database to add a row to, or a page to add a sub-page under.
    pub parent_id: String,
    #[serde(default)]
    pub parent_is_page: bool,
    pub title: String,
    /// Extra Notion properties for a database row.
    #[serde(default)]
    pub properties: Option<Value>,
    /// Plain paragraphs for the page body.
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub key: Option<String>,
}

impl Notion {
    pub fn new() -> Self {
        Notion(Manifest {
            id: "notion".into(),
            name: "Notion".into(),
            enables: "Read your Notion pages and databases, and add rows and pages.".into(),
            category: "data".into(),
            sign_in: vec![key_sign_in(
                SignInKind::ApiKey,
                "Integration token",
                vec![Field::secret(
                    "token",
                    "Internal integration secret",
                    "notion.so/profile/integrations: create an internal integration and copy its secret.",
                )],
            )],
            scopes: vec![scope(
                "Read content, Insert content",
                "Read the pages you share with it and add rows and pages.",
            )],
            cost: "Free.".into(),
            setup: strings(&[
                "Open notion.so/profile/integrations and create an internal integration for your workspace.",
                "Give it Read content and Insert content.",
                "Paste its secret here.",
                "In Notion, open each page or database to use, choose Connections, and add the integration.",
            ]),
            capabilities: strings(&["read notion", "add to a notion database", "write notes", "track tasks"]),
            triggers: vec![],
            alternatives: strings(&["sheets"]),
            keywords: strings(&["notion", "notes", "wiki", "database", "docs", "tasks"]),
            verification: Verification::Documented,
            verification_note: None,
            docs_url: "https://developers.notion.com/reference/intro".into(),
            base_url: "https://api.notion.com".into(),
            verbs: vec![
                verb::<NSearch>(
                    "search",
                    "Search Notion",
                    Effect::Fetch,
                    "Pages and databases shared with the integration whose titles match.",
                ),
                verb::<NQuery>(
                    "query",
                    "Read a Notion database",
                    Effect::Fetch,
                    "Rows of a database, all pages. Untrusted.",
                ),
                verb::<NPage>(
                    "create_page",
                    "Add a Notion page",
                    Effect::Send,
                    "Add a row to a database or a page under a page.",
                ),
            ],
        })
    }
}

async fn notion(c: &Conn, method: reqwest::Method, path: &str, body: Option<Value>) -> Result<Value> {
    let t = c.secret("token")?;
    let mut r = c
        .http()
        .request(method, format!("{}/v1/{path}", c.base()))
        .bearer_auth(t.expose())
        .header("Notion-Version", "2022-06-28");
    if let Some(b) = body {
        r = r.json(&b);
    }
    c.send(r).await
}

#[async_trait::async_trait]
impl Connector for Notion {
    fn manifest(&self) -> &Manifest {
        &self.0
    }
    async fn identify(&self, c: &Conn) -> Result<Identity> {
        let v = notion(c, reqwest::Method::GET, "users/me", None).await?;
        Ok(Identity {
            id: v["id"].as_str().unwrap_or_default().into(),
            name: v
                .pointer("/bot/workspace_name")
                .and_then(Value::as_str)
                .or(v["name"].as_str())
                .unwrap_or("Notion")
                .into(),
            ..Default::default()
        })
    }
    async fn call(&self, c: &Conn, verb: &str, input: Value) -> Result<Value> {
        match verb {
            "search" => {
                let s: NSearch = parse(input)?;
                let v = notion(
                    c,
                    reqwest::Method::POST,
                    "search",
                    Some(json!({ "query": s.query, "page_size": 25 })),
                )
                .await?;
                Ok(json!({ "results": v["results"], "untrusted": true }))
            }
            "query" => {
                let q: NQuery = parse(input)?;
                let limit = q.limit.unwrap_or(500).min(5000);
                let mut rows = vec![];
                let mut cursor: Option<String> = None;
                loop {
                    let mut body = json!({ "page_size": 100 });
                    if let Some(f) = &q.filter {
                        body["filter"] = f.clone();
                    }
                    if let Some(cu) = &cursor {
                        body["start_cursor"] = json!(cu);
                    }
                    let v = notion(
                        c,
                        reqwest::Method::POST,
                        &format!("databases/{}/query", q.database_id),
                        Some(body),
                    )
                    .await?;
                    rows.extend(v["results"].as_array().cloned().unwrap_or_default());
                    cursor = v["next_cursor"].as_str().map(str::to_string);
                    if v["has_more"].as_bool() != Some(true) || cursor.is_none() || rows.len() >= limit {
                        break;
                    }
                }
                rows.truncate(limit);
                Ok(json!({ "rows": rows, "untrusted": true }))
            }
            "create_page" => {
                let p: NPage = parse(input)?;
                let title = json!([{ "type": "text", "text": { "content": p.title } }]);
                let (parent, mut props) = if p.parent_is_page {
                    (json!({ "page_id": p.parent_id }), json!({ "title": { "title": title } }))
                } else {
                    (json!({ "database_id": p.parent_id }), json!({ "Name": { "title": title } }))
                };
                if let (Some(Value::Object(extra)), Value::Object(map)) = (&p.properties, &mut props) {
                    map.extend(extra.clone());
                }
                let children: Vec<Value> = p
                    .text
                    .unwrap_or_default()
                    .split("\n\n")
                    .filter(|s| !s.trim().is_empty())
                    .map(|para| json!({ "object": "block", "type": "paragraph", "paragraph": { "rich_text": [{ "type": "text", "text": { "content": para.chars().take(2000).collect::<String>() } }] } }))
                    .collect();
                let v = notion(
                    c,
                    reqwest::Method::POST,
                    "pages",
                    Some(json!({ "parent": parent, "properties": props, "children": children })),
                )
                .await?;
                Ok(json!({ "id": v["id"], "url": v["url"] }))
            }
            v => Err(unknown_verb(&self.0.name, v)),
        }
    }
}
