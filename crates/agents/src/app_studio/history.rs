//! The file store keeps every project file's bytes. Checkpoints record which bytes belonged together.
use super::{Conversation, Lease, Revision, active, generation_open, project_chat, stale, tree};
use chausar_files::{
    Store,
    model::{File, SnapshotEntry},
    paths::{RelPath, Roots},
    store::hash_file,
};
use chausar_kernel::{Code, Ctx, Error, Result};
use rusqlite::{Connection, params};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::sync::Arc;

pub(super) const MAX_BLUEPRINT: u64 = 128 * 1024;
pub(super) const MAX_METADATA: u64 = 16 * 1024;

pub(super) fn valid_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug.len() <= 48
        && !slug.starts_with('-')
        && !slug.ends_with('-')
        && slug.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Metadata {
    schema_version: u32,
    slug: String,
    runtime: String,
    conversation_id: String,
}

pub(super) struct Project {
    ws: String,
    slug: String,
    roots: Roots,
    app: File,
    metadata: File,
    pub conversation: String,
    pub text: String,
}

impl Project {
    pub fn load(c: &Ctx, store: &Store, slug: String, app: &Revision, meta: &Revision) -> Result<Self> {
        let ws = c.workspace()?.to_string();
        // The checkpoints of this change name every project file as it is on disk now.
        store.reconcile(&ws, &RelPath::parse(&tree::folder(&slug))?)?;
        let app_file = store.find(&ws, None, Some(&format!("App Studio/{slug}/app.json")))?;
        let metadata = store.find(&ws, None, Some(&format!("App Studio/{slug}/project.json")))?;
        if app.id != app_file.id
            || app.version != app_file.version
            || meta.id != metadata.id
            || meta.version != metadata.version
        {
            return Err(stale(app_file.version));
        }
        let text = read(store, &ws, &app_file, MAX_BLUEPRINT)?;
        let conversation = project_conversation(store, &ws, &slug, &metadata)?;
        let project =
            Self { roots: store.roots(&ws)?, ws, slug, app: app_file, metadata, conversation, text };
        c.read(|db| project.guard(c).check(db))?;
        Ok(project)
    }

    pub fn guard(&self, c: &Ctx) -> Guard {
        Guard {
            context: c.clone(),
            ws: self.ws.clone(),
            slug: self.slug.clone(),
            conversation: self.conversation.clone(),
            roots: self.roots.clone(),
            files: [self.metadata.clone(), self.app.clone()],
        }
    }

    pub fn checkpoint(&self, c: &Ctx, label: &str) -> Result<()> {
        let guard = self.guard(c);
        c.write(|tx| {
            generation_open(guard.check(tx)?)?;
            guard.record(tx, label, None, tx.now)
        })
    }

    pub fn previous(&self, store: &Store, version: u32) -> Result<String> {
        let source = store
            .versions(&self.ws, &self.app.id)?
            .into_iter()
            .find(|v| v.version == version && v.path == self.app.path && v.version < self.app.version)
            .ok_or_else(|| Error::not_found("app version", &version.to_string()))?;
        let text = store.read_bytes(&self.ws, &self.app, Some(version), MAX_BLUEPRINT)?;
        if source.sha256 != digest(&text) {
            return Err(Error::not_found("app version", &version.to_string()));
        }
        String::from_utf8(text).map_err(|_| bad_project())
    }

    pub async fn publish(
        &self,
        c: &Ctx,
        lease: Arc<Lease>,
        text: String,
        note: Option<String>,
        before_saved: bool,
    ) -> Result<File> {
        let guard = self.guard(c);
        let next = (digest(text.as_bytes()), text.len() as u64);
        // files.write executes this check in its placement transaction. The post-change checkpoint
        // and the new file revision commit together, including when another writer wins the race.
        let scoped = c.clone().with_write_check(move |db| {
            let _lease = &lease;
            guard.check(db)?;
            let now = guard.context.k.now();
            if !before_saved {
                guard.record(db, "Before app change", None, now)?;
            }
            guard.record(db, "After app change", Some(&next), now)
        });
        let written = scoped
            .call(
                "files.write",
                json!({
                    "path": self.app.path, "text": text, "note": note,
                    "expect_id": self.app.id, "expect_version": self.app.version
                }),
            )
            .await?;
        Ok(serde_json::from_value(written)?)
    }
}

