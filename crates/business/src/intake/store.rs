//! Layouts and the files that came in through them.

use super::spec::Layout;
use chausar_kernel::machine;
use chausar_kernel::{Error, Result, Tx};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

machine! {
    /// One version of a layout of client files. Anyone may propose one; it is used only after a
    /// person confirmed it with real rows in front of them. A newer confirmed version retires it.
    LayoutMachine: "file_layout" on "objects_layouts";
    states LayoutState {
        Proposed = "proposed" ("Proposed, not yet confirmed by a person. Files are not read with it."),
        Confirmed = "confirmed" ("Confirmed by a person. Files of this kind are read with it, in code."),
        Retired = "retired" final ("A newer version is used instead."),
        Discarded = "discarded" final ("Never confirmed."),
    }
    events LayoutEvent { Confirm = "confirm", Retire = "retire", Discard = "discard" }
    Proposed: Confirm => Confirmed, Discard => Discarded;
    Confirmed: Retire => Retired;
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct LayoutVersion {
    pub id: String,
    pub name: String,
    /// The client record it belongs to; none for the whole workspace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client: Option<String>,
    pub version: u32,
    pub state: String,
    /// Of the layout as written; confirming names it, so what was seen is what is used.
    pub hash: String,
    pub spec: Layout,
    pub proposed_by: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmed_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmed_at: Option<i64>,
}

pub fn hash(spec: &Layout) -> Result<String> {
    Ok(hex::encode(Sha256::digest(serde_json::to_vec(spec)?)))
}

const COLS: &str = "id, name, client_id, version, state, hash, spec, proposed_by, confirmed_by, confirmed_at";
fn row(r: &rusqlite::Row) -> rusqlite::Result<LayoutVersion> {
    let spec: String = r.get(6)?;
    Ok(LayoutVersion {
        id: r.get(0)?,
        name: r.get(1)?,
        client: r.get(2)?,
        version: r.get(3)?,
        state: r.get(4)?,
        hash: r.get(5)?,
        spec: serde_json::from_str(&spec)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?,
        proposed_by: r.get(7)?,
        confirmed_by: r.get(8)?,
        confirmed_at: r.get(9)?,
    })
}

pub fn propose(tx: &Tx, ws: &str, name: &str, client: Option<&str>, spec: &Layout) -> Result<LayoutVersion> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 80 {
        return Err(Error::invalid("Give the layout a short name, such as \"settlement report\"."));
    }
    let version: u32 = tx.query_row(
        "SELECT ifnull(max(version),0)+1 FROM objects_layouts WHERE workspace_id=? AND name=? AND ifnull(client_id,'')=ifnull(?,'')",
        params![ws, name, client],
        |r| r.get(0),
    )?;
    let id = chausar_kernel::new_id("lay");
    tx.execute(
        "INSERT INTO objects_layouts(id,workspace_id,name,client_id,version,type,spec,hash,state,proposed_by,created_at,updated_at) VALUES(?,?,?,?,?,?,?,?,'proposed',?,?,?)",
        params![id, ws, name, client, version, spec.type_, serde_json::to_string(spec)?, hash(spec)?, tx.actor(), tx.now, tx.now],
    )?;
    get(tx, ws, &id)
}

pub fn get(c: &Connection, ws: &str, id: &str) -> Result<LayoutVersion> {
    c.query_row(
        &format!("SELECT {COLS} FROM objects_layouts WHERE workspace_id=? AND id=?"),
        params![ws, id],
        row,
    )
    .optional()?
    .ok_or_else(|| Error::not_found("layout", id))
}

/// The confirmed version to read a file with: by id, or by name, the client's own before the
/// workspace's.
pub fn current(c: &Connection, ws: &str, layout: &str, client: Option<&str>) -> Result<LayoutVersion> {
    if layout.starts_with("lay_") {
        let l = get(c, ws, layout)?;
        if l.state != "confirmed" {
            return Err(Error::new(
                chausar_kernel::Code::NotAllowedNow,
                "This layout has not been confirmed by a person, so files are not read with it.",
            )
            .recovery("Try it on a real file, then confirm it."));
        }
        return Ok(l);
    }
    c.query_row(
        &format!("SELECT {COLS} FROM objects_layouts WHERE workspace_id=?1 AND name=?2 AND state='confirmed' AND (client_id IS NULL OR client_id=?3) ORDER BY client_id IS NULL, version DESC LIMIT 1"),
        params![ws, layout.trim(), client],
        row,
    )
    .optional()?
    .ok_or_else(|| {
        Error::new(chausar_kernel::Code::NotFound, format!("There is no confirmed layout called \"{}\" for this client.", layout.trim()))
            .recovery("Propose one from a real file and have a person confirm it.")
    })
}

