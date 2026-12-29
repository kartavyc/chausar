//! Previews: enough of a file to show it in a panel without downloading it.

use crate::model::File;
use crate::store::Store;
use chausar_kernel::{Ctx, MINUTE, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

mod pdf;
pub use pdf::{available as mail_pdf_available, mail_page};

const TEXT_MAX: usize = 256 * 1024;
const ROWS_MAX: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PreviewKind {
    Text,
    Code,
    Markdown,
    Html,
    Table,
    Image,
    Pdf,
    Audio,
    Video,
    Document,
    Archive,
    Binary,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Preview {
    pub kind: PreviewKind,
    pub file: File,
    /// Short-lived link to the bytes, relative to the engine address.
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<Vec<Vec<String>>>,
    /// Only the start is shown.
    #[serde(default)]
    pub truncated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pages: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Whether this engine can render page images for the PDF.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pdf_layout: Option<bool>,
    /// PNG of the requested page, encoded as base64. Absent when rendering is unavailable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pdf_png: Option<String>,
}

fn kind(f: &File) -> PreviewKind {
    let m = f.mime.as_str();
    match m {
        "text/markdown" => PreviewKind::Markdown,
        "text/html" => PreviewKind::Html,
        "text/csv" | "text/tab-separated-values" => PreviewKind::Table,
        "application/pdf" => PreviewKind::Pdf,
        "application/zip" | "application/gzip" => PreviewKind::Archive,
        m if m.contains("spreadsheetml") => PreviewKind::Table,
        m if m.contains("wordprocessingml") || m.contains("presentationml") => PreviewKind::Document,
        "image/svg+xml" => PreviewKind::Image,
        m if m.starts_with("image/") => PreviewKind::Image,
        m if m.starts_with("audio/") => PreviewKind::Audio,
        m if m.starts_with("video/") => PreviewKind::Video,
        "text/x-source" | "text/javascript" | "text/typescript" | "text/css" | "application/json"
        | "application/xml" | "application/yaml" | "application/toml" => PreviewKind::Code,
        m if crate::mime::is_text(m) => PreviewKind::Text,
        _ => PreviewKind::Binary,
    }
}

fn start(
    store: &Store,
    ws: &str,
    f: File,
    version: Option<u32>,
    issuer: &Ctx,
    kind: PreviewKind,
) -> Result<Preview> {
    let links = crate::http::links(&store.k)?;
    let now = store.k.now();
    // Short, for the one looking, and to the version they are looking at.
    let (_, url) = links.issue_for(
        ws,
        &f.id,
        Some(version.unwrap_or(f.version)),
        issuer,
        crate::http::LinkOptions {
            made_at: now,
            expires_at: now + 10 * MINUTE,
            download: false,
            outside: false,
        },
    )?;
    Ok(empty_preview(f, kind, url))
}

fn empty_preview(f: File, kind: PreviewKind, url: String) -> Preview {
    Preview {
        kind,
        url,
        text: None,
        rows: None,
        truncated: false,
        pages: None,
        note: None,
        pdf_layout: (kind == PreviewKind::Pdf && pdf::available()).then_some(true),
        pdf_png: None,
        file: f,
    }
}

pub async fn pdf_page(
    store: &Store,
    ws: &str,
    id: Option<&str>,
    version: Option<u32>,
    page: u32,
    reviewed_sha256: Option<&str>,
    issuer: &Ctx,
) -> Result<Preview> {
    let (Some(id), Some(version)) = (id, version.filter(|v| *v > 0)) else {
        return Err(crate::http::no_such_file());
    };
    let path = {
        let (store, ws, id, sha) =
            (store.clone(), ws.to_owned(), id.to_owned(), reviewed_sha256.map(str::to_owned));
        crate::blocking(move || {
            let file = store.find(&ws, Some(&id), None)?;
            if file.state != crate::model::FileState::Live {
                return Err(crate::http::no_such_file());
            }
            let path = store.content_path(&ws, &file, Some(version))?;
            check_review(&path, Some(version), sha.as_deref())?;
            if !is_pdf(&path)? {
                return Err(crate::http::no_such_file());
            }
            Ok(path)
        })
        .await?
    };
    let ready = pdf::render(&path, page).await?;
    let current = store.get(ws, id)?;
    if current.state != crate::model::FileState::Live
        || store.content_path(ws, &current, Some(version))? != path
    {
        return Err(crate::http::no_such_file());
    }
    let mut out = start(store, ws, current, Some(version), issuer, PreviewKind::Pdf)?;
    if let Some((pages, png)) = ready {
        out.pages = Some(pages);
        out.pdf_png = Some(png);
    }
    Ok(out)
}

fn check_review(path: &std::path::Path, version: Option<u32>, sha: Option<&str>) -> Result<()> {
    // An explicit revision resolves to a blob named for its SHA-256, including the latest one.
    if sha.is_some_and(|expected| {
        version.is_none() || path.file_name().and_then(|n| n.to_str()) != Some(expected)
    }) {
        return Err(crate::http::no_such_file());
    }
    Ok(())
}

pub fn preview(
    store: &Store,
    ws: &str,
    f: File,
    version: Option<u32>,
    reviewed_sha256: Option<&str>,
    issuer: &Ctx,
) -> Result<Preview> {
    let path = store.content_path(ws, &f, version)?;
    check_review(&path, version, reviewed_sha256)?;
    let mut kind = kind(&f);
    // Replacing a PDF with a different format must not change how the sent revision is read.
    if kind != PreviewKind::Pdf && version.is_some_and(|v| v < f.version) && is_pdf(&path)? {
        kind = PreviewKind::Pdf;
    }
    let p = start(store, ws, f, version, issuer, kind)?;
    extract(p, &path)
}

/// Preview the selected saved revision and issue a byte link with the same source check.
pub async fn result(
    issuer: Ctx,
    revision: crate::http::ResultRevision,
    pdf_page: Option<u32>,
) -> Result<Preview> {
    let store = Store::new(issuer.k.clone());
    let (mut out, path) = crate::blocking({
        let (issuer, revision) = (issuer.clone(), revision.clone());
        move || {
            revision.check_issuer(&issuer)?;
            let (file, path) = revision.preview(&store, issuer.workspace()?)?;
            let kind = kind(&file);
            let preview = empty_preview(file, kind, String::new());
            if pdf_page.is_some() {
                if kind != PreviewKind::Pdf || !is_pdf(&path)? {
                    return Err(crate::http::no_such_file());
                }
                Ok((preview, path))
            } else {
                Ok((extract(preview, &path)?, path))
            }
        }
    })
    .await?;
    if let Some(page) = pdf_page
        && let Some((pages, png)) = pdf::render(&path, page).await?
    {
        out.pages = Some(pages);
        out.pdf_png = Some(png);
    }
    crate::blocking(move || {
        revision.check_issuer(&issuer)?;
        out.url = crate::http::links(&issuer.k)?.issue_result(&issuer, revision)?;
        Ok(out)
    })
    .await
}

fn extract(mut p: Preview, path: &std::path::Path) -> Result<Preview> {
    let f = &p.file;
    match p.kind {
        PreviewKind::Text | PreviewKind::Code | PreviewKind::Markdown | PreviewKind::Html => {
            let (bytes, truncated) = read_start(path, TEXT_MAX)?;
            p.truncated = truncated;
            p.text = Some(String::from_utf8_lossy(&bytes).into_owned());
        }
        PreviewKind::Table if f.mime.starts_with("text/") => {
            let (bytes, truncated) = read_start(path, TEXT_MAX)?;
            let sep = if f.mime == "text/tab-separated-values" { '\t' } else { ',' };
            let rows = csv_rows(&String::from_utf8_lossy(&bytes), sep);
            p.truncated = rows.len() > ROWS_MAX || truncated;
            p.rows = Some(rows.into_iter().take(ROWS_MAX).collect());
        }
        PreviewKind::Table => {
            use calamine::{Reader, open_workbook_auto};
            if let Ok(mut wb) = open_workbook_auto(path) {
                p.pages = Some(wb.sheet_names().len() as u32);
                if let Some(Ok(range)) = wb.worksheet_range_at(0) {
                    let rows: Vec<Vec<String>> = range
                        .rows()
                        .take(ROWS_MAX + 1)
                        .map(|r| r.iter().map(|c| c.to_string()).collect())
                        .collect();
                    p.truncated = rows.len() > ROWS_MAX;
                    p.rows = Some(rows.into_iter().take(ROWS_MAX).collect());
                }
            }
        }
        PreviewKind::Document | PreviewKind::Pdf => {
            let mime = if p.kind == PreviewKind::Pdf { "application/pdf" } else { &f.mime };
            if let Ok(t) = crate::documents::text::extract(path, mime, &f.name) {
                p.pages = t.pages;
                p.note = t.note;
                p.truncated = t.text.len() > TEXT_MAX;
                let mut s = t.text;
                s.truncate(s.floor_char_boundary(TEXT_MAX));
                p.text = Some(s);
            }
        }
        PreviewKind::Archive if f.mime == "application/zip" => {
            if let Ok(z) = zip::ZipArchive::new(std::fs::File::open(path)?) {
                let names: Vec<String> =
                    z.file_names().filter_map(Result::ok).take(500).map(|n| n.into_owned()).collect();
                p.truncated = z.len() > 500;
                p.text = Some(names.join("\n"));
            }
        }
        _ => {}
    }
    Ok(p)
}

fn is_pdf(path: &std::path::Path) -> Result<bool> {
    Ok(read_start(path, 5)?.0 == b"%PDF-")
}

// The current file size says nothing about an earlier revision.
fn read_start(p: &std::path::Path, max: usize) -> Result<(Vec<u8>, bool)> {
    use std::io::Read;
    let mut buf = Vec::with_capacity(max.min(64 * 1024));
    std::fs::File::open(p)?.take(max.saturating_add(1) as u64).read_to_end(&mut buf)?;
    let truncated = buf.len() > max;
    buf.truncate(max);
    Ok((buf, truncated))
}

/// Rows of a CSV, with quoted fields and doubled quotes.
pub fn csv_rows(s: &str, sep: char) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let (mut row, mut cell, mut quoted) = (Vec::new(), String::new(), false);
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cell.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            c if c == sep && !quoted => row.push(std::mem::take(&mut cell)),
            '\r' if !quoted => {}
            '\n' if !quoted => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
            }
            c => cell.push(c),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows
}

#[cfg(test)]
mod tests {
    #[test]
    fn preview_at_limit_is_complete_but_never_returns_the_lookahead_byte() {
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), b"abc").unwrap();
        assert_eq!(super::read_start(file.path(), 3).unwrap(), (b"abc".to_vec(), false));
        assert_eq!(super::read_start(file.path(), 2).unwrap(), (b"ab".to_vec(), true));
    }

    #[test]
    fn csv_with_quotes() {
        let r = super::csv_rows("name,fee\n\"Rao, Asha\",\"₹1,200\"\n\"say \"\"hi\"\"\",3\n", ',');
        assert_eq!(r[1], vec!["Rao, Asha", "₹1,200"]);
        assert_eq!(r[2][0], "say \"hi\"");
    }
}
