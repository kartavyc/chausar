//! An issued document as a file in Files: a PDF made once from the record, kept with its hash, and
//! the same file every time it is asked for. A draft gets a file that says DRAFT across it, in a
//! folder of its own, and is never the file of record. Without a browser the self-contained page
//! is given instead, named as what it is.

use super::paper::{self, Kind};
use crate::objects::{self, Managed, NewObject, Object, Source};
use base64::Engine as _;
use chausar_kernel::{Actor, Code, Ctx, Error, Result};
use rusqlite::OptionalExtension;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub const DRAFTS: &str = "Invoices/Drafts";
const KEPT: &str = "Invoices";

pub(crate) fn legacy_draft_path(kind: Kind, id: &str, format: &str) -> String {
    format!("{DRAFTS}/{} DRAFT {id}.{format}", kind.slug())
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DocumentIn {
    /// An invoice, credit note, quote (offer) or receipt (payment).
    pub id: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DocumentFile {
    pub file_id: String,
    pub path: String,
    /// `pdf`, or `html` when this computer has no browser to print with.
    pub format: String,
    /// The hash of the file's bytes; it is the same each time for an issued document.
    pub sha256: String,
    /// True for a document that is not issued yet. Such a file says DRAFT across it and is never sent to a client.
    pub draft: bool,
    /// What the record lacks, which the paper leaves out. Empty when it was whole.
    pub missing: Vec<String>,
    /// Said in words when something is not as asked, such as a page given instead of a PDF.
    pub note: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DocumentCheck {
    pub issued: bool,
    /// What the record lacks for this paper, so it can be filled in before issuing.
    pub missing: Vec<String>,
}

fn load(c: &Ctx, id: &str) -> Result<Object> {
    let ws = c.workspace()?.to_string();
    let o = c.read(|db| objects::load(db, &ws, id))?;
    if Kind::of(&o).is_none() {
        return Err(Error::invalid("Only an invoice, credit note, quote or receipt has paper.")
            .recovery("Give the id of one of those."));
    }
    Ok(o)
}

/// What the paper would lack, before it is made.
pub fn check(c: &Ctx, id: &str) -> Result<DocumentCheck> {
    let ws = c.workspace()?.to_string();
    let o = load(c, id)?;
    let missing = c.read(|db| paper::missing(db, &ws, &o))?;
    Ok(DocumentCheck { issued: !paper::is_draft(&o), missing })
}

fn safe(s: &str) -> String {
    s.chars().map(|c| if c.is_alphanumeric() || matches!(c, '-' | '_') { c } else { '-' }).collect::<String>()
}

fn kept_in(db: &rusqlite::Connection, ws: &str, doc: &str) -> Result<Option<Object>> {
    Ok(db
        .prepare(&format!(
            "SELECT {} FROM objects WHERE workspace_id=?1 AND type='document_file' AND json_extract(fields,'$.document')=?2 ORDER BY created_at DESC, seq DESC LIMIT 1",
            objects::COLS
        ))?
        .query_row(rusqlite::params![ws, doc], objects::row)
        .optional()?)
}

fn kept_for(c: &Ctx, ws: &str, doc: &str) -> Result<Option<Object>> {
    c.read(|db| kept_in(db, ws, doc))
}

/// The most names tried for one document's file: `Invoice INV-1.pdf`, then `Invoice INV-1 (2).pdf` and so on.
const NAMES: usize = 5;

async fn print(c: &Ctx, ws: &str, html: &str) -> Result<Option<Vec<u8>>> {
    if c.k.ops().get("browser.pdf").is_none() {
        return Ok(None);
    }
    let tmp = c.k.home().dir("tmp")?.join(format!(".chausar-doc-{}.pdf", uuid::Uuid::new_v4().simple()));
    let r =
        c.k.ctx(Actor::system("money"), Some(ws))
            .call("browser.pdf", json!({"html": html, "out": tmp.to_string_lossy(), "page_numbers": true}))
            .await;
    let bytes = match r {
        Ok(_) => std::fs::read(&tmp).ok(),
        // No Chrome or Chromium here: the page itself is given, and said to be that.
        Err(e) if matches!(e.code, Code::NotFound | Code::Missing | Code::Unavailable) => None,
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
    };
    let _ = std::fs::remove_file(&tmp);
    Ok(bytes)
}

/// The file of record, when it is still in Files: put back from the trash and, if it was changed
/// behind Files' back, made the issued version again. `None` when the file is gone for good.
async fn present(c: &Ctx, ws: &str, k: &Object) -> Result<Option<DocumentFile>> {
    // Run as the system, whatever the caller may do: this only puts back, as it was issued, a file this
    // module made, and the caller got here only through money.document_file, which the owner allowed.
    let system = c.k.ctx(Actor::system("money"), Some(ws));
    let f = &k.fields;
    let path = f.get("path").and_then(Value::as_str).unwrap_or_default().to_string();
    let file_id = f.get("file_id").and_then(Value::as_str).unwrap_or_default().to_string();
    let sha256 = f.get("sha256").and_then(Value::as_str).unwrap_or_default().to_string();
    let Ok(file) = system.call("files.get", json!({"id": file_id})).await else { return Ok(None) };
    let mut note = None;
    if file["trashed_at"].is_number() {
        system.call("files.restore", json!({"id": file_id})).await?;
        note = Some("This file had been put in the trash. It is back.".to_string());
    }
    // Files refuses to write over it, move it or delete it. A change made on disk behind
    // Files' back is still undone: the version whose hash was recorded becomes current again.
    let now = system.call("files.get", json!({"id": file_id})).await.unwrap_or(file);
    if now["sha256"].as_str().is_some_and(|s| s != sha256) {
        let versions = system.call("files.versions", json!({"id": file_id})).await?;
        let v = versions
            .as_array()
            .and_then(|vs| vs.iter().find(|v| v["sha256"].as_str() == Some(&sha256)))
            .and_then(|v| v["version"].as_u64());
        match v {
            Some(v) => {
                system.call("files.restore", json!({"id": file_id, "version": v})).await?;
                note = Some("The file had been changed. The version that was issued is back.".to_string());
            }
            None => {
                return Err(Error::new(
                    Code::Conflict,
                    "The file of this document was changed and the version that was issued is gone.",
                )
                .recovery("Make the document's paper again from its record: print it from the invoice."));
            }
        }
    }
    // What the paper lacked when it was made is what it lacks for good: the file never changes, so
    // a customer's address added later does not make an old paper complete.
    let lacked: Vec<String> = now["missing"]
        .as_array()
        .map(|a| a.iter().filter_map(|m| m.as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    Ok(Some(DocumentFile {
        file_id,
        path,
        format: f.get("format").and_then(Value::as_str).unwrap_or("pdf").to_string(),
        sha256,
        draft: false,
        missing: lacked,
        note,
    }))
}

pub async fn make(c: &Ctx, id: &str) -> Result<DocumentFile> {
    let ws = c.workspace()?.to_string();
    let doc = load(c, id)?;
    let kind = Kind::of(&doc).ok_or_else(|| Error::invalid("This has no paper."))?;
    let draft = paper::is_draft(&doc);
    let system = c.k.ctx(Actor::system("money"), Some(&ws));
    // An issued document never changes, so its file is made once. Asked again, it is the same file.
    if !draft
        && let Some(k) = kept_for(c, &ws, id)?
        && let Some(d) = present(c, &ws, &k).await?
    {
        return Ok(d);
    }
    let (missing, html) = c.read(|db| Ok((paper::missing(db, &ws, &doc)?, paper::html(db, &ws, &doc)?)))?;
    let pdf = print(c, &ws, &html).await?;
    let (format, bytes, note) = match pdf {
        Some(b) => ("pdf", b, None),
        None => (
            "html",
            html.as_bytes().to_vec(),
            Some(
                "There is no browser on this computer to print with, so this is the web page version of the document, not a PDF. Open it in a browser and print it, or use a computer that has Chrome."
                    .to_string(),
            ),
        ),
    };
    let sha = hex::encode(Sha256::digest(&bytes));
    let number = doc
        .fields
        .get("number")
        .or_else(|| doc.fields.get("reference"))
        .and_then(Value::as_str)
        .unwrap_or(&doc.id)
        .to_string();
    let name = format!("{} {}", kind.slug(), safe(&number));
    if draft {
        let store = chausar_files::Store::new(c.k.clone());
        return chausar_files::blocking(move || {
            let origin = chausar_files::forget::drafts::Origin {
                document: &doc.id,
                buyer: doc.fields.get("customer").and_then(Value::as_str),
            };
            // Printing may finish after erasure or issue. Recheck while holding the same writer
            // that forgets the buyer, before any bytes from this render become visible in Files.
            let check = |db: &rusqlite::Connection| {
                let current = objects::load(db, &ws, &doc.id)?;
                if current.version != doc.version
                    || !paper::is_draft(&current)
                    || paper::html(db, &ws, &current)? != html
                {
                    return Err(Error::conflict(
                        "The document changed. Open it again to make a new preview.",
                    ));
                }
                Ok(())
            };
            for n in 1..=NAMES {
                let path = if n == 1 {
                    legacy_draft_path(kind, &doc.id, format)
                } else {
                    format!("{DRAFTS}/{} DRAFT {} ({n}).{format}", kind.slug(), doc.id)
                };
                match store.write_money_draft(&system, &path, &bytes, &origin, &missing, &check) {
                    Ok(file) => {
                        return Ok(DocumentFile {
                            file_id: file.id,
                            path: file.path,
                            format: format.into(),
                            sha256: sha,
                            draft,
                            missing,
                            note,
                        });
                    }
                    Err(e) if e.code == Code::Conflict && e.data.is_some() => continue,
                    Err(e) => return Err(e),
                }
            }
            Err(Error::new(
                Code::Conflict,
                "Files already holds other files under every name this document's file could have.",
            )
            .recovery("Rename or move the other files in the Invoices folder, then ask again."))
        })
        .await;
    }
    let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
    // A file that is already there under the name is not ours, whatever its bytes, so nothing is taken
    // over: the next free name is used, and after a few names this gives up.
    for n in 1..=NAMES {
        let path =
            if n == 1 { format!("{KEPT}/{name}.{format}") } else { format!("{KEPT}/{name} ({n}).{format}") };
        let file = match system
            .call(
                "files.write",
                json!({"path": path, "base64": b64, "expect_version": 0, "note": "Made from the issued record"}),
            )
            .await
        {
            Ok(f) => f,
            Err(e) => {
                // Somebody else may have just made the record, and two writes at the very same moment
                // to one name may fail in different ways: then theirs is the file.
                if let Some(k) = kept_for(c, &ws, id)?
                    && let Some(d) = present(c, &ws, &k).await?
                {
                    return Ok(d);
                }
                // The name is taken, by a file that is another's or by the paper of another document.
                if matches!(e.code, Code::Conflict | Code::NotAllowedNow) {
                    continue;
                }
                return Err(e);
            }
        };
        let file_id = file["id"].as_str().unwrap_or_default().to_string();
        let fields = serde_json::from_value(json!({
            "title": format!("{name}.{format}"),
            "document": id,
            "file_id": file_id,
            "path": path,
            "format": format,
            "sha256": sha,
        }))?;
        // Looking for a record and making one are one transaction, so two callers at once end with one.
        let ws2 = ws.clone();
        let made = c.write(|tx| {
            if kept_in(tx, &ws2, id)?.is_some() {
                return Ok(false);
            }
            objects::create(
                tx,
                &ws2,
                NewObject { type_: "document_file".into(), fields, links: vec![], origin: None, state: None },
                &Source { source: Some("money.document_file".into()) },
                Managed::Yes,
            )?;
            Ok(true)
        })?;
        if made {
            // An issued paper that lacks something is never to go out as it is: Files says so for good.
            if !missing.is_empty() {
                system.call("files.mark", json!({"id": file_id, "missing": missing})).await?;
            }
            return Ok(DocumentFile {
                file_id,
                path,
                format: format.into(),
                sha256: sha,
                draft,
                missing,
                note,
            });
        }
        // The other caller's file is the one of record; this one goes away again.
        let _ = system.call("files.remove", json!({"path": path})).await;
        let _ = system.call("files.purge", json!({"id": file_id})).await;
        if let Some(k) = kept_for(c, &ws, id)?
            && let Some(d) = present(c, &ws, &k).await?
        {
            return Ok(d);
        }
    }
    Err(Error::new(
        Code::Conflict,
        "Files already holds other files under every name this document's file could have.",
    )
    .recovery("Rename or move the other files in the Invoices folder, then ask again."))
}

/// The paper of a document that is no longer good (voided) is marked in Files, so nothing sends it.
/// Best effort, like making it: the document is voided either way.
pub async fn withhold(c: &Ctx, id: &str, why: &str) {
    let Ok(ws) = c.workspace().map(str::to_string) else { return };
    let Ok(Some(k)) = kept_for(c, &ws, id) else { return };
    let Some(file_id) = k.fields.get("file_id").and_then(Value::as_str) else { return };
    let system = c.k.ctx(Actor::system("money"), Some(&ws));
    if let Err(e) = system.call("files.mark", json!({"id": file_id, "withheld": why})).await {
        tracing::warn!("the paper of {id} was not marked: {}", e.message);
    }
}

/// Right after a document is issued: its paper is made and kept, so it exists before anyone asks.
/// Best effort: the document is issued either way, and `money.document_file` makes the paper later.
pub async fn after_issue(c: &Ctx, id: &str) {
    let r = tokio::time::timeout(std::time::Duration::from_secs(60), make(c, id)).await;
    match r {
        Ok(Ok(_)) => {}
        Ok(Err(e)) => tracing::warn!("the paper of {id} was not made: {}", e.message),
        Err(_) => tracing::warn!("the paper of {id} was not made in time"),
    }
}