pub fn list(
    c: &Connection,
    ws: &str,
    name: Option<&str>,
    client: Option<&str>,
) -> Result<Vec<LayoutVersion>> {
    let mut q = c.prepare(&format!(
        "SELECT {COLS} FROM objects_layouts WHERE workspace_id=?1 AND (?2 IS NULL OR name=?2) AND (?3 IS NULL OR client_id IS NULL OR client_id=?3) ORDER BY name, ifnull(client_id,''), version DESC"
    ))?;
    Ok(q.query_map(params![ws, name, client], row)?.collect::<rusqlite::Result<_>>()?)
}

pub fn confirm(tx: &Tx, ws: &str, id: &str, seen: &str) -> Result<LayoutVersion> {
    let l = get(tx, ws, id)?;
    if l.hash != seen {
        return Err(Error::conflict("This layout is not the version that was shown.")
            .recovery("Look at it again with real rows, then confirm what you see."));
    }
    let older: Vec<String> = tx
        .prepare("SELECT id FROM objects_layouts WHERE workspace_id=? AND name=? AND ifnull(client_id,'')=ifnull(?,'') AND state='confirmed'")?
        .query_map(params![ws, l.name, l.client], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    tx.advance::<LayoutMachine>(id, LayoutEvent::Confirm, None)?;
    for o in older {
        tx.advance::<LayoutMachine>(&o, LayoutEvent::Retire, Some("A newer version was confirmed."))?;
    }
    tx.execute(
        "UPDATE objects_layouts SET confirmed_by=?, confirmed_at=? WHERE id=?",
        params![tx.actor(), tx.now, id],
    )?;
    get(tx, ws, id)
}

machine! {
    /// A client's file read with a layout. Its records are proposed and count only when a person
    /// accepts them, having seen them line by line.
    ImportMachine: "file_import" on "objects_imports";
    states ImportState {
        Proposed = "proposed" ("Read and waiting for a person. Nothing in it counts yet."),
        Accepted = "accepted" final ("Accepted by a person; its records were made or updated."),
        Declined = "declined" final ("Not taken in. Nothing in it was made."),
    }
    events ImportEvent { Accept = "accept", Decline = "decline" }
    Proposed: Accept => Accepted, Decline => Declined;
}

/// A file read in, as a person and an agent see it.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "FileImport")]
pub struct Import {
    pub id: String,
    pub state: String,
    pub layout_id: String,
    pub layout: String,
    pub version: u32,
    /// Whether the layout was confirmed when the file was read; accepting confirms it.
    pub layout_state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client: Option<String>,
    #[serde(rename = "type")]
    pub type_: String,
    pub sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filename: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_id: Option<String>,
    pub format: String,
    /// Rows of the file under its header.
    pub rows: u64,
    /// Records proposed: new ones and ones that change a record on file.
    pub lines: u64,
    pub creates: u64,
    pub updates: u64,
    /// Rows whose record was already on file, left out as the layout says.
    pub skipped: u64,
    /// Rows left out and why, links that matched nothing, cells that held formulas, the lines
    /// above, between and below the table.
    pub notes: Value,
    /// Of the layout and every proposed line; accepting names it, so what was seen is what counts.
    pub digest: String,
    pub proposed_by: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decided_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decided_at: Option<i64>,
    pub created_at: i64,
}

const IMPORT: &str = "i.id, i.state, i.layout_id, l.name, l.version, l.state, i.client_id, i.type, i.sha256, i.filename, i.file_id, i.format, i.rows, i.lines, i.creates, i.updates, i.skipped, i.notes, i.digest, i.proposed_by, i.decided_by, i.decided_at, i.created_at";
fn import_row(r: &rusqlite::Row) -> rusqlite::Result<Import> {
    let notes: String = r.get(17)?;
    let n = |i: usize| r.get::<_, i64>(i).map(|v| v as u64);
    Ok(Import {
        id: r.get(0)?,
        state: r.get(1)?,
        layout_id: r.get(2)?,
        layout: r.get(3)?,
        version: r.get(4)?,
        layout_state: r.get(5)?,
        client: r.get(6)?,
        type_: r.get(7)?,
        sha256: r.get(8)?,
        filename: r.get(9)?,
        file_id: r.get(10)?,
        format: r.get(11)?,
        rows: n(12)?,
        lines: n(13)?,
        creates: n(14)?,
        updates: n(15)?,
        skipped: n(16)?,
        notes: serde_json::from_str(&notes).unwrap_or_default(),
        digest: r.get(18)?,
        proposed_by: r.get(19)?,
        decided_by: r.get(20)?,
        decided_at: r.get(21)?,
        created_at: r.get(22)?,
    })
}

pub fn import(c: &Connection, ws: &str, id: &str) -> Result<Import> {
    c.query_row(
        &format!("SELECT {IMPORT} FROM objects_imports i JOIN objects_layouts l ON l.id=i.layout_id WHERE i.workspace_id=? AND i.id=?"),
        params![ws, id],
        import_row,
    )
    .optional()?
    .ok_or_else(|| Error::not_found("file read in", id))
}

pub fn imports(c: &Connection, ws: &str, state: Option<&str>, limit: usize) -> Result<Vec<Import>> {
    let mut q = c.prepare(&format!(
        "SELECT {IMPORT} FROM objects_imports i JOIN objects_layouts l ON l.id=i.layout_id WHERE i.workspace_id=?1 AND (?2 IS NULL OR i.state=?2) ORDER BY i.created_at DESC, i.id DESC LIMIT ?3"
    ))?;
    Ok(q.query_map(params![ws, state, limit as i64], import_row)?.collect::<rusqlite::Result<_>>()?)
}

/// The same file, by its bytes, read before for the same client and kind of record, and not declined.
pub fn earlier(
    c: &Connection,
    ws: &str,
    sha: &str,
    client: Option<&str>,
    ty: &str,
) -> Result<Option<Import>> {
    let id: Option<String> = c
        .query_row(
            "SELECT id FROM objects_imports WHERE workspace_id=? AND sha256=? AND ifnull(client_id,'')=ifnull(?,'') AND type=? AND state<>'declined' ORDER BY created_at LIMIT 1",
            params![ws, sha, client, ty],
            |r| r.get(0),
        )
        .optional()?;
    id.map(|id| import(c, ws, &id)).transpose()
}

/// One proposed record as it is kept.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "ImportLine")]
pub struct Line {
    pub n: u64,
    /// The rows of the file it comes from, counted from 1 as the client sees them.
    pub rows: Vec<usize>,
    /// Those rows' cells by column, as they are in the file.
    pub cells: Vec<std::collections::BTreeMap<String, String>>,
    pub fields: crate::objects::Fields,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// The record it changes; none when it makes a new one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub existing: Option<String>,
    /// The record it became, once accepted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record_id: Option<String>,
}

pub struct NewImport<'a> {
    pub id: &'a str,
    pub layout: &'a LayoutVersion,
    pub client: Option<&'a str>,
    pub sha256: &'a str,
    pub filename: Option<&'a str>,
    pub file_id: Option<&'a str>,
    pub format: &'a str,
    pub rows: usize,
    pub skipped: usize,
    pub notes: Value,
}

