//! Extra engines belong to the installed desktop, never to a remote server or an agent.
//! A numbered directory is the durable inventory. Process handles exist only in this app.
mod businesses;
mod catalog;
mod process;
mod recovery;
mod review;

use super::{Conn, Engine};
use catalog::Card;
use process::Process;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager, WebviewWindow};

type Result<T> = std::result::Result<T, &'static str>;
const LIMIT: u8 = 8;

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    List {},
    Create {
        #[serde(default)]
        name: String,
    },
    Archive {
        id: u8,
    },
    Unarchive {
        id: u8,
    },
    Check {
        id: u8,
    },
    Restore {
        id: u8,
        ticket: String,
    },
    Backup {
        id: u8,
        run: u32,
    },
    Rooms {
        id: u8,
        run: u32,
    },
    Business {
        id: u8,
        run: u32,
        name: String,
        language: String,
    },
    Start {
        id: u8,
    },
    Open {
        id: u8,
        run: u32,
        workspace: String,
    },
    Stop {
        id: u8,
        run: u32,
    },
    Restart {
        id: u8,
        run: u32,
    },
}

#[derive(Serialize)]
struct Row {
    id: u8,
    // Desktop generation only. Never return a process ID, address, path or key.
    run: Option<u32>,
    occupied: bool,
    unavailable: bool,
    name: String,
    archived: bool,
    backup: Option<recovery::Summary>,
    opened: Option<String>,
    rooms: Option<Vec<businesses::Room>>,
}

#[derive(Serialize)]
pub struct Snapshot {
    rows: Vec<Row>,
    limit: u8,
    report: Option<recovery::Report>,
}

#[derive(Default)]
pub struct Children {
    closing: AtomicBool,
    registry: Mutex<Registry>,
}

#[derive(Default)]
struct Registry {
    serial: u32,
    recovery: Option<recovery::Review>,
    live: BTreeMap<u8, Running>,
}

struct Running {
    run: u32,
    process: Process,
    review: Option<review::Session>,
}

fn directory(path: &Path) -> Result<bool> {
    match path.symlink_metadata() {
        Ok(info) if info.is_dir() && path.canonicalize().as_deref().ok() == Some(path) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        _ => Err("folder"),
    }
}

fn create(path: &Path) -> Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path).map_err(|_| "folder")?;
    directory(path)?.then_some(()).ok_or("folder")
}

fn inventory(engine: &Engine) -> Result<(PathBuf, Vec<u8>)> {
    let root = engine.home.canonicalize().map_err(|_| "folder")?.join("desktop-engines");
    let mut ids = Vec::new();
    if directory(&root)? {
        for id in 1..=LIMIT {
            if catalog::reserved(&root, id) || directory(&root.join(id.to_string())) != Ok(false) {
                ids.push(id);
            }
        }
    }
    Ok((root, ids))
}

// A process outside this desktop may hold the CLI lock after a crash. Do not
// claim the server stopped, attach to it, or send it a shutdown request.
fn occupied(home: &Path) -> bool {
    let path = home.join("engine.lock");
    match path.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Ok(info) if info.is_file() => {
            !fs::OpenOptions::new().write(true).open(path).is_ok_and(|file| file.try_lock().is_ok())
        }
        _ => true,
    }
}

impl Registry {
    fn snapshot(&self, root: &Path, ids: &[u8]) -> Snapshot {
        Snapshot {
            rows: ids
                .iter()
                .map(|&id| {
                    let run = self.live.get(&id).map(|p| p.run);
                    let home = root.join(id.to_string());
                    let card = Card::load(root, id);
                    let unavailable = !card.as_ref().is_ok_and(|c| c.available(&home));
                    let card = card.unwrap_or_default();
                    let opened = self
                        .live
                        .get(&id)
                        .and_then(|p| p.review.as_ref())
                        .map(|session| session.workspace.clone());
                    Row {
                        id,
                        run,
                        unavailable,
                        occupied: !unavailable && run.is_none() && occupied(&home),
                        name: card.name,
                        archived: card.archived,
                        backup: card.backup.and_then(|copy| copy.summary()),
                        opened,
                        rooms: None,
                    }
                })
                .collect(),
            limit: LIMIT,
            report: None,
        }
    }

