use super::{ROOT, denied, name};
use crate::{
    model::{Entry, EntryKind, File, load_file},
    ops::WriteIn,
    store::Store,
};
use chausar_kernel::{
    Actor, Ctx, Error, NewEvent, Result, new_id,
    shown::{self, Item, Shown},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;
use sha2::{Digest, Sha256};

const SELECT: &str =
    "SELECT *,length(body) AS size,'live' AS state,NULL AS trashed_at FROM file_shared_versions";
const AUDIENCE: &str = "Shared folder access";

pub(crate) fn matches(id: Option<&str>, path: Option<&str>) -> bool {
    id.is_some_and(|s| s.starts_with("shfile_")) || path.is_some_and(|p| p.starts_with(ROOT))
}

// Use the live actor, never an agent ID supplied by a client. An archived,
// hidden or paused agent remains in the owner's review but cannot open files.
fn allowed(db: &Connection, c: &Ctx, folder: &str, write: bool) -> Result<String> {
    let ws = c.workspace()?;
    name(folder)?;
    let revision: String = db
        .query_row(
            "SELECT f.revision FROM file_shared_folders f JOIN workspaces w ON w.id=f.workspace_id
         WHERE f.workspace_id=? AND f.name=? AND w.state='active'",
            [ws, folder],
            |r| r.get(0),
        )
        .optional()?
        .ok_or_else(denied)?;
    if c.actor == Actor::Owner {
        return Ok(revision);
    }
    let agent = c.actor.agent_id().ok_or_else(denied)?;
    let mut grant = db.prepare_cached(
        "SELECT 1 FROM file_shared_grants g
         JOIN agents a ON a.id=g.agent_id AND a.workspace_id=g.workspace_id
         WHERE g.workspace_id=? AND g.folder=? AND g.agent_id=? AND (NOT ? OR g.access='write')
           AND a.state='active' AND NOT a.hidden",
    )?;
    if grant.exists(params![ws, folder, agent, write])? { Ok(revision) } else { Err(denied()) }
}

pub(crate) fn list(c: &Ctx, path: &str) -> Result<Vec<Entry>> {
    let ws = c.workspace()?;
    let folder = path.strip_prefix(ROOT).ok_or_else(denied)?;
    c.read(|db| {
        let db = db.unchecked_transaction()?;
        if folder.is_empty() {
            let mut folders = vec![];
            let mut q = db.prepare_cached(
                "SELECT name,created_at FROM file_shared_folders WHERE workspace_id=? ORDER BY key",
            )?;
            let mut rows = q.query([ws])?;
            while let Some(row) = rows.next()? {
                let name: String = row.get(0)?;
                if allowed(&db, c, &name, false).is_ok() {
                    folders.push(Entry {
                        kind: EntryKind::Folder,
                        path: format!("{ROOT}{name}"),
                        name,
                        file: None,
                        folder_ids: None,
                        linked: false,
                        repository: false,
                        size: 0,
                        modified: row.get(1)?,
                    });
                }
            }
            return Ok(folders);
        }
        allowed(&db, c, folder, false)?;
        let mut q = db.prepare_cached(&format!(
            "{SELECT} AS f WHERE workspace_id=? AND folder=?
            AND version=(SELECT max(version) FROM file_shared_versions WHERE workspace_id=f.workspace_id AND id=f.id) ORDER BY key"
        ))?;
        Ok(q.query_map([ws, folder], |r| {
            let f = load_file(r)?;
            Ok(Entry {
                kind: EntryKind::File,
                path: f.path.clone(),
                name: f.name.clone(),
                size: f.size,
                modified: f.updated_at,
                file: Some(f),
                folder_ids: None,
                linked: false,
                repository: false,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
    })
}

fn split(path: &str) -> Result<(&str, &str)> {
    let (folder, file) = path.strip_prefix(ROOT).and_then(|p| p.split_once('/')).ok_or_else(denied)?;
    name(file)?;
    Ok((folder, file))
}

pub(crate) fn get(
    c: &Ctx,
    id: Option<&str>,
    path: Option<&str>,
    version: Option<u32>,
) -> Result<(File, Vec<u8>)> {
    let ws = c.workspace()?;
    c.read(|db| {
        let db = db.unchecked_transaction()?;
        let path = match path {
            Some(p) => p.to_owned(),
            None => db
                .query_row(
                    "SELECT path FROM file_shared_versions WHERE workspace_id=? AND id=? LIMIT 1",
                    params![ws, id],
                    |r| r.get(0),
                )
                .optional()?
                .ok_or_else(denied)?,
        };
        let (folder, file) = split(&path)?;
        allowed(&db, c, folder, false)?;
        let (f, body): (File, Vec<u8>) = db
            .query_row(
                &format!(
                    "{SELECT} WHERE workspace_id=?1 AND folder=?2 AND key=?3
             AND (?4 IS NULL OR version=?4) AND (?5 IS NULL OR id=?5) ORDER BY version DESC LIMIT 1"
                ),
                params![ws, folder, name(file)?.key(), version, id],
                |r| Ok((load_file(r)?, r.get("body")?)),
            )
            .optional()?
            .ok_or_else(denied)?;
        if f.sha256 != hex::encode(Sha256::digest(&body)) {
            return Err(denied());
        }
        Ok((f, body))
    })
}

fn prepare(db: &Connection, c: &Ctx, i: &WriteIn, bytes: &[u8]) -> Result<(Option<File>, Item)> {
    let (folder, file) = split(&i.path)?;
    let revision = allowed(db, c, folder, true)?;
    if i.attach_to_reply || i.note.is_some() {
        return Err(Error::invalid("Save shared files without a reply attachment or version note."));
    }
    if bytes.len() > 4 * 1024 * 1024 {
        return Err(Error::invalid("Choose a file up to 4 MB."));
    }
    let old = db
        .query_row(
            &format!("{SELECT} WHERE workspace_id=? AND folder=? AND key=? ORDER BY version DESC LIMIT 1"),
            params![c.workspace()?, folder, name(file)?.key()],
            load_file,
        )
        .optional()?;
    if old.as_ref().map_or(0, |f| f.version) != i.expect_version.unwrap_or(0)
        || i.expect_id.as_ref().is_some_and(|id| old.as_ref().is_none_or(|f| &f.id != id))
    {
        return Err(Error::conflict("Check the current file version before replacing it."));
    }
    let held = Item { id: revision, version: serde_json::to_string(&old)?, ..Default::default() };
    Ok((old, held))
}

pub(crate) fn shown(c: &Ctx, i: &WriteIn, bytes: &[u8]) -> Result<Vec<Shown>> {
    let (folder, _) = split(&i.path)?;
    c.read(|db| {
        let db = db.unchecked_transaction()?;
        let (old, held) = prepare(&db, c, i, bytes)?;
        let mut q = db.prepare_cached(
            "SELECT a.name,g.agent_id,g.access FROM file_shared_grants g
          JOIN agents a ON a.id=g.agent_id AND a.workspace_id=g.workspace_id
          WHERE g.workspace_id=? AND g.folder=? ORDER BY a.name,g.agent_id",
        )?;
        let names = q
            .query_map([c.workspace()?, folder], |r| {
                Ok(format!(
                    "{} ({}) · {}",
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut out = vec![
            Shown::new("Where", i.path.clone()),
            Shown {
                digest: Some(shown::whole(&[held])),
                ..Shown::new("Shared folder access", names.join("\n"))
            },
            Shown {
                digest: Some(hex::encode(Sha256::digest(bytes))),
                ..Shown::new("Written", shown::size(bytes.len() as u64))
            },
        ];
        if let Some(f) = old {
            out.push(Shown::new("Previous version", f.version.to_string()));
        }
        if let Some(text) = &i.text {
            out.push(Shown::new("Text", text.clone()));
        }
        Ok(out)
    })
}

pub(crate) fn write(c: &Ctx, i: &WriteIn, bytes: &[u8]) -> Result<File> {
    let (folder, file) = split(&i.path)?;
    let ws = c.workspace()?;
    let agreed = c.agreed()?;
    c.write(|tx| {
        let (old, held) = prepare(tx, c, i, bytes)?;
        shown::hold_to_all(agreed.as_ref(), AUDIENCE, &[held])?;
        Store::check_space(tx, ws, bytes.len() as u64)?;
        let (id, version, created, file) = match old {
            Some(f) => (f.id, f.version + 1, f.created_at, f.name),
            None => (new_id("shfile"), 1, tx.now, file.to_string()),
        };
        let path = format!("{ROOT}{folder}/{file}");
        let sha = hex::encode(Sha256::digest(bytes));
        let mime = crate::mime::sniff(&file, bytes);
        tx.execute(
            "INSERT INTO file_shared_versions(workspace_id,folder,key,id,path,name,mime,sha256,
                 version,by,created_at,updated_at,body) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?)",
            params![
                ws,
                folder,
                name(&file)?.key(),
                id,
                path,
                file,
                mime,
                sha,
                version,
                c.actor.to_string(),
                created,
                tx.now,
                bytes
            ],
        )?;
        tx.emit(NewEvent::new(ws, "files", "shared_file", ws, json!({})))?;
        Ok(tx.query_row(
            &format!("{SELECT} WHERE workspace_id=? AND id=? AND version=?"),
            params![ws, id, version],
            load_file,
        )?)
    })
}