/// The digest a person accepts: the layout as written and every line in order.
pub fn digest(layout_hash: &str, lines: &[Line]) -> Result<String> {
    let mut h = Sha256::new();
    h.update(layout_hash.as_bytes());
    for l in lines {
        h.update(serde_json::to_vec(&(&l.rows, &l.fields, &l.existing))?);
        h.update(b"\n");
    }
    Ok(hex::encode(h.finalize()))
}

pub fn propose_import(tx: &Tx, ws: &str, i: NewImport, lines: &[Line]) -> Result<Import> {
    let creates = lines.iter().filter(|l| l.existing.is_none()).count();
    tx.execute(
        "INSERT INTO objects_imports(id,workspace_id,layout_id,client_id,type,sha256,filename,file_id,format,rows,lines,creates,updates,skipped,notes,digest,state,proposed_by,created_at,updated_at) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,'proposed',?,?,?)",
        params![
            i.id, ws, i.layout.id, i.client, i.layout.spec.type_, i.sha256, i.filename, i.file_id, i.format,
            i.rows as i64, lines.len() as i64, creates as i64, (lines.len() - creates) as i64, i.skipped as i64,
            i.notes.to_string(), digest(&i.layout.hash, lines)?, tx.actor(), tx.now, tx.now
        ],
    )?;
    let mut q = tx.prepare(
        "INSERT INTO objects_import_lines(import_id,workspace_id,n,rows,cells,fields,key,existing) VALUES(?,?,?,?,?,?,?,?)",
    )?;
    for l in lines {
        q.execute(params![
            i.id,
            ws,
            l.n as i64,
            serde_json::to_string(&l.rows)?,
            serde_json::to_string(&l.cells)?,
            serde_json::to_string(&l.fields)?,
            l.key,
            l.existing
        ])?;
    }
    import(tx, ws, i.id)
}