    fn running(&mut self, id: u8, run: u32) -> Result<&mut Running> {
        let child = self.live.get_mut(&id).ok_or("changed")?;
        if child.run != run || child.process.exited() {
            return Err("changed");
        }
        Ok(child)
    }

    fn start(&mut self, engine: &Engine, root: &Path, id: u8, closing: &AtomicBool) -> Result<()> {
        if self.live.contains_key(&id) || !(1..=LIMIT).contains(&id) || closing.load(Ordering::Acquire) {
            return Err("changed");
        }
        let home = root.join(id.to_string());
        let mut card = Card::stopped(root, id)?;
        card.ready(&home)?;
        if !engine.bin.is_file() || engine.bundled_version().is_none() {
            return Err("engine");
        }
        self.recovery = None;
        self.serial = self.serial.checked_add(1).ok_or("start")?;
        let mut process = Process::start(engine, &home, closing)?;
        if let Err(error) = card.register(root, id) {
            let _ = process.stop();
            return Err(error);
        }
        self.live.insert(id, Running { run: self.serial, process, review: None });
        Ok(())
    }

    fn stop(&mut self, id: u8, run: u32) -> Result<()> {
        let running = self.running(id, run)?;
        running.close_review();
        running.process.stop()?;
        self.live.remove(&id);
        Ok(())
    }

