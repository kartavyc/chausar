//! Facebook Pages and Instagram through Meta's Graph API, for posting (docs/research/social-instagram-facebook.md).
//! Facebook takes the file's bytes; Instagram takes an image only from a public address, which this
//! computer does not have, so an Instagram post needs `public_url` that the owner made themselves.

use super::*;
use base64::Engine;

pub struct FacebookPage(Manifest);
pub struct Instagram(Manifest);

#[derive(Deserialize, JsonSchema)]
pub struct File {
    pub name: String,
    pub mime: String,
    /// File contents, base64.
    pub base64: String,
}

#[derive(Deserialize, JsonSchema)]
pub struct Post {
    /// The words of the post.
    pub text: String,
    /// A picture, as it is read when the post goes. Facebook takes its bytes.
    #[serde(default)]
    pub attachments: Vec<File>,
    /// Words for people who cannot see the picture.
    #[serde(default)]
    pub alt_text: Option<String>,
    /// Instagram only: where the picture can be fetched from the public internet, put there by the owner.
    #[serde(default)]
    pub public_url: Option<String>,
    #[serde(default)]
    pub key: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
pub struct Find {
    /// The words of a post to look for among the account's latest posts.
    pub text: String,
}
#[derive(Deserialize, JsonSchema)]
pub struct Empty {}

fn fields(kind: &str, id_label: &str, id_help: &str) -> Vec<Field> {
    vec![
        Field::secret(
            "token",
            "Access token",
            &format!("A {kind} access token with permission to post, from your Meta app."),
        ),
        Field::text("page_id", id_label, id_help),
    ]
}

fn manifest(
    id: &str,
    name: &str,
    enables: &str,
    id_label: &str,
    id_help: &str,
    caps: &[&str],
    verbs: Vec<Verb>,
) -> Manifest {
    Manifest {
        id: id.into(),
        name: name.into(),
        enables: enables.into(),
        category: "social".into(),
        sign_in: vec![key_sign_in(
            SignInKind::ApiKey,
            "Access token from your Meta app",
            fields(name, id_label, id_help),
        )],
        scopes: vec![
            scope("pages_manage_posts", "Publish posts to the Page."),
            scope("pages_read_engagement", "Find a post again."),
        ],
        cost: "Free; Meta limits how many posts an account makes in a day.".into(),
        setup: strings(&[
            "Register an app at developers.facebook.com and ask Meta for the posting permissions (Meta reviews this).",
            "Create an access token for the Page and copy it here with the Page's id.",
            "This is the client's account: say whose it is in Connections after you connect it.",
        ]),
        capabilities: strings(caps),
        triggers: vec![],
        alternatives: strings(&["instagram", "facebook_page"]),
        keywords: strings(&["post", "social media", "facebook", "instagram", "publish"]),
        verification: Verification::Unverified,
        verification_note: Some(
            "Written from Meta's pages read on 17 December 2026; not run against the live service.".into(),
        ),
        docs_url: "https://developers.facebook.com/docs/graph-api".into(),
        base_url: "https://graph.facebook.com/v21.0".into(),
        verbs,
    }
}

impl FacebookPage {
    pub fn new() -> Self {
        FacebookPage(manifest(
            "facebook_page",
            "Facebook Page",
            "Post pictures and text to a Facebook Page.",
            "Page id",
            "On the Page, under About, or in Meta Business Suite.",
            &["post to a facebook page", "publish a picture"],
            vec![
                verb::<Post>(
                    "post",
                    "Post to the Page",
                    Effect::Publish,
                    "Publish a post, with a picture if there is one, on the Page.",
                )
                .words("text"),
                verb::<Find>(
                    "find",
                    "Find a post on the Page",
                    Effect::Fetch,
                    "Look for a post with these words among the Page's latest posts.",
                ),
                verb::<Empty>("me", "Which Page this is", Effect::Fetch, "The Page's name."),
            ],
        ))
    }
}
impl Instagram {
    pub fn new() -> Self {
        Instagram(manifest(
            "instagram",
            "Instagram",
            "Post a picture to an Instagram professional account.",
            "Instagram account id",
            "The id of the professional account that is linked to your Page.",
            &["post to instagram", "publish a picture"],
            vec![
                verb::<Post>(
                    "post",
                    "Post to Instagram",
                    Effect::Publish,
                    "Publish a picture from a public address, with words, on the account.",
                )
                .words("text")
                .address("public_url"),
                verb::<Find>(
                    "find",
                    "Find a post on Instagram",
                    Effect::Fetch,
                    "Look for a post with these words among the account's latest posts.",
                ),
                verb::<Empty>("me", "Which account this is", Effect::Fetch, "The account's name."),
            ],
        ))
    }
}

fn id(c: &Conn) -> Result<String> {
    c.config_str("page_id").ok_or_else(|| Error::invalid("Paste the account's id."))
}

fn get(c: &Conn, path: &str, extra: &[(&str, &str)]) -> Result<reqwest::RequestBuilder> {
    let t = c.secret("token")?;
    let mut q: Vec<(String, String)> = vec![("access_token".into(), t.expose().to_string())];
    q.extend(extra.iter().map(|(k, v)| (k.to_string(), v.to_string())));
    Ok(c.http().get(format!("{}/{path}", c.base())).query(&q))
}

async fn name_of(c: &Conn) -> Result<Identity> {
    let i = id(c)?;
    let v = c.send(get(c, &i, &[("fields", "id,name,username")])?).await?;
    Ok(Identity {
        id: i,
        name: v["name"].as_str().or(v["username"].as_str()).unwrap_or("Account").into(),
        email: None,
        handle: v["username"].as_str().map(|u| format!("@{u}")),
    })
}

/// The latest posts' ids and words, to look for one among them.
async fn latest(c: &Conn, ig: bool) -> Result<Vec<Value>> {
    let i = id(c)?;
    let (edge, fields) = if ig {
        ("media", "id,caption,permalink,timestamp")
    } else {
        ("posts", "id,message,permalink_url,created_time")
    };
    let v = c.send(get(c, &format!("{i}/{edge}"), &[("fields", fields), ("limit", "25")])?).await?;
    Ok(v["data"].as_array().cloned().unwrap_or_default())
}

fn found(c: &Conn, ig: bool, list: &[Value], text: &str) -> Value {
    let key = if ig { "caption" } else { "message" };
    let link = if ig { "permalink" } else { "permalink_url" };
    let want = text.trim();
    match list.iter().find(|p| p[key].as_str().map(str::trim) == Some(want)) {
        Some(p) => json!({ "found": true, "id": p["id"], "link": p[link], "account": c.row.id }),
        None => json!({ "found": false }),
    }
}

#[async_trait::async_trait]
impl Connector for FacebookPage {
    fn manifest(&self) -> &Manifest {
        &self.0
    }
    async fn identify(&self, c: &Conn) -> Result<Identity> {
        name_of(c).await
    }
    async fn call(&self, c: &Conn, verb: &str, input: Value) -> Result<Value> {
        match verb {
            "post" => {
                let i: Post = parse(input)?;
                let page = id(c)?;
                let t = c.secret("token")?;
                let v = if let Some(f) = i.attachments.first() {
                    let bytes = base64::engine::general_purpose::STANDARD
                        .decode(&f.base64)
                        .map_err(|_| Error::invalid("The picture cannot be read."))?;
                    let part = reqwest::multipart::Part::bytes(bytes)
                        .file_name(f.name.clone())
                        .mime_str(&f.mime)
                        .map_err(|_| Error::invalid("The picture's type is not one Facebook takes."))?;
                    let mut form = reqwest::multipart::Form::new()
                        .part("source", part)
                        .text("caption", i.text.clone())
                        .text("access_token", t.expose().to_string());
                    if let Some(a) = i.alt_text.as_deref().filter(|a| !a.trim().is_empty()) {
                        form = form.text("alt_text_custom", a.to_string());
                    }
                    c.send(c.http().post(format!("{}/{page}/photos", c.base())).multipart(form)).await?
                } else {
                    c.send(
                        c.http()
                            .post(format!("{}/{page}/feed", c.base()))
                            .form(&[("message", i.text.as_str()), ("access_token", t.expose())]),
                    )
                    .await?
                };
                let post = v["post_id"].as_str().or(v["id"].as_str()).unwrap_or_default().to_string();
                Ok(json!({ "id": post, "link": format!("https://www.facebook.com/{post}") }))
            }
            "find" => {
                let i: Find = parse(input)?;
                Ok(found(c, false, &latest(c, false).await?, &i.text))
            }
            "me" => Ok(serde_json::to_value(name_of(c).await?)?),
            v => Err(unknown_verb(&self.0.name, v)),
        }
    }
}

#[async_trait::async_trait]
impl Connector for Instagram {
    fn manifest(&self) -> &Manifest {
        &self.0
    }
    async fn identify(&self, c: &Conn) -> Result<Identity> {
        name_of(c).await
    }
    async fn call(&self, c: &Conn, verb: &str, input: Value) -> Result<Value> {
        match verb {
            "post" => {
                let i: Post = parse(input)?;
                let Some(url) = i.public_url.as_deref().filter(|u| !u.trim().is_empty()) else {
                    return Err(no_public_address());
                };
                let ig = id(c)?;
                let t = c.secret("token")?;
                let mut body = vec![
                    ("image_url", url.to_string()),
                    ("caption", i.text.clone()),
                    ("access_token", t.expose().to_string()),
                ];
                if let Some(a) = i.alt_text.as_deref().filter(|a| !a.trim().is_empty()) {
                    body.push(("alt_text", a.to_string()));
                }
                let made = c.send(c.http().post(format!("{}/{ig}/media", c.base())).form(&body)).await?;
                let creation = made["id"]
                    .as_str()
                    .ok_or_else(|| Error::unavailable("Instagram did not say which picture it made."))?;
                let out = c
                    .send(
                        c.http()
                            .post(format!("{}/{ig}/media_publish", c.base()))
                            .form(&[("creation_id", creation), ("access_token", t.expose())]),
                    )
                    .await?;
                let post = out["id"].as_str().unwrap_or_default();
                let link = c
                    .send(get(c, post, &[("fields", "permalink")])?)
                    .await
                    .ok()
                    .and_then(|v| v["permalink"].as_str().map(str::to_string));
                Ok(json!({ "id": post, "link": link }))
            }
            "find" => {
                let i: Find = parse(input)?;
                Ok(found(c, true, &latest(c, true).await?, &i.text))
            }
            "me" => Ok(serde_json::to_value(name_of(c).await?)?),
            v => Err(unknown_verb(&self.0.name, v)),
        }
    }
}

/// Said when Instagram is asked to post a picture that has no public address.
pub fn no_public_address() -> Error {
    Error::new(
        Code::NotAllowedNow,
        "Instagram only takes a picture from a public web address, and this computer has none, so nothing was posted.",
    )
    .recovery("Put the picture on your own website and give its address, or post it by hand from the list.")
}