pub fn lines(c: &Connection, ws: &str, id: &str, offset: usize, limit: usize) -> Result<Vec<Line>> {
    let mut q = c.prepare(
        "SELECT n, rows, cells, fields, key, existing, record_id FROM objects_import_lines WHERE workspace_id=? AND import_id=? ORDER BY n LIMIT ? OFFSET ?",
    )?;
    let out = q
        .query_map(params![ws, id, limit as i64, offset as i64], |r| {
            let j = |i: usize| -> rusqlite::Result<String> { r.get(i) };
            let bad = |e: serde_json::Error| rusqlite::Error::ToSqlConversionFailure(Box::new(e));
            Ok(Line {
                n: r.get::<_, i64>(0)? as u64,
                rows: serde_json::from_str(&j(1)?).map_err(bad)?,
                cells: serde_json::from_str(&j(2)?).map_err(bad)?,
                fields: serde_json::from_str(&j(3)?).map_err(bad)?,
                key: r.get(4)?,
                existing: r.get(5)?,
                record_id: r.get(6)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(out)
}

pub fn set_record(tx: &Tx, id: &str, n: u64, record: &str) -> Result<()> {
    tx.execute(
        "UPDATE objects_import_lines SET record_id=? WHERE import_id=? AND n=?",
        params![record, id, n as i64],
    )?;
    Ok(())
}

pub fn decide(tx: &Tx, id: &str, ev: ImportEvent) -> Result<()> {
    tx.advance::<ImportMachine>(id, ev, None)?;
    tx.execute(
        "UPDATE objects_imports SET decided_by=?, decided_at=? WHERE id=?",
        params![tx.actor(), tx.now, id],
    )?;
    Ok(())
}

/// Forgetting a client: the files read for them and the layouts made for them alone go. Their
/// records themselves are forgotten by the business module as any others are; a person named in
/// another client's file leaves its cells through the business module's scrubbing.
pub fn forget(tx: &Tx, ws: &str, ids: &[String]) -> Result<()> {
    let ids = serde_json::to_string(ids)?;
    tx.execute(
        "DELETE FROM objects_imports WHERE workspace_id=?1 AND (client_id IN (SELECT value FROM json_each(?2)) OR layout_id IN (SELECT id FROM objects_layouts WHERE workspace_id=?1 AND client_id IN (SELECT value FROM json_each(?2))))",
        params![ws, ids],
    )?;
    tx.execute("DELETE FROM objects_layouts WHERE workspace_id=?1 AND client_id IN (SELECT value FROM json_each(?2))", params![ws, ids])?;
    Ok(())
}

#[cfg(test)]
#[test]
fn machines_are_sound() {
    use chausar_kernel::machine::describe;
    for m in [describe::<LayoutMachine>(), describe::<ImportMachine>()] {
        assert_eq!(m.audit(), Vec::<String>::new());
    }
}
