//! Writing a workspace file. It streams: rows go out one line at a time through a spool file per
//! table, bytes are copied in pieces, so a workspace with gigabytes of files needs no more memory
//! than a small one.
//!
//! The file is a tar archive, read by name and never unpacked:
//!
//! - `header.json` first: format, workspace, schema, the tables in order, and for a move between
//!   the owner's own engines the ticket the receiving engine gave;
//! - `rows/<table>`: one JSON array per line, the column names first;
//! - `bytes/<store>/<sha256>`: the bytes of files, assets and attachments, once each;
//! - `manifest.json` last: every entry's size, SHA-256 and row count, and where each attachment
//!   goes. The importer checks the whole file against it before anything is written.

use super::bytes::{self, Store};
use super::plan::{Plan, Route};
use chausar_kernel::rusqlite::{self, Connection, types::ValueRef};
use chausar_kernel::{Error, Kernel, Ms, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufWriter, Write};
use std::path::Path;

pub const FORMAT: u32 = 2;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Header {
    pub format: u32,
    pub workspace_id: String,
    pub name: String,
    pub made_at: Ms,
    pub source_version: String,
    pub schema: Vec<String>,
    pub tables: Vec<String>,
    /// Given by the receiving engine for one move; never in a file made for anyone else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticket: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    pub size: u64,
    pub sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<u64>,
}
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Attachment {
    pub message_id: String,
    pub name: String,
    pub sha256: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    pub entries: Vec<Entry>,
    pub attachments: Vec<Attachment>,
    /// Bytes a record names that were not found here, so the file does not have them.
    pub missing: Vec<String>,
}
/// What an export made.
#[derive(Debug, Clone)]
pub struct Packed {
    pub size: u64,
    pub rows: BTreeMap<String, u64>,
    pub bytes: u64,
    pub files: u64,
    pub missing: Vec<String>,
}

