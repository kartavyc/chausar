//! Owner-added indexes contain text packages, never links to follow. The validator is
//! private to this source. It says nothing about publisher identity or permission.
use super::{content, package, sign};
use chausar_kernel::{Code, Error, Result};
use reqwest::{StatusCode, Url, header};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct Copy {
    /// None only for a conditional 304. An explicitly empty index replaces the old copy.
    pub packages: Option<Vec<package::Package>>,
    pub etag: Option<String>,
}

#[derive(Deserialize)]
struct Index {
    format: String,
    packages: Vec<File>,
}

#[derive(Deserialize)]
struct File {
    format: Option<String>,
    files: BTreeMap<String, String>,
}

fn invalid() -> Error {
    Error::invalid("That address does not hold a list of Chausar packages.")
        .recovery("Check the source address or ask its publisher for a corrected list.")
}

fn decode(bytes: &[u8]) -> Result<Vec<package::Package>> {
    let index: Index = serde_json::from_slice(bytes).map_err(|_| invalid())?;
    if index.format != "chausar.catalog/1" || index.packages.len() > 2048 {
        return Err(invalid());
    }
    let mut seen = BTreeSet::new();
    let mut out = vec![];
    for file in index.packages {
        if file.format.is_some_and(|f| f != package::FILE_FORMAT) {
            return Err(invalid());
        }
        let p = package::parse(file.files).map_err(|_| invalid())?;
        content::check(&p).map_err(|_| invalid())?;
        let m = &p.manifest;
        if !seen.insert((m.kind, m.id.clone(), m.version.clone()))
            || matches!(sign::identify(&p), sign::Identity::Broken { .. })
        {
            return Err(invalid());
        }
        out.push(p);
    }
    // A truncated feed can still be valid JSON. Check that every app can
    // resolve its reviewed skill dependencies without leaving this source.
    let mut latest = BTreeMap::<&str, &package::Package>::new();
    for p in out.iter().filter(|p| p.manifest.kind == package::PackageKind::Skill) {
        if latest
            .get(p.manifest.id.as_str())
            .is_none_or(|old| package::newer(&p.manifest.version, &old.manifest.version))
        {
            latest.insert(&p.manifest.id, p);
        }
    }
    let mut checked = BTreeSet::new();
    for app in out.iter().filter(|p| p.manifest.kind == package::PackageKind::Mcp) {
        for dep in &app.manifest.needs.packages {
            let skill = dep.strip_prefix("skill/").and_then(|id| latest.get(id)).ok_or_else(invalid)?;
            if checked.insert(dep) && super::companions::description(skill).is_none() {
                return Err(invalid());
            }
        }
    }
    Ok(out)
}

fn address(location: &str) -> Result<Url> {
    let bad = || {
        Error::invalid("Use an https address.")
            .recovery("Use a public index address without a password, query or fragment.")
    };
    let mut url = Url::parse(location).map_err(|_| bad())?;
    let local = matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"));
    if !(url.scheme() == "https" || (url.scheme() == "http" && local))
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(bad());
    }
    let path = url.path().trim_end_matches('/');
    if !path.ends_with(".json") {
        url.set_path(&format!("{path}/index.json"));
    }
    Ok(url)
}

fn validator(tag: &str) -> bool {
    let opaque = tag.strip_prefix("W/").unwrap_or(tag);
    tag.len() <= 512
        && opaque
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .is_some_and(|s| s.bytes().all(|b| b == b'!' || (b'#'..=b'~').contains(&b)))
}

fn offline(_: reqwest::Error) -> Error {
    Error::new(Code::Unavailable, "That address did not answer.")
        .recovery("Check the address and that you are online.")
}

pub(super) async fn fetch(location: &str, prior: Option<&str>) -> Result<Copy> {
    let url = address(location)?;
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(Error::internal)?;
    let mut request = client.get(url);
    let prior = prior.filter(|t| validator(t));
    if let Some(tag) = prior {
        request = request.header(header::IF_NONE_MATCH, tag);
    }
    let mut res = request.send().await.map_err(offline)?;
    let etag = res
        .headers()
        .get(header::ETAG)
        .and_then(|v| v.to_str().ok())
        .filter(|t| validator(t))
        .map(str::to_owned);
    match res.status() {
        StatusCode::NOT_MODIFIED => {
            let old = prior.ok_or_else(invalid)?;
            if (res.headers().contains_key(header::ETAG) && etag.is_none())
                || res.headers().get_all(header::ETAG).iter().count() > 1
                || etag.as_deref().is_some_and(|t| t.trim_start_matches("W/") != old.trim_start_matches("W/"))
            {
                return Err(invalid());
            }
            return Ok(Copy { packages: None, etag: etag.or_else(|| Some(old.to_owned())) });
        }
        StatusCode::OK => {}
        status => {
            return Err(Error::new(Code::Unavailable, format!("That address answered {}.", status.as_u16())));
        }
    }
    const LIMIT: usize = 8 * 1024 * 1024;
    let large = || Error::invalid("The list at that address is larger than 8 MB.");
    if res.content_length().is_some_and(|n| n > LIMIT as u64) {
        return Err(large());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = res.chunk().await.map_err(offline)? {
        if chunk.len() > LIMIT - bytes.len() {
            return Err(large());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(Copy { packages: Some(decode(&bytes)?), etag })
}

// Keep a local digest with the private HTTP validator. A missing row (including
// the last row), changed file or partial restore needs a full copy, not a 304.
// Old bare ETags are renewed on the next owner-requested refresh.
fn digest(db: &rusqlite::Connection, ws: &str, id: &str) -> Result<String> {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    let mut query = db.prepare_cached(
        "SELECT kind, package_id, version, hash, files FROM market_kept
         WHERE workspace_id=? AND source_id=? ORDER BY kind, package_id, version",
    )?;
    let mut rows = query.query([ws, id])?;
    while let Some(row) = rows.next()? {
        for i in 0..5 {
            let field: String = row.get(i)?;
            hash.update((field.len() as u64).to_be_bytes());
            hash.update(field.as_bytes());
        }
    }
    Ok(hex::encode(hash.finalize()))
}

pub(super) fn seal(
    db: &rusqlite::Connection,
    ws: &str,
    id: &str,
    tag: Option<&str>,
) -> Result<Option<String>> {
    let Some(tag) = tag else { return Ok(None) };
    Ok(Some(serde_json::to_string(&(tag, digest(db, ws, id)?))?))
}

pub(super) fn prior(
    db: &rusqlite::Connection,
    ws: &str,
    id: &str,
    saved: Option<&str>,
) -> Result<Option<String>> {
    let Some((tag, expected)) = saved.and_then(|s| serde_json::from_str::<(String, String)>(s).ok()) else {
        return Ok(None);
    };
    Ok((digest(db, ws, id)? == expected && validator(&tag)).then_some(tag))
}