    fn apply(
        &mut self,
        engine: &Engine,
        closing: &AtomicBool,
        request: Request,
        check: impl Fn() -> Result<()>,
        open: impl FnOnce(&mut Running, String) -> Result<()>,
    ) -> Result<Snapshot> {
        self.reap();
        let (root, mut ids) = inventory(engine)?;
        // Even a missing catalog must not free a live child's number.
        for &id in self.live.keys() {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        ids.sort_unstable();
        let mut report = None;
        let mut show = None;
        check()?;
        match request {
            Request::List {} => {}
            Request::Create { name } => {
                if !engine.bin.is_file() || engine.bundled_version().is_none() {
                    return Err("engine");
                }
                let id = Card::add(&root, &ids, &name)?;
                ids.push(id);
                ids.sort_unstable();
                self.start(engine, &root, id, closing)?;
            }
            Request::Archive { id } | Request::Unarchive { id } => {
                if self.live.contains_key(&id) {
                    return Err("changed");
                }
                let mut card = Card::stopped(&root, id)?;
                let archive = matches!(request, Request::Archive { .. });
                if card.archived == archive {
                    return Err("changed");
                }
                if archive {
                    card.ready(&root.join(id.to_string()))?;
                }
                card.archived = archive;
                card.save(&root, id)?;
                self.recovery = None;
            }
            Request::Start { id } => self.start(engine, &root, id, closing)?,
            Request::Stop { id, run } => self.stop(id, run)?,
            Request::Restart { id, run } => {
                if !engine.bin.is_file() {
                    return Err("engine");
                }
                self.stop(id, run)?;
                check()?;
                self.start(engine, &root, id, closing)?;
            }
            Request::Check { id } => {
                if self.live.contains_key(&id) {
                    return Err("changed");
                }
                self.recovery = None;
                let (result, review) = recovery::review(engine, &root, id)?;
                self.recovery = review;
                report = Some(result);
            }
            Request::Restore { id, ticket } => {
                if self.live.contains_key(&id) {
                    return Err("changed");
                }
                self.recovery.take().ok_or("changed")?.restore(engine, &root, id, ticket)?;
            }
            Request::Backup { id, run } => {
                let child = self.running(id, run)?;
                if child.review.is_some() {
                    return Err("close");
                }
                let mut card = Card::load(&root, id)?;
                let home = root.join(id.to_string());
                if !card.available(&home) {
                    return Err("changed");
                }
                card.backup = Some(recovery::Copy::make(&mut child.process, &home)?);
                card.save(&root, id)?;
            }
            Request::Business { id, run, name, language } => {
                let child = self.running(id, run)?;
                child.business(&name, &language)?;
                show = Some((id, child.rooms()?));
            }
            Request::Rooms { id, run } => show = Some((id, self.running(id, run)?.rooms()?)),
            Request::Open { id, run, workspace } => open(self.running(id, run)?, workspace)?,
        }
        let mut result = self.snapshot(&root, &ids);
        result.report = report;
        if let Some((id, rooms)) = show {
            result.rows.iter_mut().find(|r| r.id == id).ok_or("changed")?.rooms = Some(rooms);
        }
        Ok(result)
    }

    fn reap(&mut self) {
        self.live.retain(|_, child| !child.process.exited());
    }
}

impl Children {
    pub fn shutdown(&self) {
        self.closing.store(true, Ordering::Release);
        let mut registry = self.registry.lock().unwrap_or_else(|p| p.into_inner());
        let live = std::mem::take(&mut registry.live);
        drop(registry);
        std::thread::scope(|scope| {
            for mut child in live.into_values() {
                scope.spawn(move || {
                    child.close_review();
                    let _ = child.process.stop();
                    // Drop kills and reaps only our own handle if graceful shutdown failed.
                });
            }
        });
    }
}

pub fn reap(app: &AppHandle) {
    let children = app.state::<Children>();
    if let Ok(mut registry) = children.registry.try_lock() {
        registry.reap();
    }
}

fn owner(engine: &Engine, address: &str, token: &str) -> Result<Arc<Conn>> {
    let conn = engine.connection().ok_or("local")?;
    if conn.url != address
        || token.is_empty()
        || conn.token != token
        || !crate::account_browser::local_engine(address)
    {
        return Err("local");
    }
    engine.while_connected(&conn, || conn.clone()).ok_or("local")
}

#[tauri::command]
pub async fn local_engines(
    window: WebviewWindow,
    address: String,
    token: String,
    request: Request,
) -> Result<Snapshot> {
    let engine = window.state::<Arc<Engine>>().inner().clone();
    let conn = owner(&engine, &address, &token)?;
    tauri::async_runtime::spawn_blocking(move || {
        if !cfg!(desktop)
            || !window.url().is_ok_and(|url| {
                crate::permissions::main_local(window.label(), window.as_ref().window().label(), &url)
            })
            || (!matches!(request, Request::List {}) && !window.is_focused().unwrap_or(false))
        {
            return Err("local");
        }
        let app = window.app_handle();
        let children = app.state::<Children>();
        // Returning from the member window can focus Settings while its grant is
        // still being retired. Queue reads, but never queue a stale mutation.
        let mut registry = if matches!(request, Request::List {}) {
            children.registry.lock().map_err(|_| "failed")?
        } else {
            children.registry.try_lock().map_err(|_| "busy")?
        };
        let check = || {
            if children.closing.load(Ordering::Acquire) {
                return Err("local");
            }
            engine.while_connected(&conn, || ()).ok_or("local")
        };
        check()?;
        let mut launch = None;
        let result = registry.apply(&engine, &children.closing, request, check, |child, workspace| {
            if engine.ui.is_none() {
                return Err("pages");
            }
            launch = Some(child.prepare(app, workspace)?);
            Ok(())
        })?;
        drop(registry);
        if let Some(launch) = launch {
            launch.open(app, check)?;
        } else {
            check()?;
        }
        Ok(result)
    })
    .await
    .map_err(|_| "failed")?
}

#[cfg(test)]
mod tests;