pub fn to_json(v: ValueRef) -> Value {
    use base64::Engine;
    match v {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(i) => json!(i),
        ValueRef::Real(f) => json!(f),
        ValueRef::Text(t) => Value::String(String::from_utf8_lossy(t).into_owned()),
        ValueRef::Blob(b) => json!({ "$b64": base64::engine::general_purpose::STANDARD.encode(b) }),
    }
}
pub fn schema(c: &Connection) -> Result<Vec<String>> {
    let mut q = c.prepare("SELECT module||':'||version FROM schema_migrations ORDER BY module, version")?;
    Ok(q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
}

/// A tar entry from a spool file, with its size and hash in the manifest.
fn append(
    tar: &mut tar::Builder<impl Write>,
    name: &str,
    path: &Path,
    rows: Option<u64>,
    sha256: Option<String>,
) -> Result<Entry> {
    let (sha256, size) = match sha256 {
        Some(s) => (s, std::fs::metadata(path)?.len()),
        None => bytes::hash_file(path)?,
    };
    let mut f = std::fs::File::open(path)?;
    let mut h = tar::Header::new_gnu();
    h.set_size(size);
    h.set_mode(0o600);
    h.set_mtime(0);
    h.set_cksum();
    tar.append_data(&mut h, name, &mut f)?;
    Ok(Entry { name: name.into(), size, sha256, rows })
}
fn append_bytes(tar: &mut tar::Builder<impl Write>, name: &str, data: &[u8]) -> Result<Entry> {
    let mut h = tar::Header::new_gnu();
    h.set_size(data.len() as u64);
    h.set_mode(0o600);
    h.set_mtime(0);
    h.set_cksum();
    tar.append_data(&mut h, name, data)?;
    Ok(Entry {
        name: name.into(),
        size: data.len() as u64,
        sha256: hex::encode(Sha256::digest(data)),
        rows: None,
    })
}

/// Write workspace `ws` to `out`. `moving` carries a ticket from the receiving engine and takes the
/// work under way along (see `plan::Fate::Dropped`).
pub fn export(k: &Kernel, ws: &str, ticket: Option<&str>, out: &Path) -> Result<Packed> {
    let spool = out.with_extension("rows");
    let file = std::fs::File::create(out)?;
    let mut tar = tar::Builder::new(BufWriter::with_capacity(1 << 20, file));
    let mut entries = vec![];
    let mut rows = BTreeMap::new();
    // Bytes named by records, per store; attachments by message.
    let mut wanted: BTreeMap<Store, BTreeSet<String>> = BTreeMap::new();
    let mut messages: Vec<String> = vec![];
    k.db().read(|c| {
        let name: String = c
            .query_row("SELECT name FROM workspaces WHERE id=?", [ws], |r| r.get(0))
            .map_err(|_| Error::not_found("workspace", ws))?;
        let plan = Plan::of(c)?;
        if !plan.unknown.is_empty() || !plan.unrouted.is_empty() {
            return Err(Error::internal("Some records of this engine have no decided way to travel.").detail(
                format!("no fate: {:?}; no route: {:?}", plan.unknown, plan.unrouted),
            ));
        }
        let travel: Vec<_> = plan.arriving(ticket.is_some()).cloned().collect();
        let header = Header {
            format: FORMAT,
            workspace_id: ws.into(),
            name,
            made_at: k.now(),
            source_version: chausar_kernel::VERSION.into(),
            schema: schema(c)?,
            tables: travel.iter().map(|t| t.table.clone()).collect(),
            ticket: ticket.map(str::to_string),
        };
        entries.push(append_bytes(&mut tar, "header.json", &serde_json::to_vec(&header)?)?);
        for t in &travel {
            let (sql, cols) = match &t.route {
                Route::Index { parent, rowid } => {
                    let cols: Vec<String> = t.columns.clone();
                    let list = cols.iter().map(|c| format!("f.\"{c}\"")).collect::<Vec<_>>().join(",");
                    (
                        format!(
                            "SELECT p.id,{list} FROM \"{}\" f JOIN \"{parent}\" p ON p.\"{rowid}\"=f.rowid WHERE p.workspace_id=?1 ORDER BY p.\"{rowid}\"",
                            t.table
                        ),
                        std::iter::once("$parent".to_string()).chain(cols).collect::<Vec<_>>(),
                    )
                }
                _ => (plan.rows_sql(&t.table).expect("travels"), t.columns.clone()),
            };
            let hashes: Vec<(usize, Store)> = bytes::COLUMNS
                .iter()
                .filter(|(tb, _, _)| *tb == t.table)
                .filter_map(|(_, col, s)| cols.iter().position(|c| c == col).map(|i| (i, *s)))
                .collect();
            let message_id = (t.table == "inbox_messages").then(|| cols.iter().position(|c| c == "id")).flatten();
            // A receipt only belongs to the originating engine and device. Preserve the
            // column for schema compatibility, but never write its value to the spool or archive.
            let local_receipt = (t.table == "files").then(|| cols.iter().position(|c| c == "upload_key")).flatten();
            let mut w = BufWriter::new(std::fs::File::create(&spool)?);
            serde_json::to_writer(&mut w, &cols)?;
            w.write_all(b"\n")?;
            let mut q = c.prepare(&sql)?;
            let mut it = q.query([ws])?;
            let mut n = 0u64;
            let mut line: Vec<Value> = Vec::with_capacity(cols.len());
            while let Some(r) = it.next()? {
                line.clear();
                for i in 0..cols.len() {
                    line.push(if Some(i) == local_receipt { Value::Null } else { to_json(r.get_ref(i)?) });
                }
                if t.table=="content_generations" { super::portable_generation(&cols,&mut line); }
                for (i, s) in &hashes {
                    if let Some(h) = line[*i].as_str().filter(|h| bytes::is_sha(h)) {
                        wanted.entry(*s).or_default().insert(h.to_string());
                    }
                }
                if let Some(i) = message_id
                    && let Some(id) = line[i].as_str()
                {
                    messages.push(id.to_string());
                }
                serde_json::to_writer(&mut w, &line)?;
                w.write_all(b"\n")?;
                n += 1;
            }
            w.into_inner().map_err(|e| Error::internal(e.to_string()))?.sync_all()?;
            if n > 0 || t.table == "workspaces" {
                entries.push(append(&mut tar, &format!("rows/{}", t.table), &spool, Some(n), None)?);
                rows.insert(t.table.clone(), n);
            }
        }
        Ok(())
    })?;
    std::fs::remove_file(&spool).ok();

    // The bytes, once each.
    let (mut missing, mut total, mut count) = (vec![], 0u64, 0u64);
    for (store, set) in &wanted {
        for sha in set {
            let at = bytes::blob(k, *store, sha)?;
            if !at.is_file() {
                missing.push(format!("{}/{sha}", store.name()));
                continue;
            }
            let e = append(&mut tar, &format!("bytes/{}/{sha}", store.name()), &at, None, Some(sha.clone()))?;
            total += e.size;
            count += 1;
            entries.push(e);
        }
    }
    let mut attachments = vec![];
    let mut sent: BTreeSet<String> = BTreeSet::new();
    for id in messages {
        let Ok(dir) = bytes::attachments(k, &id) else { continue };
        let Ok(list) = std::fs::read_dir(&dir) else { continue };
        for f in list.flatten() {
            let name = f.file_name().to_string_lossy().to_string();
            if !bytes::plain_name(&name) || !f.path().is_file() {
                continue;
            }
            let (sha, _) = bytes::hash_file(&f.path())?;
            if sent.insert(sha.clone()) {
                let e = append(&mut tar, &format!("bytes/inbox/{sha}"), &f.path(), None, Some(sha.clone()))?;
                total += e.size;
                count += 1;
                entries.push(e);
            }
            attachments.push(Attachment { message_id: id.clone(), name, sha256: sha });
        }
    }
    attachments.sort();
    let manifest = Manifest { entries, attachments, missing: missing.clone() };
    append_bytes(&mut tar, "manifest.json", &serde_json::to_vec(&manifest)?)?;
    let w = tar.into_inner()?;
    w.into_inner().map_err(|e| Error::internal(e.to_string()))?.sync_all()?;
    Ok(Packed { size: std::fs::metadata(out)?.len(), rows, bytes: total, files: count, missing })
}

/// Rows of a file as they are, by table: columns, then rows. For tools and tests.
pub type Rows = BTreeMap<String, (Vec<String>, Vec<Vec<Value>>)>;

/// Write a copy of a workspace file with its header and rows changed by `edit`, and a manifest
/// that matches: exactly what anyone could do to a file. Bytes are copied as they are. For tests
/// and tools; it holds all rows in memory.
pub fn rewrite(from: &Path, to: &Path, edit: impl FnOnce(&mut Header, &mut Rows)) -> Result<()> {
    let mut header: Option<Header> = None;
    let mut rows: Rows = BTreeMap::new();
    let mut blobs: Vec<(String, Vec<u8>)> = vec![];
    let mut old: Option<Manifest> = None;
    let mut ar = tar::Archive::new(std::fs::File::open(from)?);
    for e in ar.entries()? {
        let mut e = e?;
        let name = String::from_utf8_lossy(&e.path_bytes()).into_owned();
        let mut v = vec![];
        std::io::Read::read_to_end(&mut e, &mut v)?;
        if name == "header.json" {
            header = Some(serde_json::from_slice(&v)?);
        } else if name == "manifest.json" {
            old = Some(serde_json::from_slice(&v)?);
        } else if let Some(t) = name.strip_prefix("rows/") {
            let mut lines = v.split(|b| *b == b'\n').filter(|l| !l.is_empty());
            let cols: Vec<String> = serde_json::from_slice(lines.next().unwrap_or(b"[]"))?;
            let r = lines.map(serde_json::from_slice).collect::<serde_json::Result<Vec<Vec<Value>>>>()?;
            rows.insert(t.to_string(), (cols, r));
        } else {
            blobs.push((name, v));
        }
    }
    let mut header = header.ok_or_else(|| Error::invalid("no header"))?;
    edit(&mut header, &mut rows);
    let mut order: Vec<String> = header.tables.clone();
    for t in rows.keys() {
        if !order.contains(t) {
            order.push(t.clone());
            header.tables.push(t.clone());
        }
    }
    let mut tar = tar::Builder::new(BufWriter::new(std::fs::File::create(to)?));
    let mut entries = vec![append_bytes(&mut tar, "header.json", &serde_json::to_vec(&header)?)?];
    for t in order {
        let Some((cols, r)) = rows.get(&t) else { continue };
        let mut text = serde_json::to_vec(cols)?;
        text.push(b'\n');
        for row in r {
            text.extend(serde_json::to_vec(row)?);
            text.push(b'\n');
        }
        let mut e = append_bytes(&mut tar, &format!("rows/{t}"), &text)?;
        e.rows = Some(r.len() as u64);
        entries.push(e);
    }
    for (name, v) in &blobs {
        entries.push(append_bytes(&mut tar, name, v)?);
    }
    let old = old.unwrap_or(Manifest { entries: vec![], attachments: vec![], missing: vec![] });
    let m = Manifest { entries, attachments: old.attachments, missing: old.missing };
    append_bytes(&mut tar, "manifest.json", &serde_json::to_vec(&m)?)?;
    tar.into_inner()?.into_inner().map_err(|e| Error::internal(e.to_string()))?;
    Ok(())
}