pub(super) struct Guard {
    context: Ctx,
    ws: String,
    slug: String,
    conversation: String,
    roots: Roots,
    files: [File; 2],
}

/// Compare the bytes as well as the row. A same-size edit can keep the disk timestamp.
pub(super) fn current_file(db: &Connection, ws: &str, roots: &Roots, file: &File) -> Result<bool> {
    let matches: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM files WHERE workspace_id=? AND id=? AND path=?
           AND version=? AND sha256=? AND state='live' AND draft=? AND withheld IS NULL)",
        params![ws, file.id, file.path, file.version, file.sha256, file.draft],
        |row| row.get(0),
    )?;
    let path = roots.resolve(&RelPath::parse(&file.path)?)?.disk;
    Ok(matches
        && std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.len() == file.size)
        && hash_file(&path).is_ok_and(|(sha, size)| sha == file.sha256 && size == file.size))
}

impl Guard {
    pub fn check(&self, db: &Connection) -> Result<Conversation> {
        active(&self.context)?;
        let chat = project_chat(db, &self.ws, &self.slug, &self.conversation)?;
        for file in &self.files {
            if !current_file(db, &self.ws, &self.roots, file)? {
                return Err(stale(self.files[1].version));
            }
        }
        Ok(chat)
    }

    fn record(&self, db: &Connection, label: &str, after: Option<&(String, u64)>, at: i64) -> Result<()> {
        let [metadata, app] = &self.files;
        let entry = |f: &File, next: Option<&(String, u64)>| SnapshotEntry {
            path: f.path.clone(),
            file_id: f.id.clone(),
            sha256: next.map_or_else(|| f.sha256.clone(), |(sha, _)| sha.clone()),
            size: next.map_or(f.size, |(_, size)| *size),
        };
        let mut files = vec![entry(metadata, None), entry(app, after)];
        let others: Vec<SnapshotEntry> = tree::live(db, &self.ws, &self.slug)?
            .into_iter()
            .map(|held| held.entry)
            .filter(|e| self.files.iter().all(|f| f.id != e.file_id))
            .collect();
        // Too many files for a whole version: keep the two managed files, as earlier checkpoints did.
        let kind = if others.len() + files.len() <= tree::MAX_FILES {
            files.extend(others);
            tree::SAVED
        } else {
            tree::MANAGED
        };
        tree::insert(db, kind, &self.ws, &self.slug, &files, label, &self.context.actor.to_string(), at)?;
        Ok(())
    }
}

/// The chat a declarative project is tied to, from its own project.json.
pub(super) fn project_conversation(store: &Store, ws: &str, slug: &str, metadata: &File) -> Result<String> {
    let text = read(store, ws, metadata, MAX_METADATA)?;
    let meta: Metadata = serde_json::from_str(&text).map_err(|_| bad_project())?;
    if meta.schema_version != 1 || meta.slug != slug || meta.runtime != "declarative" {
        return Err(bad_project());
    }
    Ok(meta.conversation_id)
}

fn read(store: &Store, ws: &str, file: &File, limit: u64) -> Result<String> {
    if file.withheld.is_some() {
        return Err(bad_project());
    }
    let text = store.read_bytes(ws, file, Some(file.version), limit)?;
    if digest(&text) != file.sha256 {
        return Err(stale(file.version));
    }
    String::from_utf8(text).map_err(|_| bad_project())
}

pub(super) fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

pub(super) fn bad_project() -> Error {
    Error::new(Code::NotAllowedNow, "This app project does not have readable declarative project files.")
}
