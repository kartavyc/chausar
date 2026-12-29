//! A routine reads only metadata below its agent's managed folder. It never
//! follows workspace aliases, opens file contents or runs an agent's command.
use chausar_kernel::{Actor, Code, Ctx, Error, Op, Result, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct WatchPaths {
    agent_id: String,
    /// One to twenty file or folder paths relative to this agent's folder.
    paths: Vec<String>,
    /// Include empty folder names and replacements that keep the old size
    /// and modification time. Omit for a watch using the original baseline.
    #[serde(default)]
    include_replacements: bool,
}

#[derive(Serialize, JsonSchema)]
struct WatchedPaths {
    folder: String,
    paths: Vec<String>,
    files: usize,
    fingerprint: String,
}

fn allowed(c: &Ctx) -> bool {
    matches!(c.actor, Actor::Owner)
        || matches!(&c.actor, Actor::Workflow { workflow_id, run_id, step: Some(step), reach: None }
            if (workflow_id == "new" || workflow_id.starts_with("rtn_"))
                && step == "check" && run_id == &format!("check:{workflow_id}"))
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("files.watch_paths", "Check an agent’s files for changes")
            .owner_only()
            .discover_when(allowed)
            .describe("Compare file names, sizes and modification times in one agent’s working folder."),
        |c: Ctx, i: WatchPaths| async move {
            if !allowed(&c) {
                return Err(Error::new(Code::Denied, "Only the owner can do this."));
            }
            scan(c, i).await
        },
    );
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
async fn scan(_: Ctx, _: WatchPaths) -> Result<WatchedPaths> {
    Err(Error::unavailable("File checks need a Mac or Linux host.")
        .recovery("Choose a different check or run Chausar on a Mac or Linux computer."))
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
use disk::scan;

#[cfg(any(target_os = "macos", target_os = "linux"))]
mod disk {
    use super::*;
    use crate::paths::RelPath;
    use crate::store::ignored;
    use rusqlite::OptionalExtension;
    use rustix::fs::{self, Dir, FileType, Mode, OFlags, Stat};
    use rustix::io::Errno;
    use serde_json::json;
    use sha2::{Digest, Sha256};
    use std::collections::{BTreeMap, HashSet};
    use std::os::fd::OwnedFd;
    use std::path::Path;

    const DIRECTORY: OFlags =
        OFlags::RDONLY.union(OFlags::DIRECTORY).union(OFlags::NOFOLLOW).union(OFlags::CLOEXEC);

    fn denied() -> Error {
        Error::new(Code::Denied, "The agent’s working folder is unavailable.")
            .recovery("Check the agent and its folder, then resume the routine.")
    }

    fn folder(c: &Ctx, id: &str) -> Result<String> {
        let ws = c.workspace()?;
        let dir: String = c.read(|db| {
            db.query_row(
                "SELECT profile->>'$.dir' FROM agents JOIN workspaces w ON w.id=agents.workspace_id
                 WHERE agents.id=?1 AND w.id=?2 AND agents.state='active' AND w.state='active'",
                [id, ws],
                |row| row.get(0),
            )
            .optional()?
            .ok_or_else(denied)
        })?;
        let name = dir.strip_prefix("Agents/").ok_or_else(denied)?;
        for part in [ws, name] {
            if part.is_empty() || part.contains(['/', '\\']) || RelPath::parse(part)?.as_str() != part {
                return Err(denied());
            }
        }
        Ok(dir)
    }

    pub(super) async fn scan(c: Ctx, i: WatchPaths) -> Result<WatchedPaths> {
        let mut keys = HashSet::new();
        if !(1..=20).contains(&i.paths.len()) {
            return Err(Error::invalid("Choose between 1 and 20 files or folders."));
        }
        let dir = folder(&c, &i.agent_id)?;
        for path in &i.paths {
            let rel = RelPath::parse(path)?;
            if rel.is_root()
                || rel.as_str() != path
                || rel.components().any(ignored)
                || rel.components().count() > 32
                || !keys.insert(rel.key())
            {
                return Err(Error::invalid("Use different relative paths inside the agent’s folder."));
            }
            // The general Files rules reserve the agent's instruction files.
            RelPath::parse(&format!("{dir}/{path}"))?;
        }
        let home = c.k.home().root().to_owned();
        let ws = c.workspace()?.to_owned();
        let base = dir.clone();
        let result = crate::blocking(move || {
            let (files, fingerprint) = settled(|| walk(&home, &ws, &base, &i.paths, i.include_replacements))?;
            Ok(WatchedPaths { folder: base, paths: i.paths, files, fingerprint })
        })
        .await;
        if folder(&c, &i.agent_id)? != dir {
            return Err(denied());
        }
        result
    }

    fn open(dir: &OwnedFd, name: &str) -> rustix::io::Result<OwnedFd> {
        #[cfg(target_os = "linux")]
        {
            use fs::ResolveFlags;
            fs::openat2(
                dir,
                name,
                DIRECTORY,
                Mode::empty(),
                ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV,
            )
        }
        #[cfg(target_os = "macos")]
        {
            let next = fs::openat(dir, name, DIRECTORY, Mode::empty())?;
            if fs::fstat(dir)?.st_dev != fs::fstat(&next)?.st_dev {
                return Err(Errno::XDEV);
            }
            Ok(next)
        }
    }

    fn stat(dir: &OwnedFd, name: &str) -> rustix::io::Result<Stat> {
        #[cfg(target_os = "linux")]
        {
            use fs::ResolveFlags;
            let file = fs::openat2(
                dir,
                name,
                OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::empty(),
                ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV,
            )?;
            fs::fstat(file)
        }
        #[cfg(target_os = "macos")]
        {
            fs::statat(dir, name, fs::AtFlags::SYMLINK_NOFOLLOW)
        }
    }

    #[derive(Default)]
    struct Listing {
        visited: usize,
        include_replacements: bool,
        entries: BTreeMap<String, String>,
        files: usize,
    }

    fn large() -> Error {
        Error::invalid("This folder is too large to check. Choose a smaller folder.")
    }

    impl Listing {
        fn visit(
            &mut self,
            parent: &OwnedFd,
            name: &str,
            path: &str,
            info: Stat,
            depth: usize,
        ) -> Result<()> {
            match FileType::from_raw_mode(info.st_mode) {
                FileType::RegularFile if info.st_nlink == 1 => {
                    // Editors often save by renaming a replacement over the original.
                    // Keep the file identity inside the digest. A chmod or a duplicate
                    // notification alone must not start work.
                    let mut mark = format!("{}:{}:{}", info.st_size, info.st_mtime, info.st_mtime_nsec);
                    if self.include_replacements {
                        mark.push_str(&format!(":{}", info.st_ino));
                    }
                    if self.entries.insert(path.to_owned(), mark).is_none() {
                        self.files += 1;
                    }
                }
                FileType::Directory => {
                    let dir = open(parent, name).map_err(entry_error)?;
                    let opened = fs::fstat(&dir).map_err(|_| denied())?;
                    if (info.st_dev, info.st_ino) != (opened.st_dev, opened.st_ino) {
                        return Err(changed());
                    }
                    if self.include_replacements {
                        // Directory times also change for ignored temporary files.
                        self.entries.insert(path.to_owned(), format!("dir:{}", info.st_ino));
                    }
                    for item in Dir::read_from(&dir).map_err(|_| denied())? {
                        let item = item.map_err(|_| denied())?;
                        let child = item.file_name().to_str().map_err(|_| denied())?;
                        if matches!(child, "." | "..") {
                            continue;
                        }
                        self.visited += 1;
                        if self.visited > 10_000 || depth >= 32 || path.len() + child.len() + 1 > 1024 {
                            return Err(large());
                        }
                        if ignored(child) {
                            continue;
                        }
                        let entry = stat(&dir, child).map_err(entry_error)?;
                        self.visit(&dir, child, &format!("{path}/{child}"), entry, depth + 1)?;
                    }
                }
                _ => return Err(denied()),
            }
            Ok(())
        }
    }

    fn missing_paths(missing: &[&str]) -> Error {
        let names = missing.join(", ");
        Error::new(Code::NotFound, format!("Missing files or folders: {names}."))
            .data(json!({"missing":missing}))
            .recovery("Restore the missing paths or edit the routine, then resume it.")
    }

    fn changed() -> Error {
        Error::conflict("It was changed since you looked at it.")
            .recovery("Check the agent and its folder, then resume the routine.")
    }

    fn entry_error(e: Errno) -> Error {
        if e == Errno::NOENT { changed() } else { denied() }
    }

    type Snapshot = (usize, String);

    // Reopen from the private home each time. A directory descriptor can
    // still be readable after it has been renamed out of the selected tree.
    // Require two matching scans, with a bounded retry for a concurrent save.
    fn settled(mut read: impl FnMut() -> Result<Snapshot>) -> Result<Snapshot> {
        let mut previous = None;
        for attempt in 0..4 {
            match read() {
                Ok(now) if previous.as_ref() == Some(&now) => return Ok(now),
                Ok(now) => previous = Some(now),
                Err(e) if e.code == Code::Conflict => previous = None,
                // A paired rename may briefly leave a selected path absent.
                Err(e) if e.code == Code::NotFound && attempt == 0 => continue,
                Err(e) => return Err(e),
            }
        }
        Err(changed())
    }

    fn walk(
        home: &Path,
        ws: &str,
        folder: &str,
        paths: &[String],
        include_replacements: bool,
    ) -> Result<Snapshot> {
        let mut root = fs::open(home, DIRECTORY, Mode::empty()).map_err(|_| denied())?;
        for part in ["files", ws].into_iter().chain(folder.split('/')) {
            root = match open(&root, part) {
                Ok(dir) => dir,
                Err(Errno::NOENT) => {
                    return Err(missing_paths(&paths.iter().map(String::as_str).collect::<Vec<_>>()));
                }
                Err(_) => return Err(denied()),
            };
        }
        let mut listing = Listing { include_replacements, ..Default::default() };
        let mut missing = vec![];
        'paths: for path in paths {
            let mut parts = path.split('/');
            let name = parts.next_back().ok_or_else(denied)?;
            let mut parent = None;
            for part in parts {
                match open(parent.as_ref().unwrap_or(&root), part) {
                    Ok(next) => parent = Some(next),
                    Err(Errno::NOENT) => {
                        missing.push(path.as_str());
                        continue 'paths;
                    }
                    Err(_) => return Err(denied()),
                }
            }
            let dir = parent.as_ref().unwrap_or(&root);
            match stat(dir, name) {
                Ok(info) => listing.visit(dir, name, path, info, path.split('/').count())?,
                Err(Errno::NOENT) => missing.push(path.as_str()),
                Err(_) => return Err(denied()),
            }
        }
        if !missing.is_empty() {
            return Err(missing_paths(&missing));
        }
        let fingerprint = hex::encode(Sha256::digest(serde_json::to_vec(&listing.entries)?));
        Ok((listing.files, fingerprint))
    }
}
