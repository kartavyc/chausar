//! Terminals and managed background processes on real pseudo-terminals.
//!
//! Output goes three ways: live signals on the terminal's id (`output {seq, data}`, `exit {code}`),
//! an in-memory scrollback a screen replays when it reconnects, and a log file for processes that
//! outlive anyone watching. The child gets a clean environment (`env`) and starts in a workspace folder.

pub mod ask;
pub mod busy;
pub mod command;
pub mod env;
mod flags;
mod held;
mod known;
pub mod reach;
pub mod removal;
mod runs;
mod show;
mod state;
mod words;
pub mod yes;

use chausar_kernel::{Code, Error, Kernel, Ms, NewEvent, Result, machine, new_id};
use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use rusqlite::{OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// Scrollback kept in memory per terminal.
const SCROLLBACK: usize = 512 * 1024;

machine! {
    /// A shell or a background process.
    TerminalMachine: "terminal" on "terminals";
    states TerminalState {
        Running = "running" ("Running."),
        Exited = "exited" final ("Finished by itself."),
        Stopped = "stopped" final ("Stopped on request."),
        Lost = "lost" final ("Chausar restarted while it was running, so it was ended."),
    }
    events TerminalEvent { Exit = "exit", Stop = "stop", Lose = "lose" }
    Running: Exit => Exited, Stop => Stopped, Lose => Lost;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TerminalKind {
    /// An interactive shell for a person or an agent.
    Shell,
    /// A command that runs in the background with its output kept.
    Process,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Terminal {
    pub id: String,
    pub kind: TerminalKind,
    pub title: String,
    pub command: String,
    /// Workspace folder it started in.
    pub cwd: String,
    pub state: TerminalState,
    pub exit_code: Option<i32>,
    pub pid: Option<u32>,
    pub by: String,
    pub cols: u16,
    pub rows: u16,
    pub confinement: Confinement,
    pub created_at: Ms,
    pub updated_at: Ms,
}
fn load(r: &rusqlite::Row) -> rusqlite::Result<Terminal> {
    Ok(Terminal {
        id: r.get("id")?,
        kind: chausar_kernel::enum_col(r, "kind")?,
        title: r.get("title")?,
        command: r.get("command")?,
        cwd: r.get("cwd")?,
        state: chausar_kernel::enum_col(r, "state")?,
        exit_code: r.get("exit_code")?,
        pid: r.get("pid")?,
        by: r.get("by")?,
        cols: r.get("cols")?,
        rows: r.get("rows")?,
        confinement: chausar_kernel::enum_col(r, "confinement")?,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
    })
}

/// What a reconnecting screen needs: everything kept so far, and the position to follow from.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Attached {
    pub terminal: Terminal,
    pub scrollback: String,
    /// Bytes of output so far; live `output` signals carry the position after their data.
    pub seq: u64,
}

struct Session {
    writer: Mutex<Box<dyn Write + Send>>,
    master: Mutex<Box<dyn portable_pty::MasterPty + Send>>,
    killer: Mutex<Box<dyn portable_pty::ChildKiller + Send + Sync>>,
    out: Mutex<Scroll>,
    /// Its process number, and whether that number may already belong to another program.
    #[cfg(unix)]
    leader: Option<rustix::process::Pid>,
    #[cfg(unix)]
    reaped: Mutex<bool>,
}
#[derive(Default)]
struct Scroll {
    buf: Vec<u8>,
    seq: u64,
}

/// Running sessions, shared by every call. Provided to the kernel at setup.
#[derive(Default)]
pub struct Hub(Mutex<HashMap<String, Arc<Session>>>);

#[derive(Clone)]
pub struct Terminals {
    k: Kernel,
    live: Arc<Hub>,
}

pub struct Spawn {
    pub ws: String,
    pub by: String,
    pub kind: TerminalKind,
    pub title: Option<String>,
    /// `None` starts the person's shell.
    pub command: Option<String>,
    pub cwd: PathBuf,
    pub cwd_shown: String,
    pub cols: u16,
    pub rows: u16,
    /// Rules for a confined command; `None` runs it as the person (the owner's own terminals).
    pub confine: Option<chausar_confine::Rules>,
    pub confinement: Confinement,
    /// The folder and every file the question showed: held while a command that reaches beyond the
    /// workspace runs.
    pub places: Vec<PathBuf>,
}

/// How far a terminal's commands can reach.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Confinement {
    /// Runs as the person: everything they can reach.
    None,
    /// Its workspace folder and a temporary folder; no network.
    Confined,
    /// Confined, with network or other folders the owner allowed.
    Widened,
}

impl Terminals {
    pub fn of(k: &Kernel) -> Result<Self> {
        let live = k.ext::<Hub>().ok_or_else(|| Error::internal("terminal hub not set up"))?;
        Ok(Terminals { k: k.clone(), live })
    }
    fn session(&self, id: &str) -> Result<Arc<Session>> {
        self.live.0.lock().unwrap_or_else(|p| p.into_inner()).get(id).cloned().ok_or_else(|| {
            Error::new(Code::NotAllowedNow, "That terminal is no longer running.").recovery("Open a new one.")
        })
    }
    pub fn get(&self, ws: &str, id: &str) -> Result<Terminal> {
        self.k.db().read(|c| {
            c.query_row("SELECT * FROM terminals WHERE id=? AND workspace_id=?", params![id, ws], load)
                .optional()?
                .ok_or_else(|| Error::not_found("terminal", id))
        })
    }
    pub fn list(&self, ws: &str, all: bool) -> Result<Vec<Terminal>> {
        self.k.db().read(|c| {
            let mut q = c.prepare_cached("SELECT * FROM terminals WHERE workspace_id=? AND (?2 OR state='running') ORDER BY created_at DESC LIMIT 200")?;
            Ok(q.query_map(params![ws, all], load)?.collect::<rusqlite::Result<_>>()?)
        })
    }

    /// Mark whatever was running before a restart as lost.
    pub fn recover(&self) -> Result<usize> {
        self.k.db().write(|tx| {
            let ids: Vec<String> = {
                let mut q = tx.prepare("SELECT id FROM terminals WHERE state='running'")?;
                q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
            };
            for id in &ids {
                tx.advance::<TerminalMachine>(id, TerminalEvent::Lose, Some("engine restarted"))?;
                crate::cleanup::queue_command(&self.k, tx, id)?;
            }
            Ok(ids.len())
        })
    }

    pub fn spawn(&self, s: Spawn) -> Result<Terminal> {
        // The check and the start are one step: two commands cannot both pass it.
        let _one_at_a_time = busy::START.lock().unwrap_or_else(|e| e.into_inner());
        busy::admit(&self.k, &s)?;
        removal::admit(&self.k, &s)?;
        let pty = native_pty_system();
        let size = PtySize { rows: s.rows.max(2), cols: s.cols.max(10), pixel_width: 0, pixel_height: 0 };
        let pair = pty
            .openpty(size)
            .map_err(|e| Error::unavailable("A terminal could not be opened on this computer.").detail(e))?;
        let shell = env::shell();
        let (program, args): (OsString, Vec<OsString>) = match &s.command {
            None if cfg!(windows) => (shell.clone().into(), vec![]),
            None => (shell.clone().into(), vec!["-i".into()]),
            Some(line) if cfg!(windows) => ("cmd.exe".into(), vec!["/C".into(), line.into()]),
            Some(line) => ("/bin/sh".into(), vec!["-c".into(), line.into()]),
        };
        let id = new_id("term");
        // A confined command gets its own temporary folder, which is also its home: no settings,
        // keys or history of the person's.
        let private = match &s.confine {
            Some(_) => {
                let p = self.k.home().dir("terminals")?.join("tmp").join(&id);
                std::fs::create_dir_all(&p)?;
                Some(p.canonicalize()?)
            }
            None => None,
        };
        let ports: Vec<u16> = match s.confine.as_ref().map(|r| &r.net) {
            Some(chausar_confine::Net::LocalPorts(p)) => p.clone(),
            Some(chausar_confine::Net::Open { local_ports, .. }) => local_ports.clone(),
            _ => vec![],
        };
        let (program, args) = match (&s.confine, &private) {
            (Some(rules), Some(tmp)) => {
                let mut rules = chausar_confine::Rules { tmp: tmp.clone(), ..rules.clone() };
                // Its own terminal and no other.
                if let Some(tty) = pair.master.tty_name() {
                    rules.write.push(tty);
                }
                chausar_confine::wrap(&program, &args, &rules).ok_or_else(|| {
                    Error::new(Code::NotAllowedNow, "This computer cannot confine commands.")
                        .recovery("Ask the owner to run it.")
                })?
            }
            _ => (program, args),
        };
        let mut cmd = CommandBuilder::new(program);
        cmd.args(args);
        env::clean_pty(&mut cmd);
        if let Some(tmp) = &private {
            cmd.env("HOME", tmp);
            cmd.env("TMPDIR", tmp);
            // zsh writes here-documents under TMPPREFIX (default /tmp/zsh), not TMPDIR.
            cmd.env("TMPPREFIX", tmp.join("zsh"));
            cmd.env("ZDOTDIR", tmp);
            cmd.env("HISTFILE", tmp.join(".history"));
            if let Some(p) = ports.first() {
                cmd.env("PORT", p.to_string());
                let all: Vec<String> = ports.iter().map(u16::to_string).collect();
                cmd.env("CHAUSAR_PORTS", all.join(","));
            }
            // The developer tools' own programs, so `git` and `python3` do not go through the
            // shims and their shared cache.
            if let Some(dev) = chausar_confine::developer_bin() {
                let path = std::env::var_os("PATH").unwrap_or_default();
                let mut dirs: Vec<PathBuf> = vec![dev];
                dirs.extend(std::env::split_paths(
                    &env::clean().into_iter().find(|(k, _)| k == "PATH").map(|(_, v)| v).unwrap_or(path),
                ));
                cmd.env("PATH", std::env::join_paths(dirs).unwrap_or_default());
            }
            if let Some(h) = std::env::var_os("HOME").map(PathBuf::from) {
                // The Rust toolchains are readable (`toolchains`); rustup finds them through this.
                if h.join(".rustup").exists() {
                    cmd.env("RUSTUP_HOME", h.join(".rustup"));
                }
            }
        }
        cmd.cwd(&s.cwd);
        let child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|e| Error::unavailable("That command could not be started.").detail(e))?;
        drop(pair.slave);
        let pid = child.process_id();
        let logs = self.k.home().dir("terminals")?;
        let log_path = logs.join(format!("{id}.log"));
        let command = s.command.clone().unwrap_or_else(|| shell.clone());
        let title = s.title.clone().filter(|t| !t.trim().is_empty()).unwrap_or_else(|| match s.kind {
            TerminalKind::Shell => "Terminal".into(),
            TerminalKind::Process => command.chars().take(60).collect(),
        });
        let t = self.k.db().write_as(&s.by, |tx| {
            tx.execute(
                "INSERT INTO terminals(id,workspace_id,kind,title,command,cwd,state,pid,by,log_path,cols,rows,created_at,updated_at,confinement) VALUES(?,?,?,?,?,?,'running',?,?,?,?,?,?,?,?)",
                params![id, s.ws, chausar_kernel::enum_str(&s.kind)?, title, command, s.cwd_shown, pid, s.by, log_path.to_string_lossy(), size.cols, size.rows, tx.now, tx.now, chausar_kernel::enum_str(&s.confinement)?],
            )?;
            tx.emit(NewEvent::new(&s.ws, "terminals", "created", &id, json!({"kind": s.kind, "title": title})))?;
            Ok(tx.query_row("SELECT * FROM terminals WHERE id=?", [&id], load)?)
        })?;
        let reader = pair.master.try_clone_reader().map_err(Error::internal)?;
        let writer = pair.master.take_writer().map_err(Error::internal)?;
        let session = Arc::new(Session {
            writer: Mutex::new(writer),
            killer: Mutex::new(child.clone_killer()),
            master: Mutex::new(pair.master),
            out: Mutex::default(),
            #[cfg(unix)]
            leader: removal::leader(pid),
            #[cfg(unix)]
            reaped: Mutex::new(false),
        });
        busy::register(&id, s.places.clone());
        self.live.0.lock().unwrap_or_else(|p| p.into_inner()).insert(id.clone(), session.clone());
        self.pump(id.clone(), s.ws.clone(), reader, session, log_path, child, private.is_some());
        Ok(t)
    }

    #[allow(clippy::too_many_arguments)]
    fn pump(
        &self,
        id: String,
        ws: String,
        mut reader: Box<dyn Read + Send>,
        session: Arc<Session>,
        log: PathBuf,
        mut child: Box<dyn portable_pty::Child + Send + Sync>,
        private: bool,
    ) {
        let k = self.k.clone();
        let ended = session.clone();
        let reading = std::thread::Builder::new().name(format!("pty-{id}")).spawn({
            let (k, id, ws) = (k.clone(), id.clone(), ws.clone());
            move || {
                let mut log = std::fs::OpenOptions::new().create(true).append(true).open(&log).ok();
                let mut buf = [0u8; 16 * 1024];
                let mut carry: Vec<u8> = Vec::new();
                loop {
                    let n = match reader.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => n,
                    };
                    if let Some(l) = log.as_mut() {
                        let _ = l.write_all(&buf[..n]);
                    }
                    let seq = {
                        let mut o = session.out.lock().unwrap_or_else(|p| p.into_inner());
                        o.buf.extend_from_slice(&buf[..n]);
                        if o.buf.len() > SCROLLBACK {
                            let cut = o.buf.len() - SCROLLBACK;
                            o.buf.drain(..cut);
                        }
                        o.seq += n as u64;
                        o.seq
                    };
                    // Never split a character between two signals.
                    carry.extend_from_slice(&buf[..n]);
                    let good = utf8_prefix(&carry);
                    let text = String::from_utf8_lossy(&carry[..good]).into_owned();
                    carry.drain(..good);
                    k.signal(Some(&ws), &id, "output", json!({"seq": seq, "data": text}));
                }
            }
        });
        let live = self.live.clone();
        std::thread::spawn(move || {
            let status = ended.reap(child.as_mut());
            if let Ok(h) = reading {
                let _ = h.join();
            }
            live.0.lock().unwrap_or_else(|p| p.into_inner()).remove(&id);
            busy::release(&id);
            if private {
                crate::cleanup::discard_command(&k, &id);
            }
            let code = status.ok().map(|s| s.exit_code() as i32);
            let _ = k.db().write(|tx| {
                let state: String =
                    tx.query_row("SELECT state FROM terminals WHERE id=?", [&id], |r| r.get(0))?;
                tx.execute("UPDATE terminals SET exit_code=? WHERE id=?", params![code, id])?;
                if state == "running" {
                    tx.advance::<TerminalMachine>(&id, TerminalEvent::Exit, None)?;
                }
                tx.wake_jobs(&crate::cleanup::command_key(&id))?;
                Ok(())
            });
            k.signal(Some(&ws), &id, "exit", json!({"code": code}));
            tracing::debug!(terminal = %id, workspace = %ws, ?code, "terminal ended");
        });
    }

    pub fn input(&self, id: &str, data: &str) -> Result<()> {
        let s = self.session(id)?;
        let mut w = s.writer.lock().unwrap_or_else(|p| p.into_inner());
        w.write_all(data.as_bytes())?;
        w.flush()?;
        Ok(())
    }
    pub fn resize(&self, ws: &str, id: &str, cols: u16, rows: u16) -> Result<()> {
        let s = self.session(id)?;
        s.master
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .resize(PtySize {
                rows: rows.clamp(2, 500),
                cols: cols.clamp(10, 1000),
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(Error::internal)?;
        self.k.db().write(|tx| {
            Ok(tx.execute(
                "UPDATE terminals SET cols=?, rows=? WHERE id=? AND workspace_id=?",
                params![cols, rows, id, ws],
            )?)
        })?;
        Ok(())
    }
    pub fn attach(&self, ws: &str, id: &str) -> Result<Attached> {
        let terminal = self.get(ws, id)?;
        let (scrollback, seq) = match self.session(id) {
            Ok(s) => {
                let o = s.out.lock().unwrap_or_else(|p| p.into_inner());
                let skip = o.buf.len() - utf8_suffix_start(&o.buf);
                (String::from_utf8_lossy(&o.buf[skip..]).into_owned(), o.seq)
            }
            Err(_) => {
                let text = self.logs(ws, id, SCROLLBACK as u64)?;
                let n = text.len() as u64;
                (text, n)
            }
        };
        Ok(Attached { terminal, scrollback, seq })
    }
    /// The end of a terminal's log, up to `tail` bytes.
    pub fn logs(&self, ws: &str, id: &str, tail: u64) -> Result<String> {
        self.get(ws, id)?;
        let path: String = self
            .k
            .db()
            .read(|c| Ok(c.query_row("SELECT log_path FROM terminals WHERE id=?", [id], |r| r.get(0))?))?;
        let Ok(bytes) = std::fs::read(path) else { return Ok(String::new()) };
        let from = bytes.len().saturating_sub(tail as usize);
        Ok(String::from_utf8_lossy(&bytes[from..]).into_owned())
    }
    pub fn stop(&self, by: &str, ws: &str, id: &str) -> Result<Terminal> {
        let t = self.get(ws, id)?;
        if t.state != TerminalState::Running {
            return Ok(t);
        }
        self.k.db().write_as(by, |tx| tx.advance::<TerminalMachine>(id, TerminalEvent::Stop, None))?;
        if let Ok(s) = self.session(id) {
            let _ = s.killer.lock().unwrap_or_else(|p| p.into_inner()).kill();
        }
        self.get(ws, id)
    }
    /// Stop everything, for shutdown.
    pub fn stop_all(&self) {
        let all: Vec<Arc<Session>> =
            self.live.0.lock().unwrap_or_else(|p| p.into_inner()).values().cloned().collect();
        for s in all {
            let _ = s.killer.lock().unwrap_or_else(|p| p.into_inner()).kill();
        }
    }
}

/// Length of the longest prefix that does not end inside a UTF-8 character.
fn utf8_prefix(b: &[u8]) -> usize {
    match std::str::from_utf8(b) {
        Ok(_) => b.len(),
        Err(e) if e.error_len().is_none() => e.valid_up_to(),
        Err(_) => b.len(),
    }
}
/// How many bytes at the end to keep so the text starts on a character boundary.
fn utf8_suffix_start(b: &[u8]) -> usize {
    let mut i = 0;
    while i < b.len().min(4) && (b[i] & 0xC0) == 0x80 {
        i += 1;
    }
    b.len() - i
}
