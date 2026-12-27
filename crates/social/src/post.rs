//! A post as a record, what a yes to it is tied to, and the rules code checks before anything goes.

use crate::PostState;
use chausar_connect::attach::Attached;
use chausar_kernel::rusqlite::{self, Connection, params};
use chausar_kernel::{Error, Ms, Result, enum_col, json_col};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// The picture or file of a post, as it was when it was chosen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PostFile {
    pub id: String,
    pub name: String,
    /// Where to open it in Files.
    pub path: String,
    pub mime: String,
    pub size: u64,
    pub sha256: String,
}
impl PostFile {
    pub fn attached(&self) -> Attached {
        Attached {
            id: self.id.clone(),
            name: self.name.clone(),
            path: self.path.clone(),
            mime: self.mime.clone(),
            size: self.size,
            sha256: self.sha256.clone(),
        }
    }
}
impl From<&Attached> for PostFile {
    fn from(a: &Attached) -> Self {
        PostFile {
            id: a.id.clone(),
            name: a.name.clone(),
            path: a.path.clone(),
            mime: a.mime.clone(),
            size: a.size,
            sha256: a.sha256.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Post {
    pub id: String,
    pub workspace_id: String,
    /// The platform: `facebook_page`, `instagram`, `linkedin`, `google_business`, `youtube`, `x`.
    pub channel: String,
    /// The connected account it goes out from. None: it is posted by hand.
    pub connection_id: Option<String>,
    /// The client (or record of the client) it is for.
    pub about_id: Option<String>,
    /// The piece in Content it came from.
    pub piece_id: Option<String>,
    pub file: Option<PostFile>,
    pub text: String,
    /// Words for people who cannot see the picture.
    pub alt_text: Option<String>,
    /// Instagram only: where the platform can fetch the picture from the public internet.
    pub public_url: Option<String>,
    /// Lines that have to be in the words, such as the client's registration line.
    pub lines: Vec<String>,
    /// It is paid for: the words must say so.
    pub ad: bool,
    /// The picture was made with AI: the words must say so.
    pub ai_made: bool,
    pub due_at: Ms,
    pub state: PostState,
    /// What the screen says about it now, in words.
    pub note: Option<String>,
    /// What kind of thing the note says, for screens that say it in their own words: `yes_voided`,
    /// `arrived`, `not_posted`, `unknown`, `not_found`, `looked_not_up`.
    pub note_code: Option<String>,
    /// What the note is about, such as which parts changed.
    pub note_data: Option<Value>,
    pub platform_id: Option<String>,
    pub link: Option<String>,
    /// Who said it was posted and how: `by hand` is a person's word, `found on the account` is the platform's.
    pub done_by: Option<String>,
    pub done_how: Option<String>,
    pub done_at: Option<Ms>,
    /// When the person says they posted it, which is their word.
    pub said_posted_at: Option<Ms>,
    pub approved_by: Option<String>,
    pub approved_at: Option<Ms>,
    #[serde(skip_serializing)]
    #[schemars(skip)]
    pub approval_id: Option<String>,
    /// What a yes to this post is tied to. Whoever says yes sends back the one they read.
    pub seen: String,
    #[serde(skip_serializing)]
    #[schemars(skip)]
    pub bound: Option<String>,
    #[serde(skip_serializing)]
    #[schemars(skip)]
    pub agreed: Option<Value>,
    #[serde(skip_serializing)]
    #[schemars(skip)]
    pub receipt_id: Option<String>,
    pub author: String,
    pub created_at: Ms,
    pub updated_at: Ms,
}

pub(crate) fn load(r: &rusqlite::Row) -> rusqlite::Result<Post> {
    let file = match r.get::<_, Option<String>>("file_id")? {
        Some(id) => Some(PostFile {
            id,
            name: r.get::<_, Option<String>>("file_name")?.unwrap_or_default(),
            path: r.get::<_, Option<String>>("file_path")?.unwrap_or_default(),
            mime: r.get::<_, Option<String>>("file_mime")?.unwrap_or_default(),
            size: r.get::<_, Option<i64>>("file_size")?.unwrap_or(0) as u64,
            sha256: r.get::<_, Option<String>>("file_sha256")?.unwrap_or_default(),
        }),
        None => None,
    };
    let mut p = Post {
        id: r.get("id")?,
        workspace_id: r.get("workspace_id")?,
        channel: r.get("channel")?,
        connection_id: r.get("connection_id")?,
        about_id: r.get("about_id")?,
        piece_id: r.get("piece_id")?,
        file,
        text: r.get("text")?,
        alt_text: r.get("alt_text")?,
        public_url: r.get("public_url")?,
        lines: json_col(r, "lines")?,
        ad: r.get::<_, i64>("ad")? != 0,
        ai_made: r.get::<_, i64>("ai_made")? != 0,
        due_at: r.get("due_at")?,
        state: enum_col(r, "state")?,
        note: r.get("note")?,
        note_code: r.get("note_code")?,
        note_data: r.get::<_, Option<String>>("note_data")?.and_then(|s| serde_json::from_str(&s).ok()),
        platform_id: r.get("platform_id")?,
        link: r.get("link")?,
        done_by: r.get("done_by")?,
        done_how: r.get("done_how")?,
        done_at: r.get("done_at")?,
        said_posted_at: r.get("said_posted_at")?,
        approved_by: r.get("approved_by")?,
        approved_at: r.get("approved_at")?,
        approval_id: r.get("approval_id")?,
        seen: String::new(),
        bound: r.get("bound")?,
        agreed: r.get::<_, Option<String>>("agreed")?.and_then(|s| serde_json::from_str(&s).ok()),
        receipt_id: r.get("receipt_id")?,
        author: r.get("author")?,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
    };
    p.seen = fingerprint(&p);
    Ok(p)
}

/// Say something about a post: the English for agents and logs, and the kind and details so that a
/// screen can say it in its own language.
pub fn say(tx: &chausar_kernel::Tx, id: &str, code: &str, text: &str, data: Value) -> Result<()> {
    tx.execute(
        "UPDATE social_posts SET note=?, note_code=?, note_data=?, updated_at=? WHERE id=?",
        params![text, code, data.to_string(), tx.now, id],
    )?;
    changed(tx, id)
}

/// Tell screens that a post changed.
pub fn changed(tx: &chausar_kernel::Tx, id: &str) -> Result<()> {
    let ws: String = tx.query_row("SELECT workspace_id FROM social_posts WHERE id=?", [id], |r| r.get(0))?;
    tx.emit(chausar_kernel::NewEvent::new(&ws, "social", "changed", id, json!({ "post_id": id })))?;
    Ok(())
}

pub fn get(c: &Connection, ws: &str, id: &str) -> Result<Post> {
    use chausar_kernel::rusqlite::OptionalExtension;
    c.query_row("SELECT * FROM social_posts WHERE id=? AND workspace_id=?", params![id, ws], load)
        .optional()?
        .ok_or_else(|| Error::not_found("post", id))
}

/// Every field a yes is tied to, in one place. Nothing else counts: what the platform answered, the
/// note and the times of bookkeeping are not here.
pub fn agreed(p: &Post) -> Value {
    json!({
        "channel": p.channel,
        "account": p.connection_id,
        "client": p.about_id,
        "file": p.file.as_ref().map(|f| json!({ "id": f.id, "name": f.name, "path": f.path, "sha256": f.sha256 })),
        "text": p.text,
        "alt_text": p.alt_text,
        "public_url": p.public_url,
        "lines": p.lines,
        "ad": p.ad,
        "ai_made": p.ai_made,
        "due_at": p.due_at,
    })
}

/// The fingerprint of `agreed`.
pub fn fingerprint(p: &Post) -> String {
    hex::encode(Sha256::digest(agreed(p).to_string().as_bytes()))
}

/// What differs between what was said yes to and what the post is now, in words.
pub fn what_changed(then: &Value, now: &Value) -> Vec<&'static str> {
    let names: [(&str, &str); 9] = [
        ("channel", "the platform"),
        ("account", "the account"),
        ("client", "the client it is for"),
        ("file", "the picture or file"),
        ("text", "the words"),
        ("alt_text", "the picture's description"),
        ("public_url", "the picture's web address"),
        ("due_at", "the time"),
        ("lines", "the lines that must be in it"),
    ];
    let mut out: Vec<&'static str> =
        names.iter().filter(|(k, _)| then.get(k) != now.get(k)).map(|(_, w)| *w).collect();
    if (then.get("ad"), then.get("ai_made")) != (now.get("ad"), now.get("ai_made")) {
        out.push("whether it is an advert or made with AI");
    }
    out
}

pub fn list_words(w: &[&str]) -> String {
    match w {
        [] => String::new(),
        [a] => (*a).to_string(),
        [a, b] => format!("{a} and {b}"),
        _ => format!("{} and {}", w[..w.len() - 1].join(", "), w[w.len() - 1]),
    }
}

/// Whether `needle` is among the words of `hay`, compared without case and across any spacing.
fn says(hay: &str, needle: &str) -> bool {
    let norm = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    norm(hay).contains(&norm(needle))
}

const AD_WORDS: &[&str] =
    &["#ad", "#sponsored", "#advert", "paid partnership", "sponsored", "advertisement", "विज्ञापन"];
const AI_WORDS: &[&str] = &[
    "ai-generated",
    "ai generated",
    "made with ai",
    "created with ai",
    "generated with ai",
    "एआई से बना",
    "एआई द्वारा",
];

/// A word on its own: `#ad` is not found inside `#adventure`.
fn has_word(text: &str, w: &str) -> bool {
    let t = text.to_lowercase();
    let mut from = 0;
    while let Some(i) = t[from..].find(w) {
        let at = from + i;
        let after = t[at + w.len()..].chars().next();
        if after.is_none_or(|c| !(c.is_alphanumeric() || c == '_')) {
            return true;
        }
        from = at + w.len();
    }
    false
}

/// One thing that stops a post, in words for agents and logs and as a kind with its detail, so a
/// screen can say it in its own language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PostProblem {
    /// `empty`, `advert`, `ai`, `line`, `alt`, `facebook_type`, `facebook_size`, `instagram_type`,
    /// `instagram_picture`, `instagram_https`, `instagram_public`.
    pub code: String,
    pub text: String,
    /// The line that is missing, for `line`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}
fn p(code: &str, text: impl Into<String>) -> PostProblem {
    PostProblem { code: code.into(), text: text.into(), detail: None }
}

/// What stops this post, before anything is asked or sent. Code checks it, whoever wrote the post:
/// at scheduling, at the yes and again at the moment of posting.
pub fn problems(post: &Post) -> Vec<PostProblem> {
    let mut out = vec![];
    if post.text.trim().is_empty() && post.file.is_none() {
        out.push(p("empty", "It has no words and no picture."));
    }
    if post.ad && !AD_WORDS.iter().any(|w| has_word(&post.text, w)) {
        out.push(p(
            "advert",
            "It is an advert, so the words must say so, for example with #ad or Paid partnership.",
        ));
    }
    if post.ai_made && !AI_WORDS.iter().any(|w| says(&post.text, w)) {
        out.push(p(
            "ai",
            "The picture was made with AI, so the words must say so, for example \"Made with AI\".",
        ));
    }
    for l in post.lines.iter().filter(|l| !l.trim().is_empty()) {
        if !says(&post.text, l) {
            out.push(PostProblem {
                detail: Some(l.trim().to_string()),
                ..p("line", format!("The client's line \"{}\" is not in the words.", l.trim()))
            });
        }
    }
    if let Some(f) = &post.file {
        if f.mime.starts_with("image/") && post.alt_text.as_deref().is_none_or(|a| a.trim().is_empty()) {
            out.push(p("alt", "The picture has no description for people who cannot see it."));
        }
        if post.connection_id.is_some() {
            match post.channel.as_str() {
                "facebook_page" => {
                    if !["image/jpeg", "image/png", "image/gif", "image/bmp", "image/tiff"]
                        .contains(&f.mime.as_str())
                    {
                        out.push(p(
                            "facebook_type",
                            "A Facebook Page takes a JPEG, PNG, GIF, BMP or TIFF picture.",
                        ));
                    }
                    if f.size > 10 * 1024 * 1024 {
                        out.push(p("facebook_size", "A Facebook picture can be at most 10 MB."));
                    }
                }
                "instagram" if f.mime != "image/jpeg" => {
                    out.push(p("instagram_type", "Instagram takes a JPEG picture here."));
                }
                _ => {}
            }
        }
    }
    if post.connection_id.is_some() && post.channel == "instagram" {
        if post.file.is_none() {
            out.push(p("instagram_picture", "An Instagram post needs a picture."));
        }
        match post.public_url.as_deref() {
            Some(u) if u.starts_with("https://") => {}
            Some(_) => out.push(p("instagram_https", "The picture's web address must start with https://.")),
            None => out.push(p(
                "instagram_public",
                "Instagram only takes a picture from a public web address, and this computer has none. Put the picture on your own website and give its address, or post it by hand.",
            )),
        }
    }
    out
}

/// The problems as one sentence for an error.
pub fn said(probs: &[PostProblem]) -> String {
    probs.iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join(" ")
}
