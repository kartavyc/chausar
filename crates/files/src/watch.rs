//! Notice changes made outside Chausar. A file-system watcher collects changed paths, waits for
//! them to settle, then records each one through `Store::sync`; a full walk on start catches what
//! happened while the engine was off.

use crate::paths::{RelPath, key_of};
use crate::store::{Store, ignored};
use chausar_kernel::Result;
use notify::{RecursiveMode, Watcher};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Wait this long after the last change before recording, so a save in progress is not caught half-way.
const SETTLE: Duration = Duration::from_millis(400);

pub struct Watch {
    _watcher: std::sync::Mutex<notify::RecommendedWatcher>,
}

impl Watch {
    pub fn add(&self, p: &Path) {
        if let Err(e) =
            self._watcher.lock().unwrap_or_else(|x| x.into_inner()).watch(p, RecursiveMode::Recursive)
        {
            tracing::warn!(folder = %p.display(), error = ?e, "cannot watch a linked folder");
        }
    }
}

/// Start watching every workspace's files and every linked folder.
pub fn start(store: Store) -> Result<Watch> {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<PathBuf>();
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        if let Ok(ev) = res {
            if matches!(ev.kind, notify::EventKind::Access(_)) {
                return;
            }
            for p in ev.paths {
                let _ = tx.send(p);
            }
        }
    })
    .map_err(|e| {
        chausar_kernel::Error::unavailable("Chausar cannot watch the files folder for changes.").detail(e)
    })?;
    let files_root = store.k.home().dir("files")?;
    watcher.watch(&files_root, RecursiveMode::Recursive).map_err(|e| {
        chausar_kernel::Error::unavailable("Chausar cannot watch the files folder for changes.").detail(e)
    })?;
    let links = linked_all(&store)?;
    for (_, _, disk) in &links {
        if let Err(e) = watcher.watch(disk, RecursiveMode::Recursive) {
            tracing::warn!(folder = %disk.display(), error = ?e, "cannot watch a linked folder");
        }
    }
    let stop = store.k.stopping();
    tokio::spawn(async move {
        loop {
            let first = tokio::select! {
                _ = stop.cancelled() => return,
                p = rx.recv() => match p { Some(p) => p, None => return },
            };
            let mut batch: HashSet<PathBuf> = HashSet::from([first]);
            loop {
                match tokio::time::timeout(SETTLE, rx.recv()).await {
                    Ok(Some(p)) => {
                        batch.insert(p);
                    }
                    Ok(None) => return,
                    Err(_) => break,
                }
            }
            let (s, root) = (store.clone(), files_root.clone());
            let _ = crate::blocking(move || {
                let links = linked_all(&s)?;
                for p in batch {
                    if let Err(e) = apply(&s, &root, &links, &p) {
                        tracing::debug!(path = %p.display(), error = ?e, "change not recorded");
                    }
                }
                Ok(())
            })
            .await;
        }
    });
    Ok(Watch { _watcher: std::sync::Mutex::new(watcher) })
}

fn linked_all(store: &Store) -> Result<Vec<(String, String, PathBuf)>> {
    store.k.db().read(|c| {
        let mut q = c.prepare("SELECT workspace_id, name, disk_path FROM file_links")?;
        let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, PathBuf::from(r.get::<_, String>(2)?))))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    })
}

/// Map a changed disk path to its workspace and record it.
fn apply(store: &Store, root: &Path, links: &[(String, String, PathBuf)], p: &Path) -> Result<()> {
    if p.components().any(|c| ignored(&c.as_os_str().to_string_lossy())) {
        return Ok(());
    }
    let (ws, rel) = if let Ok(rest) = p.strip_prefix(root) {
        let mut parts = rest.components();
        let Some(ws) = parts.next() else { return Ok(()) };
        let rel = parts.as_path().to_string_lossy().to_string();
        if key_of(&rel).starts_with("linked/") || key_of(&rel) == "linked" {
            return Ok(());
        }
        (ws.as_os_str().to_string_lossy().to_string(), rel)
    } else if let Some((ws, name, base)) = links.iter().find(|(_, _, d)| p.starts_with(d)) {
        let rest = p.strip_prefix(base).unwrap_or(Path::new("")).to_string_lossy().to_string();
        (ws.clone(), format!("{}/{name}/{rest}", crate::paths::LINKED))
    } else {
        return Ok(());
    };
    let rel = RelPath::parse(&rel)?;
    if rel.is_root() {
        return Ok(());
    }
    let loc = store.roots(&ws)?.resolve(&rel)?;
    if loc.disk.is_dir() {
        store.reconcile(&ws, &loc.rel)?;
    } else {
        store.sync(&ws, &loc, "outside")?;
    }
    Ok(())
}

/// Walk every workspace once, recording what changed while Chausar was not running.
pub fn catch_up(store: &Store) -> Result<()> {
    let ws: Vec<String> = store.k.db().read(|c| {
        let mut q = c.prepare("SELECT id FROM workspaces")?;
        Ok(q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
    })?;
    for w in ws {
        store.reconcile(&w, &RelPath::root())?;
        for l in store.links(&w)? {
            store.reconcile(&w, &RelPath::parse(&l.path)?)?;
        }
    }
    Ok(())
}
