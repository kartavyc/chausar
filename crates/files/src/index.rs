//! Full-text search over names and contents. Plain text is indexed when written; PDFs, Office files
//! and pages are indexed by a background job because reading them can take a while.

use crate::model::{File, load_file};
use crate::store::Store;
use chausar_kernel::{JobCtx, JobHandler, Outcome, Result, Tx};
use rusqlite::params;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const JOB: &str = "files.index";
/// Indexed text per file; enough for search, bounded for the database.
const MAX_BODY: usize = 512 * 1024;

pub fn put(tx: &Tx, f: &File, body: &str) -> Result<()> {
    tx.execute("DELETE FROM files_fts WHERE file_id=?", [&f.id])?;
    if crate::kept::is_paper(tx, f)? {
        return Ok(());
    }
    let mut end = body.len().min(MAX_BODY);
    while !body.is_char_boundary(end) {
        end -= 1;
    }
    tx.execute(
        "INSERT INTO files_fts(file_id,workspace_id,path,body) VALUES(?,?,?,?)",
        params![f.id, f.workspace_id, f.path, &body[..end]],
    )?;
    Ok(())
}

/// Drop legacy rows and merge their FTS segments so old tokens also leave the index.
/// Erasure runs this with secure_delete enabled.
pub(crate) fn clear_papers(tx: &Tx, workspace: Option<&str>) -> Result<usize> {
    let paper = crate::kept::paper_filter(tx)?;
    let removed = tx.execute(
        &format!(
            "DELETE FROM files_fts WHERE (?1 IS NULL OR workspace_id=?1)
             AND file_id IN (SELECT f.id FROM files f WHERE (?1 IS NULL OR f.workspace_id=?1) AND {paper})"
        ),
        [workspace],
    )?;
    if removed > 0 {
        tx.execute("INSERT INTO files_fts(files_fts) VALUES('optimize')", [])?;
    }
    Ok(removed)
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Hit {
    pub file: File,
    /// A few words around the match, with `[` and `]` around matched words.
    pub snippet: String,
}

/// Search names and contents. Every word must appear; the last may be a prefix.
pub fn search(store: &Store, ws: &str, query: &str, under: Option<&str>, limit: u32) -> Result<Vec<Hit>> {
    search_in(store, ws, query, under, limit, false)
}

pub(crate) fn search_in(
    store: &Store,
    ws: &str,
    query: &str,
    under: Option<&str>,
    limit: u32,
    names_only: bool,
) -> Result<Vec<Hit>> {
    let words: Vec<String> = query
        .split(|c: char| !c.is_alphanumeric() && c != '_' && !is_combining(c))
        .filter(|w| !w.is_empty())
        .map(|w| format!("\"{}\"", w.replace('"', "")))
        .collect();
    if words.is_empty() {
        return Ok(vec![]);
    }
    let fts = format!("{}*", words.join(" "));
    let fts = if names_only { format!("path : ({fts})") } else { fts };
    let under = under.map(crate::paths::key_of).unwrap_or_default();
    store.k.db().read(|c| {
        // A workspace imported from an older engine can still carry searchable rows.
        let paper = crate::kept::paper_filter(c)?;
        let mut q = c.prepare_cached(&format!(
            "SELECT f.*, CASE WHEN ?5 THEN '' ELSE snippet(files_fts, 3, '[', ']', ' … ', 12) END AS snip FROM files_fts
             JOIN files f ON f.id = files_fts.file_id
             WHERE files_fts MATCH ?1 AND files_fts.workspace_id=?2 AND f.workspace_id=?2 AND f.state='live'
             AND NOT ({paper})
             AND (NOT ?5 OR (substr(f.path,1,1) <> '.' AND instr(f.path,'/.')=0)) AND (?3 = '' OR f.key = ?3 OR substr(f.key,1,length(?3)+1) = ?3 || '/')
             ORDER BY bm25(files_fts, 0, 0, 4.0, 1.0), f.key LIMIT ?4",
        ))?;
        let rows = q.query_map(params![fts, ws, under, limit.clamp(1, 200), names_only], |r| {
            Ok(Hit { file: load_file(r)?, snippet: r.get("snip")? })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    })
}

/// Accents, and the vowel signs and viramas of Indic scripts, belong inside words (as in the index).
fn is_combining(c: char) -> bool {
    matches!(c as u32, 0x0300..=0x036F | 0x0900..=0x0DFF)
}

#[derive(Deserialize)]
struct IndexJob {
    file_id: String,
    version: u32,
}
pub struct IndexHandler(pub Store);
#[async_trait::async_trait]
impl JobHandler for IndexHandler {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let p: IndexJob = job.payload()?;
        let ws = job.workspace()?.to_string();
        let store = self.0.clone();
        crate::blocking(move || {
            let f = store.get(&ws, &p.file_id)?;
            if f.version != p.version || f.state != crate::model::FileState::Live {
                return Ok(());
            }
            if store.k.db().read(|c| crate::kept::is_paper(c, &f))? {
                return store.k.db().write(|tx| {
                    tx.execute(
                        "DELETE FROM files_fts WHERE workspace_id=? AND file_id=?",
                        params![ws, f.id],
                    )?;
                    Ok(())
                });
            }
            // The live path may now belong to another file. Read the queued revision.
            let path = store.content_path(&ws, &f, Some(f.version))?;
            let text =
                crate::documents::text::extract(&path, &f.mime, &f.name).map(|t| t.text).unwrap_or_default();
            store.k.db().write(|tx| {
                let still: bool = tx.query_row(
                    "SELECT version=? AND state='live' FROM files WHERE id=?",
                    params![p.version, f.id],
                    |r| r.get(0),
                )?;
                if still { put(tx, &f, &text) } else { Ok(()) }
            })
        })
        .await?;
        Outcome::done()
    }
}
