//! Bringing back a backup from the app, for the owner only.
//!
//! `backups.restore` checks the backup, makes a backup of how things are now, writes the request
//! down and stops the engine. The engine then starts itself again (`serve_engine`), and before it
//! opens the database it carries the request out as one journaled step (`backup::restore_locked`),
//! so a restore killed at any point is finished or undone at the next start. What happened is kept
//! for `backups.restored`, and going back is the same operation with the backup made just before.

use crate::backup::{self, DB};
use chausar_kernel::{Actor, Code, Ctx, Error, Module, Op, Result, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

/// The request a running engine leaves for its next start.
pub const REQUEST: &str = "restore-request.json";
/// What the last restore did.
pub const RESULT: &str = "restored.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Request {
    from: String,
    before: String,
    asked_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct BackupCopy {
    /// The folder's name, such as `chausar-1765880000000`.
    pub id: String,
    pub created_at: i64,
    /// The database and the files together.
    pub bytes: u64,
    pub engine_version: String,
    /// How many files it holds; None for a backup made before files were part of backups, which
    /// brings back the database only and leaves the files as they are.
    pub files: Option<u64>,
    /// When it was last checked whole and unchanged; None when it has not been checked yet.
    pub checked_at: Option<i64>,
    /// What is wrong with it, when a check found something.
    pub problem: Option<String>,
    /// Made just before a restore, to go back to.
    pub before_restore: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Backups {
    pub backups: Vec<BackupCopy>,
    /// How big the database is now (the files are not counted).
    pub bytes_now: u64,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ABackup {
    pub id: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Changed {
    pub topic: String,
    pub count: i64,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Since {
    /// Changes made after the backup, all of which would be gone.
    pub changes: i64,
    /// The most changed kinds of record, most first.
    pub by_topic: Vec<Changed>,
    pub last_at: Option<i64>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Asked {
    /// The backup of how things were just before, to go back to.
    pub before: String,
    pub asked_at: i64,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Restored {
    pub at: i64,
    /// The backup asked for.
    pub from: String,
    pub from_created_at: i64,
    /// The backup of how things were just before, to go back to.
    pub before: String,
    pub ok: bool,
    pub problem: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct LastRestore {
    pub last: Option<Restored>,
    /// A restore is asked for and the engine is about to start again.
    pub waiting: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Checked {
    at: i64,
    problem: Option<String>,
}
const CHECKED: &str = "checked.json";
const BEFORE: &str = "before-restore";

fn owner(c: &Ctx) -> Result<()> {
    match c.actor {
        Actor::Owner => Ok(()),
        _ => Err(Error::new(Code::Denied, "Only the owner can bring back a backup.")
            .recovery("Ask the owner if you need it.")),
    }
}
fn backup_id(id: &str) -> bool {
    id.strip_prefix("chausar-").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn folder(c: &Ctx, id: &str) -> Result<PathBuf> {
    let dir = c.k.home().root().join("backups").join(id);
    if !backup_id(id) || !dir.join("manifest.json").exists() {
        return Err(Error::new(Code::NotFound, "There is no such backup."));
    }
    Ok(dir)
}
fn fail(e: anyhow::Error) -> Error {
    if e.downcast_ref::<backup::NoRoom>().is_some() {
        return Error::new(Code::Unavailable, "There is not enough free space on the disk for a backup.")
            .recovery("Free some space on the disk, then try again. Nothing of this backup was kept.")
            .detail(format!("{e:#}"));
    }
    Error::new(Code::Unavailable, "The backup could not be made or read.").detail(format!("{e:#}"))
}
fn check(dir: &Path, at: i64) -> Checked {
    let problem = backup::verify(dir).err().map(|e| e.to_string());
    let c = Checked { at, problem };
    let _ = crate::daemon::write_atomic(&dir.join(CHECKED), &serde_json::to_vec(&c).unwrap_or_default());
    c
}
fn copy_of(dir: &Path, b: &backup::BackupInfo, m: &backup::Manifest) -> BackupCopy {
    let checked: Option<Checked> =
        std::fs::read(dir.join(CHECKED)).ok().and_then(|b| serde_json::from_slice(&b).ok());
    BackupCopy {
        id: dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        created_at: b.created_at,
        bytes: b.bytes,
        engine_version: m.engine_version.clone(),
        files: m.files.as_ref().map(|f| f.count),
        checked_at: checked.as_ref().map(|c| c.at),
        problem: checked.and_then(|c| c.problem),
        before_restore: dir.join(BEFORE).exists(),
    }
}
fn made(c: &Ctx) -> Result<BackupCopy> {
    let home = c.k.home().root().to_path_buf();
    let b = backup::create(&home, Some(&c.k)).map_err(fail)?;
    if let Some(problem) = check(&b.dir, c.k.now()).problem {
        return Err(fail(anyhow::anyhow!(problem)));
    }
    let m = backup::list(&home).into_iter().find(|(x, _)| x.dir == b.dir).map(|(_, m)| m);
    let m = m.ok_or_else(|| fail(anyhow::anyhow!("the backup just made is not listed")))?;
    Ok(copy_of(&b.dir, &b, &m))
}

pub struct Restores;
#[async_trait::async_trait]
impl Module for Restores {
    fn name(&self) -> &'static str {
        "restores"
    }
    fn register(&self, s: &mut Setup) {
        let o = &mut s.ops;
        o.add(
            Op::read("backups.list", "Backups")
                .ui_only()
                .describe("The backups kept on this computer, newest first."),
            |c: Ctx, _: chausar_kernel::Empty| async move {
                owner(&c)?;
                let home = c.k.home().root().to_path_buf();
                Ok(Backups {
                    backups: backup::list(&home).iter().map(|(b, m)| copy_of(&b.dir, b, m)).collect(),
                    bytes_now: std::fs::metadata(home.join(DB)).map(|m| m.len()).unwrap_or(0),
                })
            },
        );
        o.add(
            Op::write("backups.make", "Back up now")
                .ui_only()
                .describe("Make a backup of the data and the files now and check it."),
            |c: Ctx, _: chausar_kernel::Empty| async move {
                owner(&c)?;
                made(&c)
            },
        );
        o.add(
            Op::write("backups.check", "Check a backup")
                .ui_only()
                .describe("Check that a backup is whole and unchanged."),
            |c: Ctx, i: ABackup| async move {
                owner(&c)?;
                let dir = folder(&c, &i.id)?;
                let at = c.k.now();
                let m = backup::list(c.k.home().root())
                    .into_iter()
                    .find(|(b, _)| b.dir == dir)
                    .ok_or_else(|| Error::new(Code::NotFound, "There is no such backup."))?;
                check(&dir, at);
                Ok(copy_of(&dir, &m.0, &m.1))
            },
        );
        o.add(
            Op::read("backups.since", "What changed since a backup").ui_only().describe(
                "What was changed after a backup was made: all of it would be gone if it were brought back.",
            ),
            |c: Ctx, i: ABackup| async move {
                owner(&c)?;
                let dir = folder(&c, &i.id)?;
                let m = backup::list(c.k.home().root())
                    .into_iter()
                    .find(|(b, _)| b.dir == dir)
                    .ok_or_else(|| Error::new(Code::NotFound, "There is no such backup."))?;
                let at = m.0.created_at;
                c.k.db().read(|d| {
                    let (changes, last_at) = d.query_row(
                        "SELECT count(*), max(at) FROM events WHERE at > ?",
                        [at],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )?;
                    let mut q = d.prepare(
                        "SELECT topic, count(*) n FROM events WHERE at > ? GROUP BY topic ORDER BY n DESC LIMIT 6",
                    )?;
                    let by_topic = q
                        .query_map([at], |r| Ok(Changed { topic: r.get(0)?, count: r.get(1)? }))?
                        .collect::<chausar_kernel::rusqlite::Result<_>>()?;
                    Ok(Since { changes, by_topic, last_at })
                })
            },
        );
        o.add(
            Op::write("backups.restore", "Bring back a backup").ui_only().describe(
                "Make a backup of how things are now, then stop, put the chosen backup's data and files in place and start again.",
            ),
            |c: Ctx, i: ABackup| async move {
                owner(&c)?;
                let dir = folder(&c, &i.id)?;
                let home = c.k.home().root().to_path_buf();
                if home.join(REQUEST).exists() {
                    return Err(Error::new(Code::Conflict, "A backup is already being brought back."));
                }
                if let Err(e) = backup::verify(&dir) {
                    check(&dir, c.k.now());
                    return Err(Error::new(Code::InvalidInput, "This backup cannot be used: it is damaged or changed.")
                        .recovery("Choose another backup.")
                        .detail(format!("{e:#}")));
                }
                // Never while a workspace is on its way to or from another computer.
                let moving = c.k.db().read(|d| {
                    let table = |t: &str| {
                        d.query_row("SELECT 1 FROM sqlite_master WHERE type='table' AND name=?", [t], |_| Ok(()))
                            .is_ok()
                    };
                    let any = |q: &str| d.query_row(q, [], |_| Ok(())).is_ok();
                    Ok((table("holds") && any("SELECT 1 FROM holds WHERE why='leaving'"))
                        || (table("moves") && any("SELECT 1 FROM moves WHERE state NOT IN ('archived')"))
                        || (table("workers")
                            && any("SELECT 1 FROM workers WHERE state IN ('giving','releasing','fetching','checked','waking_here')")))
                })?;
                if moving {
                    return Err(Error::new(Code::NotAllowedNow, "A workspace is moving between computers right now.")
                        .recovery("Wait for it to finish, or take the work back first."));
                }
                match backup::refusal(&home, &dir).map_err(fail)? {
                    None => {}
                    Some(backup::Refusal::Moving) => {
                        return Err(Error::new(
                            Code::NotAllowedNow,
                            "This backup was made while a workspace was moving to another computer, so it cannot come back.",
                        )
                        .recovery("Choose an older or a newer backup."));
                    }
                    Some(backup::Refusal::CameSince(names)) => {
                        return Err(Error::new(
                            Code::NotAllowedNow,
                            "A workspace came here from another computer after this backup, so bringing it back would lose it.",
                        )
                        .recovery("Take a newer backup, or move that workspace away first.")
                        .data(serde_json::json!({ "workspaces": names })));
                    }
                }
                let before = made(&c)?;
                let _ = std::fs::write(home.join("backups").join(&before.id).join(BEFORE), b"");
                let r = Request { from: i.id, before: before.id.clone(), asked_at: c.k.now() };
                crate::daemon::write_atomic(&home.join(REQUEST), &serde_json::to_vec_pretty(&r).unwrap_or_default())
                    .map_err(fail)?;
                tracing::warn!(from = %r.from, before = %r.before, "the owner asked to bring back a backup; stopping to do it");
                // The answer goes out first; then the engine stops and starts again with the backup.
                let k = c.k.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
                    k.shutdown().await;
                });
                Ok(Asked { before: r.before, asked_at: r.asked_at })
            },
        );
        o.add(
            Op::read("backups.restored", "The last backup brought back").ui_only(),
            |c: Ctx, _: chausar_kernel::Empty| async move {
                owner(&c)?;
                let home = c.k.home().root();
                Ok(LastRestore {
                    last: std::fs::read(home.join(RESULT)).ok().and_then(|b| serde_json::from_slice(&b).ok()),
                    waiting: home.join(REQUEST).exists(),
                })
            },
        );
    }
}

/// Whether a restore was asked for, so the engine should start again instead of ending.
pub fn requested(home: &Path) -> bool {
    home.join(REQUEST).exists()
}

/// At start, with the home locked and before the database is opened: finish or undo a restore
/// that was stopped part way, then carry out one that was asked for.
pub fn on_start(home: &Path) -> anyhow::Result<()> {
    let now = chausar_kernel::Clock::System.now();
    let request = home.join(REQUEST);
    let req = match backup::inspection::size(&request) {
        Ok(None) => None,
        Ok(Some(1..=16384)) => {
            let q: Request = serde_json::from_slice(&std::fs::read(&request)?)?;
            anyhow::ensure!(backup_id(&q.from) && backup_id(&q.before), "invalid restore request");
            Some(q)
        }
        _ => anyhow::bail!("cannot read the restore request"),
    };
    let created = |id: &str| {
        backup::list(home).into_iter().find(|(b, _)| b.dir.ends_with(id)).map(|(b, _)| b.created_at)
    };
    let write = |r: &Restored| {
        let _ = crate::daemon::write_atomic(
            &home.join(RESULT),
            &serde_json::to_vec_pretty(r).unwrap_or_default(),
        );
    };
    if let Some(finished) = backup::recover(home)? {
        if let Some(q) = &req {
            let r = Restored {
                at: now,
                from_created_at: created(&q.from).unwrap_or(0),
                from: q.from.clone(),
                before: q.before.clone(),
                ok: finished,
                problem: None,
            };
            write(&if finished {
                r
            } else {
                Restored { problem: Some("It was stopped part way, so nothing was changed.".into()), ..r }
            });
        }
        if req.is_some() {
            std::fs::remove_file(request)?;
        }
        return Ok(());
    }
    let Some(q) = req else { return Ok(()) };
    let dir = home.join("backups").join(&q.from);
    let done = backup::restore_locked(home, &dir);
    if let Err(e) = &done {
        tracing::error!(error = %e, "the backup could not be brought back; the data is as it was");
    }
    write(&Restored {
        at: now,
        from_created_at: created(&q.from).unwrap_or(0),
        from: q.from,
        before: q.before,
        ok: done.is_ok(),
        problem: done.err().map(|e| e.to_string()),
    });
    std::fs::remove_file(home.join(REQUEST))?;
    Ok(())
}

// Keep the selected port for --addr, --addr=, and CHAUSAR_ADDR. Preserve every other
// argument verbatim, including paths that cannot be represented as UTF-8.
fn restart_args(mut args: Vec<OsString>, bound: Option<SocketAddr>) -> Vec<OsString> {
    if let Some(addr) = bound {
        if let Some(i) = args.iter().position(|arg| arg == "--addr") {
            // These arguments have already been accepted by clap.
            args[i + 1] = addr.to_string().into();
        } else if let Some(arg) = args.iter_mut().find(|arg| arg.as_encoded_bytes().starts_with(b"--addr=")) {
            *arg = format!("--addr={addr}").into();
        } else {
            args.push(format!("--addr={addr}").into());
        }
    }
    args
}

#[test]
fn a_restore_stays_on_the_same_origin() {
    let addr = Some("[::1]:52761".parse().unwrap());
    let args = |s: &str| s.split_whitespace().map(OsString::from).collect::<Vec<_>>();
    for (before, after) in [
        ("serve --addr [::1]:0 --ui app", "serve --addr [::1]:52761 --ui app"),
        ("serve --addr=[::1]:0", "serve --addr=[::1]:52761"),
        ("--home test serve", "--home test serve --addr=[::1]:52761"),
    ] {
        assert_eq!(restart_args(args(before), addr), args(after));
    }
    let fixed = args("serve --addr 127.0.0.1:4680");
    assert_eq!(restart_args(fixed.clone(), None), fixed);
}

/// Start this same engine again in this same process (on Unix the process id stays, so whatever
/// watches it sees no change), now that the lock is let go.
pub fn start_again(bound: Option<SocketAddr>) -> anyhow::Result<i32> {
    let exe = std::env::current_exe()?;
    let mut cmd = std::process::Command::new(exe);
    cmd.args(restart_args(std::env::args_os().skip(1).collect(), bound));
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        Err(cmd.exec().into())
    }
    #[cfg(not(unix))]
    {
        Ok(cmd.status()?.code().unwrap_or(1))
    }
}
