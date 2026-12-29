//! One-shot model delivery of exact revisions selected in agents.message. The
//! transcript holds the receipt; it cannot authorize a replay or a forward.

use super::{active, pair, unavailable};
use crate::agent::{self, Agent};
use crate::types::{AttachmentRevision, Part};
use crate::{
    access, message, only,
    run::{self, Run},
};
use chausar_files::{
    model::File,
    store::{Store, workspace_revision},
};
use chausar_kernel::{Actor, Ctx, Error, Result, Tx, policy};
use chausar_providers::runtime::Input;
use rusqlite::{Connection, params};
use std::collections::HashSet;
use std::path::PathBuf;

pub(crate) const INPUT: &str = "teammate_files";
const MAX_FILES: usize = 20;
const READ: &str = "files.read";

fn changed() -> Error {
    Error::conflict("An attachment changed. Check the file and attach it again.")
}

fn permitted(c: &Ctx, tx: &Tx, a: &Agent, r: &Run) -> Result<bool> {
    let people = access::of_run(tx, &r.id)?;
    // Sending a text message does not expand access to private files.
    if !active(a)
        || a.hidden
        || a.workspace_id != r.workspace_id
        || !only::within(r.tools.as_deref(), READ)
        || (!a.profile.tools.is_empty() && !a.profile.tools.iter().any(|p| only::fits(p, READ)))
        || access::limited(tx, &r.workspace_id, &people)?
        || !access::run_is_allowed(tx, r)?
    {
        return Ok(false);
    }
    for device in people {
        if !tx.member_can_write(&device, &r.workspace_id)? {
            return Ok(false);
        }
    }
    // Read restrictions apply without starting a read/approval in another
    // agent's name. For a new turn, the recipient inherits the sender's hand.
    let actor = Actor::Agent { agent_id: a.id.clone(), run_id: r.id.clone() };
    policy::unrestricted_read(&c.k.ctx(actor, Some(&r.workspace_id)), tx, READ)
}

pub(super) fn check_parties(c: &Ctx, tx: &Tx, from: &Run, to: &Agent, receiving: Option<&Run>) -> Result<()> {
    let me = agent::in_workspace(tx, &from.workspace_id, &from.agent_id)?;
    if let Some(r) = receiving
        && (r.agent_id != to.id || r.workspace_id != from.workspace_id || !r.state.is_open())
    {
        return Err(unavailable());
    }
    if !permitted(c, tx, &me, from)? || !permitted(c, tx, to, receiving.unwrap_or(from))? {
        return Err(unavailable());
    }
    Ok(())
}

fn current(db: &Connection, ws: &str, revision: &AttachmentRevision) -> Result<File> {
    workspace_revision(db, ws, &revision.id, revision.version, &revision.sha256)?.ok_or_else(changed)
}

fn locate(store: &Store, ws: &str, f: &File) -> Result<(File, PathBuf)> {
    let live = store.find(ws, Some(&f.id), None)?;
    if live.version != f.version || live.sha256 != f.sha256 || live.path != f.path {
        return Err(changed());
    }
    let blob = store.attachment_path(ws, &live)?;
    Ok((live, blob))
}

pub(super) async fn prepare(
    c: &Ctx,
    run: &Run,
    to: &Agent,
    files: &[AttachmentRevision],
    images: &[AttachmentRevision],
) -> Result<Vec<File>> {
    if files.is_empty() && images.is_empty() {
        return Ok(Vec::new());
    }
    let changes = c.k.db().write(|tx| {
        // Check the current source and target before touching the filesystem.
        let run = super::caller(c, tx)?;
        let to = agent::in_workspace(tx, &run.workspace_id, &to.id)?;
        let existing = super::ancestor(tx, &run, &to.id)?;
        check_parties(c, tx, &run, &to, existing.as_ref().map(|p| &p.run))?;
        revisions(tx, &run.workspace_id, files, images)
    })?;
    let (store, ws) = (Store::new(c.k.clone()), run.workspace_id.clone());
    chausar_files::blocking(move || {
        changes.iter().map(|f| locate(&store, &ws, f).map(|(file, _)| file)).collect()
    })
    .await
}

pub(super) fn revisions(
    db: &Connection,
    ws: &str,
    files: &[AttachmentRevision],
    images: &[AttachmentRevision],
) -> Result<Vec<File>> {
    if files.len() + images.len() > MAX_FILES {
        return Err(Error::invalid("Attach up to 20 files at a time."));
    }
    let mut seen = HashSet::new();
    files
        .iter()
        .map(|r| (r, false))
        .chain(images.iter().map(|r| (r, true)))
        .map(|(r, image)| {
            if !seen.insert(&r.id) {
                return Err(Error::invalid("Attach each file only once."));
            }
            let f = current(db, ws, r)?;
            if image && !f.mime.starts_with("image/") {
                return Err(Error::invalid("Choose an image file."));
            }
            Ok(f)
        })
        .collect()
}

