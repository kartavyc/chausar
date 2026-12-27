//! The rows behind sites, their texts and versions, and the two lifecycles.

use super::checks::{Finding, TextState};
use super::model::{Lang, SiteBody};
use chausar_kernel::rusqlite::{self, Connection, OptionalExtension, params};
use chausar_kernel::{Error, Ms, Result, Tx, json_col, machine};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

machine! {
    /// A site, from first record to handed over.
    SiteMachine: "site" on "sites";
    states SiteStage {
        Draft = "draft" ("Being made: the newest version has not passed the checks."),
        Ready = "ready" ("The newest version passed the checks and can be handed over."),
        Delivered = "delivered" ("The newest version was handed over to the client."),
        Archived = "archived" final ("Put away; nothing is built or received for it.")
    }
    events SiteEvent { Pass = "pass", Change = "change", HandOver = "hand_over", Archive = "archive" }
    Draft: Pass => Ready, Archive => Archived;
    Ready: Change => Draft, HandOver => Delivered, Archive => Archived;
    Delivered: Change => Draft, Archive => Archived;
}

machine! {
    /// A sentence of the site, proposed by a person or a model and approved by a person.
    TextMachine: "site text" on "sites_texts";
    states TextStage {
        Proposed = "proposed" ("Waiting for a person to read and approve it."),
        Approved = "approved" ("A person approved it; builds use it."),
        Rejected = "rejected" ("A person turned it down; builds leave it out.")
    }
    events TextEvent { Approve = "approve", Reject = "reject", Revise = "revise" }
    Proposed: Approve => Approved, Reject => Rejected;
    Approved: Revise => Proposed;
    Rejected: Revise => Proposed;
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Site {
    pub id: String,
    pub title: String,
    pub state: SiteStage,
    pub body: SiteBody,
    /// The public key in the form's address. Not a secret; a new one stops spam to the old one.
    pub form_key: String,
    /// Enquiries are received.
    pub form_on: bool,
    pub created_by: String,
    pub created_at: Ms,
    pub updated_at: Ms,
}
fn load_site(r: &rusqlite::Row) -> rusqlite::Result<Site> {
    Ok(Site {
        id: r.get("id")?,
        title: r.get("title")?,
        state: chausar_kernel::enum_col(r, "state")?,
        body: json_col(r, "body")?,
        form_key: r.get("form_key")?,
        form_on: r.get::<_, Option<i64>>("form_off_at")?.is_none(),
        created_by: r.get("created_by")?,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
    })
}
pub fn site(c: &Connection, ws: &str, id: &str) -> Result<Site> {
    c.query_row("SELECT * FROM sites WHERE id=? AND workspace_id=?", params![id, ws], load_site)
        .optional()?
        .ok_or_else(|| Error::not_found("site", id))
}
pub fn sites(c: &Connection, ws: &str) -> Result<Vec<Site>> {
    let mut q =
        c.prepare("SELECT * FROM sites WHERE workspace_id=? AND state!='archived' ORDER BY updated_at DESC")?;
    Ok(q.query_map([ws], load_site)?.collect::<rusqlite::Result<_>>()?)
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "SiteText")]
pub struct Text {
    pub id: String,
    pub key: String,
    pub lang: Lang,
    pub text: String,
    pub state: TextStage,
    /// Who wrote it: `owner`, `person:<id>`, `agent:<id>`, or `chausar` for a first draft made by code.
    pub by: String,
    pub decided_by: Option<String>,
    pub updated_at: Ms,
}
pub fn texts(c: &Connection, site_id: &str) -> Result<Vec<Text>> {
    let mut q = c.prepare("SELECT id, key, lang, text, state, by, decided_by, updated_at FROM sites_texts WHERE site_id=? ORDER BY key, lang")?;
    Ok(q.query_map([site_id], |r| {
        Ok(Text {
            id: r.get(0)?,
            key: r.get(1)?,
            lang: chausar_kernel::enum_col(r, "lang")?,
            text: r.get(3)?,
            state: chausar_kernel::enum_col(r, "state")?,
            by: r.get(5)?,
            decided_by: r.get(6)?,
            updated_at: r.get(7)?,
        })
    })?
    .collect::<rusqlite::Result<_>>()?)
}
pub fn text_states(t: &[Text]) -> Vec<TextState> {
    t.iter()
        .filter(|t| t.state != TextStage::Rejected)
        .map(|t| TextState {
            key: t.key.clone(),
            lang: t.lang,
            text: t.text.clone(),
            approved: t.state == TextStage::Approved,
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FileEntry {
    pub path: String,
    pub sha: String,
    pub size: u64,
    /// Pixels, for pictures.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub w: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub h: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Version {
    pub id: String,
    pub site_id: String,
    /// 1 for the first build.
    pub n: i64,
    /// SHA-256 of the file list: two versions with the same files have the same content.
    pub content: String,
    pub files: Vec<FileEntry>,
    pub findings: Vec<Finding>,
    pub blocking: i64,
    pub warnings: i64,
    pub note: Option<String>,
    pub by: String,
    pub created_at: Ms,
    /// The record as it was built.
    pub body: SiteBody,
    /// The approved texts it was built with.
    pub texts: Vec<TextState>,
}
fn load_version(r: &rusqlite::Row) -> rusqlite::Result<Version> {
    Ok(Version {
        id: r.get("id")?,
        site_id: r.get("site_id")?,
        n: r.get("n")?,
        content: r.get("content")?,
        files: json_col(r, "manifest")?,
        findings: json_col(r, "findings")?,
        blocking: r.get("blocking")?,
        warnings: r.get("warnings")?,
        note: r.get("note")?,
        by: r.get("by")?,
        created_at: r.get("created_at")?,
        body: json_col(r, "body")?,
        texts: json_col(r, "texts")?,
    })
}
pub fn version(c: &Connection, ws: &str, id: &str) -> Result<Version> {
    c.query_row("SELECT * FROM sites_versions WHERE id=? AND workspace_id=?", params![id, ws], load_version)
        .optional()?
        .ok_or_else(|| Error::not_found("version", id))
}
pub fn version_n(c: &Connection, ws: &str, site_id: &str, n: i64) -> Result<Version> {
    c.query_row(
        "SELECT * FROM sites_versions WHERE site_id=? AND n=? AND workspace_id=?",
        params![site_id, n, ws],
        load_version,
    )
    .optional()?
    .ok_or_else(|| Error::not_found("version", &n.to_string()))
}
pub fn latest(c: &Connection, ws: &str, site_id: &str) -> Result<Option<Version>> {
    Ok(c.query_row(
        "SELECT * FROM sites_versions WHERE site_id=? AND workspace_id=? ORDER BY n DESC LIMIT 1",
        params![site_id, ws],
        load_version,
    )
    .optional()?)
}
pub fn versions(c: &Connection, ws: &str, site_id: &str) -> Result<Vec<Version>> {
    let mut q =
        c.prepare("SELECT * FROM sites_versions WHERE site_id=? AND workspace_id=? ORDER BY n DESC")?;
    Ok(q.query_map(params![site_id, ws], load_version)?.collect::<rusqlite::Result<_>>()?)
}

pub fn put_file(tx: &Tx, ws: &str, bytes: &[u8]) -> Result<String> {
    let sha = crate::store::sha256(bytes);
    tx.execute(
        "INSERT OR IGNORE INTO sites_files(workspace_id, sha, bytes) VALUES(?,?,?)",
        params![ws, sha, bytes],
    )?;
    Ok(sha)
}
pub fn file(c: &Connection, ws: &str, sha: &str) -> Result<Vec<u8>> {
    c.query_row("SELECT bytes FROM sites_files WHERE workspace_id=? AND sha=?", params![ws, sha], |r| {
        r.get(0)
    })
    .optional()?
    .ok_or_else(|| {
        Error::new(chausar_kernel::Code::NotFound, "A file of this version is missing.")
            .recovery("Build the site again.")
    })
}
/// Every file of a version, by path.
pub fn files(c: &Connection, ws: &str, v: &Version) -> Result<super::render::Files> {
    v.files.iter().map(|f| Ok((f.path.clone(), file(c, ws, &f.sha)?))).collect()
}

/// Where this Chausar is reachable from outside, for the form. Per engine, not per workspace.
pub const BASE: &str = "sites.public_address";
pub fn base(c: &Connection) -> Result<Option<String>> {
    Ok(chausar_kernel::base::setting(c, BASE)?
        .and_then(|v| v.as_str().map(str::to_string))
        .filter(|s| !s.is_empty()))
}

/// Whether the content library is in this engine (the playbook checker leaves it out).
pub fn has_library(c: &Connection) -> bool {
    c.query_row("SELECT 1 FROM sqlite_master WHERE type='table' AND name='content_assets'", [], |_| Ok(()))
        .optional()
        .ok()
        .flatten()
        .is_some()
}