pub(super) fn parts(tx: &Tx, ws: &str, files: &[File]) -> Result<Vec<Part>> {
    files
        .iter()
        .map(|f| {
            let now = workspace_revision(tx, ws, &f.id, f.version, &f.sha256)?.ok_or_else(changed)?;
            if now.path != f.path || now.mime != f.mime {
                return Err(changed());
            }
            Ok(Part::File {
                file_id: now.id,
                version: Some(now.version),
                sha256: Some(now.sha256),
                name: now.name,
                mime: now.mime,
                size: now.size,
                excluded_at: None,
            })
        })
        .collect()
}

pub(super) fn queue(tx: &Tx, sender: &Run, receiver: &str, message: &str) -> Result<()> {
    // Only this call can add a delivery pointer, unlike a File part, which
    // can also appear in ordinary replies, quoted context and copied history.
    tx.execute(
        "INSERT INTO run_inputs(run_id,kind,ref,text,at) VALUES(?,?,?,?,?)",
        params![receiver, INPUT, message, sender.id, tx.now],
    )?;
    Ok(())
}

fn delivery(c: &Ctx, tx: &Tx, receive: &str, send: &str, id: &str) -> Result<Vec<File>> {
    let ws = c.workspace()?;
    let to = run::in_workspace(tx, ws, receive)?;
    let from = run::in_workspace(tx, ws, send)?;
    let m = message::get(tx, id)?;
    let agent = agent::in_workspace(tx, ws, &to.agent_id)?;
    let related = if let Some(original) = &m.reply_to {
        from.parent_run_id.as_deref() == Some(receive)
            && from.conversation_id == m.conversation_id
            && super::request(tx, &from, &agent)?.is_some_and(|request| &request.id == original)
    } else {
        to.parent_run_id.as_deref() == Some(send) && to.conversation_id == m.conversation_id
    };
    if !related || m.workspace_id != ws || m.sender.agent_id() != Some(&from.agent_id)
        || m.state != message::MessageState::Complete || m.edited_at.is_some()
        || !pair(tx, ws, &m.conversation_id, &from.agent_id, &to.agent_id)?
        || !tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM run_inputs WHERE run_id=?1 AND kind=?2 AND ref=?3 AND text=?4 AND turn=?5)",
            params![receive, INPUT, id, send, to.turn], |r| r.get::<_, bool>(0),
        )?
    {
        return Err(unavailable());
    }
    check_parties(c, tx, &from, &agent, Some(&to))?;
    m.parts
        .into_iter()
        .filter_map(|p| match p {
            Part::File {
                file_id, version: Some(version), sha256: Some(sha256), excluded_at: None, ..
            } => Some(current(tx, ws, &AttachmentRevision { id: file_id, version, sha256 })),
            _ => None,
        })
        .collect()
}

pub(crate) async fn deliver(c: &Ctx, run: &Run, pending: &[(String, String)]) -> Vec<Input> {
    let mut out = Vec::new();
    for (sender, message) in pending {
        let files = async {
            let check = |tx: &Tx| delivery(c, tx, &run.id, sender, message);
            let before = c.k.db().write(check)?;
            let (store, ws) = (Store::new(c.k.clone()), run.workspace_id.clone());
            let ready = chausar_files::blocking(move || {
                before.iter().map(|f| locate(&store, &ws, f)).collect::<Result<Vec<_>>>()
            })
            .await?;
            let after = c.k.db().write(check)?;
            if !ready
                .iter()
                .map(|(f, _)| (&f.id, f.version, &f.sha256, &f.path, &f.mime))
                .eq(after.iter().map(|f| (&f.id, f.version, &f.sha256, &f.path, &f.mime)))
            {
                return Err(changed());
            }
            Ok::<_, Error>(ready)
        }
        .await;
        match files {
            Ok(files) => out.extend(files.into_iter().map(|(f, path)| {
                if f.mime.starts_with("image/") {
                    Input::Image { path, mime: f.mime }
                } else {
                    Input::File { path, name: f.name, mime: f.mime }
                }
            })),
            Err(_) => out.push(Input::Text {
                text: "[From Chausar] The teammate attachments are no longer available. Ask the sender to check them before sending them again.".into(),
            }),
        }
    }
    out
}
