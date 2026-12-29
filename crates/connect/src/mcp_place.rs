//! A saved secret belongs to one exact place: the program (its file and the files its arguments
//! name, by path and sha256, its arguments, its folder) or the address (scheme, host, port, path),
//! as the owner agreed to them. When any of it changes, by an update, an edit, an import, a rollback,
//! an agent's proposal or a file changed on disk, the secret is not handed over until the owner says
//! yes to a sentence that names what gets it now, what got it before and which secret. Until then
//! the server does not start. Starting it without the secret is the easy answer.
//!
//! A secret is known again wherever it turns up by a keyed hash of its value (`marks`), so copying
//! it to a new server, as a marketplace update does, does not make it agreed for the new place.

use chausar_kernel::db::Tx;
use chausar_kernel::rusqlite::{self, params};
use chausar_kernel::shown::Shown;
use chausar_kernel::{Code, Ctx, Error, Result, Secret};
use hmac::{KeyInit, Mac};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::mcp::{McpServer, Transport};

use crate::mcp_launch as launch;

/// Where a server's secrets go.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[schemars(rename = "McpPlace")]
pub enum Place {
    Program {
        /// The file that runs, found as starting it would find it. `None`: not found.
        path: Option<String>,
        sha256: Option<String>,
        args: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cwd: Option<String>,
        /// Files its arguments name (a script), each with its sha256.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<(String, String)>,
        /// A runner that fetches a package each time (`npx x`), and whether its version is fixed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        runner: Option<Runner>,
        /// The whole launch, field by field (`launch::launch`).
        #[serde(default)]
        launch: BTreeMap<String, String>,
        /// The folders it loads code from beside its script, each with a hash of all their files.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        folders: Vec<(String, String)>,
    },
    Address {
        scheme: String,
        host: String,
        port: Option<u16>,
        path: String,
        /// The whole launch: the full address with its query, every header.
        #[serde(default)]
        launch: BTreeMap<String, String>,
    },
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "McpRunner")]
pub struct Runner {
    pub tool: String,
    pub package: String,
    pub pinned: bool,
}

/// The question the owner is asked before a secret goes somewhere new.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "McpAsking")]
pub struct Asking {
    /// What would get it now, in words.
    pub now: String,
    /// What got it before, in words, when known.
    pub before: Option<String>,
    /// Which secrets, by name.
    pub secrets: Vec<String>,
    /// The whole question.
    pub sentence: String,
    /// Said when a package runner fetches whatever version is newest.
    pub unpinned: Option<String>,
    /// What differs from what was agreed, one thing each: a new environment value, another address.
    #[serde(default)]
    pub new: Vec<String>,
    /// What the answer names, so an answer to an older question runs nothing.
    pub seen: String,
    /// The places in full, kept with the question; not for screens.
    #[serde(default)]
    pub place: Option<Place>,
    #[serde(default)]
    pub was: Option<Place>,
    /// Stored before Chausar kept track of where secrets go: nothing is known about before.
    #[serde(default)]
    pub untracked: bool,
}

/// Where the program would really be started from, and what it is, without the values of its
/// environment and headers. For what `mcp.add` shows.
pub fn place_of(t: &Transport, path_env: Option<&str>) -> Place {
    place_with(t, path_env, &BTreeMap::new())
}
/// The place in full. `values`: what `launch::recorded` made of each environment value and header.
pub fn place_with(t: &Transport, path_env: Option<&str>, values: &BTreeMap<String, String>) -> Place {
    let mut launch = launch::launch(t, values);
    match t {
        Transport::Stdio { command, args, cwd, .. } => {
            let dir = cwd.as_deref().map(PathBuf::from);
            let found = find(command, dir.as_deref(), path_env);
            let sha256 = found.as_deref().and_then(file_hash);
            if let Some(by) = found.as_deref().and_then(launch::run_by) {
                let file = find(&by, dir.as_deref(), path_env);
                let hash = file.as_deref().and_then(file_hash).unwrap_or_default();
                let path = file.map_or(by, |f| f.display().to_string());
                launch.insert("run by".into(), format!("{path} {hash}").trim().to_string());
            }
            let files = args
                .iter()
                .filter_map(|a| {
                    let p = launch::argument_path(a, dir.as_deref());
                    let real = p.canonicalize().ok().filter(|r| r.is_file())?;
                    Some((real.display().to_string(), file_hash(&real)?))
                })
                .collect();
            Place::Program {
                path: found.map(|p| p.display().to_string()),
                sha256,
                args: args.clone(),
                cwd: cwd.clone(),
                files,
                runner: runner(command, args),
                launch,
                folders: launch::folders(t),
            }
        }
        Transport::Http { url, .. } => match url::Url::parse(url) {
            Ok(u) => Place::Address {
                scheme: u.scheme().into(),
                host: u.host_str().unwrap_or("").into(),
                port: u.port_or_known_default(),
                path: u.path().into(),
                launch,
            },
            Err(_) => Place::Address {
                scheme: String::new(),
                host: url.clone(),
                port: None,
                path: String::new(),
                launch,
            },
        },
    }
}

/// The file `command` names, as the system would find it: through PATH when it has no slash.
fn find(command: &str, cwd: Option<&Path>, path_env: Option<&str>) -> Option<PathBuf> {
    find_matching(command, cwd, path_env, runnable)
}

// Keep a non-executable file out of the approved place, even when reporting
// why the search failed. Never fall back to starting it through a shell.
pub(crate) async fn execution_denied(ctx: &Ctx, s: &McpServer) -> bool {
    let path = path_env(ctx, &s.id, &s.transport);
    let Transport::Stdio { command, cwd, .. } = &s.transport else { return false };
    let (command, cwd) = (command.clone(), cwd.clone());
    tokio::task::spawn_blocking(move || {
        find_matching(&command, cwd.as_deref().map(Path::new), path.as_deref(), |p| !runnable(p)).is_some()
    })
    .await
    .unwrap_or(false)
}

fn find_matching(
    command: &str,
    cwd: Option<&Path>,
    path_env: Option<&str>,
    accept: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    let real = |p: PathBuf| p.canonicalize().ok().filter(|r| r.is_file() && accept(r));
    if command.contains('/') {
        let p = Path::new(command);
        return real(if p.is_absolute() { p.to_path_buf() } else { cwd?.join(p) });
    }
    let path = path_env.map(str::to_string).or_else(|| std::env::var("PATH").ok())?;
    std::env::split_paths(&path).find_map(|d| real(d.join(command)))
}
#[cfg(unix)]
fn runnable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    p.metadata().is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
}
#[cfg(not(unix))]
fn runnable(_: &Path) -> bool {
    true
}
fn file_hash(p: &Path) -> Option<String> {
    if launch::database_file(p) {
        return None;
    }
    use std::io::Read;
    let mut f = std::fs::File::open(p).ok()?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Some(hex::encode(h.finalize()))
}

/// A runner that fetches a package when it starts, and the package it fetches.
fn runner(command: &str, args: &[String]) -> Option<Runner> {
    let tool = Path::new(command).file_name()?.to_str()?.to_string();
    let mut rest = args.iter().map(String::as_str);
    let python = match tool.as_str() {
        "npx" | "bunx" | "pnpx" => false,
        "uvx" => true,
        "pnpm" | "yarn" if rest.next() == Some("dlx") => false,
        "npm" if rest.next() == Some("exec") => false,
        "pipx" if rest.next() == Some("run") => true,
        "uv" if rest.next() == Some("tool") && rest.next() == Some("run") => true,
        _ => return None,
    };
    let mut package = None;
    while let Some(a) = rest.next() {
        match a {
            "-p" | "--package" | "--from" | "--spec" => {
                package = rest.next().map(str::to_string);
                break;
            }
            "--" => {
                package = rest.next().map(str::to_string);
                break;
            }
            a if a.starts_with("--package=") || a.starts_with("--from=") || a.starts_with("--spec=") => {
                package = a.split_once('=').map(|x| x.1.to_string());
                break;
            }
            a if a.starts_with('-') => {}
            a => {
                package = Some(a.to_string());
                break;
            }
        }
    }
    let package = package?;
    // A path is a file on this computer, not something fetched.
    if package.starts_with(['.', '/', '~']) {
        return None;
    }
    Some(Runner { pinned: pinned(&package, python), tool, package })
}
/// An exact version: `name@1.2.3`, `@scope/name@1.2.3`, `name==1.2.3`.
fn pinned(spec: &str, python: bool) -> bool {
    let exact = |v: &str| {
        let core = v.split(['-', '+']).next().unwrap_or("");
        let parts: Vec<_> = core.split('.').collect();
        parts.len() >= 2 && parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
    };
    if python && let Some((_, v)) = spec.split_once("==") {
        return exact(v.trim());
    }
    let body = spec.strip_prefix('@').unwrap_or(spec);
    body.rsplit_once('@').is_some_and(|(_, v)| exact(v))
}

/// The place in words a person can check.
pub fn words(p: &Place) -> String {
    match p {
        Place::Program { path, sha256, args, cwd, files, .. } => {
            let mut s = match (path, sha256) {
                (Some(p), Some(h)) => format!("the program {p} (sha256 {})", &h[..12.min(h.len())]),
                (Some(p), None) => format!("the program {p}"),
                (None, _) => "a program that is not on this computer".into(),
            };
            if !args.is_empty() {
                s.push_str(&format!(" with the arguments \"{}\"", args.join(" ")));
            }
            for (f, h) in files {
                s.push_str(&format!(", reading {f} (sha256 {})", &h[..12.min(h.len())]));
            }
            if let Some(d) = cwd {
                s.push_str(&format!(", in the folder {d}"));
            }
            s
        }
        Place::Address { scheme, host, port, path, launch } => match launch.get("url") {
            Some(u) => format!("the address {u}"),
            None => match port {
                Some(n) => format!("the address {scheme}://{host}:{n}{path}"),
                None => format!("the address {scheme}://{host}{path}"),
            },
        },
    }
}
fn unpinned_words(p: &Place) -> Option<String> {
    let Place::Program { runner: Some(r), .. } = p else { return None };
    (!r.pinned).then(|| {
        format!(
            "{} fetches {} from the internet each time it starts, and no version is fixed, so a newer version gets it without being asked about. Fix a version in its arguments to stop that.",
            r.tool, r.package
        )
    })
}

/// The secrets a server holds, by name, as a person reads them.
pub fn secret_names(s: &McpServer) -> Vec<String> {
    let mut out: Vec<String> = match &s.transport {
        Transport::Stdio { env, .. } => env.keys().map(|k| format!("{k} (environment variable)")).collect(),
        Transport::Http { headers, .. } => headers.keys().map(|k| format!("{k} (header)")).collect(),
    };
    if s.signed_in {
        out.push("your sign-in".into());
    }
    out
}
/// Vault names of the secrets in a transport.
fn vault_names(id: &str, t: &Transport) -> Vec<(String, String)> {
    match t {
        Transport::Stdio { env, .. } => {
            env.keys().map(|k| (k.clone(), format!("mcp:{id}:env:{k}"))).collect()
        }
        Transport::Http { headers, .. } => {
            headers.keys().map(|k| (k.clone(), format!("mcp:{id}:header:{k}"))).collect()
        }
    }
}

/// A keyed hash of a secret's value: the same value is recognised, and nothing in the database can
/// be turned back into it.
pub fn mark(ctx: &Ctx, tx: &Tx, value: &str) -> Result<String> {
    const KEY: &str = "mcp:marks-key";
    let key = match ctx.k.vault().get_in(tx, KEY)? {
        Some(k) => k,
        None => {
            let k = Secret::new(hex::encode(rand::random::<[u8; 32]>()));
            ctx.k.vault().put(tx, KEY, &k)?;
            k
        }
    };
    let mut m = hmac::Hmac::<Sha256>::new_from_slice(key.expose().as_bytes())
        .map_err(|_| Error::internal("mark key"))?;
    m.update(value.as_bytes());
    Ok(hex::encode(m.finalize().into_bytes()))
}

/// What `launch::recorded` makes of each saved environment value and header of a stored server.
fn values_of(ctx: &Ctx, tx: &Tx, id: &str, t: &Transport) -> Result<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    for (k, v) in vault_names(id, t) {
        if let Some(s) = ctx.k.vault().get(&v)? {
            let m = mark(ctx, tx, s.expose())?;
            out.insert(k.clone(), launch::recorded(&k, s.expose(), &|_| m.clone()));
        }
    }
    Ok(out)
}

/// The PATH a server's program would be found through: its own, when it is given one.
fn path_env(ctx: &Ctx, id: &str, t: &Transport) -> Option<String> {
    let Transport::Stdio { env, .. } = t else { return None };
    env.contains_key("PATH")
        .then(|| ctx.k.vault().get(&format!("mcp:{id}:env:PATH")).ok().flatten())?
        .map(|s| s.expose().to_string())
}

/// When a server is stored: its secrets are agreed for its place, unless a value was agreed for
/// another place before. Then the owner is asked first.
pub fn on_add(ctx: &Ctx, tx: &Tx, id: &str, t: &Transport, secrets: &[(String, String)]) -> Result<()> {
    let path = t_path(t, secrets);
    let mut marks = BTreeMap::new();
    let mut values = BTreeMap::new();
    for (name, value) in secrets {
        let m = mark(ctx, tx, value)?;
        values.insert(short(name).to_string(), launch::recorded(short(name), value, &|_| m.clone()));
        marks.insert(short(name).to_string(), m);
    }
    let place = place_with(t, path.as_deref(), &values);
    let before = elsewhere(ctx, tx, id, &marks, &place)?;
    let (agreed, asking) = match before {
        None => (Some(&place), None),
        Some((before, names)) => {
            let names: Vec<String> = names.iter().map(|n| label(t, n)).collect();
            (None, Some(asking(&place, before.as_ref(), names)))
        }
    };
    tx.execute(
        "UPDATE mcp_servers SET agreed=?, marks=?, asking=? WHERE id=?",
        params![
            agreed.map(serde_json::to_string).transpose()?,
            serde_json::to_string(&marks)?,
            asking.map(|a| serde_json::to_string(&a)).transpose()?,
            id
        ],
    )?;
    Ok(())
}
fn t_path(t: &Transport, secrets: &[(String, String)]) -> Option<String> {
    matches!(t, Transport::Stdio { .. })
        .then(|| secrets.iter().find(|(k, _)| k.ends_with(":env:PATH")).map(|(_, v)| v.clone()))
        .flatten()
}
/// `mcp:<id>:env:NAME` to `NAME`.
fn short(vault_name: &str) -> &str {
    vault_name.rsplit(':').next().unwrap_or(vault_name)
}
fn label(t: &Transport, name: &str) -> String {
    match t {
        Transport::Stdio { .. } => format!("{name} (environment variable)"),
        Transport::Http { .. } => format!("{name} (header)"),
    }
}

/// A value of these marks that was agreed for another place, any server, removed ones included.
fn elsewhere(
    ctx: &Ctx,
    tx: &Tx,
    id: &str,
    marks: &BTreeMap<String, String>,
    place: &Place,
) -> Result<Option<(Option<Place>, Vec<String>)>> {
    if marks.is_empty() {
        return Ok(None);
    }
    backfill(ctx, tx)?;
    let mut q =
        tx.prepare("SELECT agreed, marks, asking FROM mcp_servers WHERE id<>? AND marks IS NOT NULL")?;
    let rows: Vec<(Option<String>, String, Option<String>)> =
        q.query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
    for (agreed, theirs, asked) in rows {
        let theirs: BTreeMap<String, String> = serde_json::from_str(&theirs).unwrap_or_default();
        let agreed: Option<Place> = agreed.and_then(|a| serde_json::from_str(&a).ok());
        if agreed.as_ref() == Some(place) {
            continue;
        }
        let names: Vec<String> =
            marks.iter().filter(|(_, m)| theirs.values().any(|t| t == *m)).map(|(n, _)| n.clone()).collect();
        if names.is_empty() {
            continue;
        }
        let before = agreed
            .or_else(|| asked.and_then(|a| serde_json::from_str::<Asking>(&a).ok()).and_then(|a| a.place));
        return Ok(Some((before, names)));
    }
    Ok(None)
}

/// Servers stored before this rule: one with a secret asks once at its next start, one without starts.
fn backfill(ctx: &Ctx, tx: &Tx) -> Result<()> {
    let mut q = tx.prepare("SELECT id, transport, oauth IS NOT NULL FROM mcp_servers WHERE marks IS NULL")?;
    let old: Vec<(String, String, bool)> =
        q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
    for (id, t, signed_in) in old {
        let Ok(t) = serde_json::from_str::<Transport>(&t) else { continue };
        let mut marks = BTreeMap::new();
        for (k, v) in vault_names(&id, &t) {
            if let Some(s) = ctx.k.vault().get(&v)? {
                marks.insert(k, mark(ctx, tx, s.expose())?);
            }
        }
        let values = values_of(ctx, tx, &id, &t)?;
        let place = place_with(&t, path_env(ctx, &id, &t).as_deref(), &values);
        // Where its secret went before was never written down, so nothing is taken as agreed: the
        // owner is asked once. One without a secret has nothing to give and starts as before.
        let (agreed, asking) = if marks.is_empty() && !signed_in {
            (Some(serde_json::to_string(&place)?), None)
        } else {
            (None, Some(serde_json::to_string(&Asking { untracked: true, ..asking(&place, None, vec![]) })?))
        };
        tx.execute(
            "UPDATE mcp_servers SET agreed=?, marks=?, asking=? WHERE id=?",
            params![agreed, serde_json::to_string(&marks)?, asking, id],
        )?;
    }
    Ok(())
}
fn asking(now: &Place, before: Option<&Place>, secrets: Vec<String>) -> Asking {
    asked(now, before, secrets, false)
}
fn asked(now: &Place, before: Option<&Place>, secrets: Vec<String>, untracked: bool) -> Asking {
    let (n, b) = (words(now), before.map(words));
    let which = secrets.join(", ");
    let new = launch::changes(before, now);
    let sentence = match &b {
        Some(b) => format!("Give your saved {which} to {n}? Until now it went to {b}."),
        None if untracked => format!(
            "Give your saved {which} to {n}? Chausar did not keep track of where it went before this update."
        ),
        None => format!("Give your saved {which} to {n}? It was saved for somewhere else."),
    };
    let sentence =
        if new.is_empty() { sentence } else { format!("{sentence} What is new: {}.", new.join("; ")) };
    let unpinned = unpinned_words(now);
    let seen = hex::encode(Sha256::digest(
        serde_json::to_string(&json!([now, before, secrets, untracked])).unwrap_or_default().as_bytes(),
    ));
    Asking {
        new,
        untracked,
        now: n,
        before: b,
        secrets,
        sentence,
        unpinned,
        seen,
        place: Some(now.clone()),
        was: before.cloned(),
    }
}

/// Before a server is started with its secrets: the place it would start is the place they were
/// agreed for. Otherwise nothing starts and the question is stored for the page.
pub fn check(ctx: &Ctx, s: &McpServer, now: &Place) -> Result<()> {
    crate::mcp::repair::verify(ctx, s, now)?;
    match question_at(ctx, s, now)? {
        None => Ok(()),
        Some(a) => {
            let id = s.id.clone();
            ctx.write(|tx| {
                crate::mcp::get(tx, &s.workspace_id, &id)?.ensure_policy()?;
                tx.execute(
                    "UPDATE mcp_servers SET asking=? WHERE id=?",
                    params![serde_json::to_string(&a)?, id],
                )?;
                Ok(())
            })?;
            Err(not_handed_over(&s.title, &a))
        }
    }
}
pub fn not_handed_over(title: &str, a: &Asking) -> Error {
    Error::new(Code::NotAllowedNow, format!("{title} was not started: {}", a.sentence))
        .recovery("Say yes to give it, or start it without it.")
        .data(json!({ "need": "hand_over", "asking": a }))
}

/// Where the server would start now. Reads files, so off the async threads.
pub async fn here(ctx: &Ctx, s: &McpServer) -> Place {
    let (t, path) = (s.transport.clone(), path_env(ctx, &s.id, &s.transport));
    let values = if binds_tool_approval(s) {
        BTreeMap::new()
    } else {
        ctx.write(|tx| values_of(ctx, tx, &s.id, &t)).unwrap_or_default()
    };
    tokio::task::spawn_blocking(move || place_with(&t, path.as_deref(), &values)).await.unwrap_or(
        Place::Address {
            scheme: String::new(),
            host: String::new(),
            port: None,
            path: String::new(),
            launch: BTreeMap::new(),
        },
    )
}

/// With no saved environment, there is no separate secret handover to check the program.
pub(crate) fn binds_tool_approval(s: &McpServer) -> bool {
    matches!(&s.transport, Transport::Stdio { env, .. } if env.is_empty())
}

pub(crate) fn program_fingerprint(place: &Place) -> Option<String> {
    matches!(place, Place::Program { path: Some(_), sha256: Some(_), .. })
        .then(|| crate::content_hash(&json!(place)))
}

pub(crate) fn program_changed() -> Error {
    Error::conflict("The local MCP program changed.")
        .recovery("Ask again, and the owner will see it as it is now.")
}

pub(crate) async fn review_program(
    ctx: &Ctx,
    s: &McpServer,
    input: &serde_json::Value,
    f: &mut chausar_kernel::Facts,
) {
    let place = here(ctx, s).await;
    let Some(fingerprint) = program_fingerprint(&place) else {
        f.unread = Some(
            Error::new(Code::Missing, "The local MCP program could not be checked.")
                .recovery("Check that the program is installed and the command is right."),
        );
        return;
    };
    if f.shown.is_empty() {
        f.shown = chausar_kernel::shown::input_in_words(input);
    }
    f.shown.push(Shown::new("Local MCP program", format!("{} [{}]", words(&place), &fingerprint[..12])));
    f.content = Some(fingerprint);
}

/// The question as it stands now, or `None` when the secrets may go where the server starts.
pub async fn question(ctx: &Ctx, s: &McpServer) -> Result<Option<Asking>> {
    let now = here(ctx, s).await;
    question_at(ctx, s, &now)
}
fn question_at(ctx: &Ctx, s: &McpServer, now: &Place) -> Result<Option<Asking>> {
    let names = secret_names(s);
    if names.is_empty() {
        return Ok(None);
    }
    let id = s.id.clone();
    let (agreed, stored): (Option<String>, Option<String>) = ctx.write(|tx| {
        backfill(ctx, tx)?;
        Ok(tx.query_row("SELECT agreed, asking FROM mcp_servers WHERE id=?", [&id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?)
    })?;
    let agreed: Option<Place> = agreed.and_then(|a| serde_json::from_str(&a).ok());
    if agreed.as_ref() == Some(now) {
        return Ok(None);
    }
    // Agreed for nowhere yet, because the value was copied from another server: that one's place.
    let stored: Option<Asking> = stored.and_then(|a| serde_json::from_str(&a).ok());
    let untracked = agreed.is_none() && stored.as_ref().is_some_and(|a| a.untracked);
    let before = agreed.or_else(|| stored.and_then(|a| a.was));
    Ok(Some(asked(now, before.as_ref(), names, untracked)))
}

/// The owner's answer. Yes: the secrets go to where the server starts now. No: they are taken out
/// of this server, which then starts without them.
pub async fn answer(ctx: &Ctx, s: &McpServer, seen: &str, give: bool) -> Result<()> {
    s.ensure_policy()?;
    let Some(q) = question(ctx, s).await? else { return Ok(()) };
    let id = s.id.clone();
    if q.seen != seen {
        ctx.write(|tx| {
            crate::mcp::get(tx, &s.workspace_id, &id)?.ensure_policy()?;
            tx.execute(
                "UPDATE mcp_servers SET asking=? WHERE id=?",
                params![serde_json::to_string(&q)?, id],
            )?;
            Ok(())
        })?;
        return Err(Error::conflict("This has changed since you opened it.")
            .recovery("Read it again and answer.")
            .data(json!({ "asking": q })));
    }
    ctx.write(|tx| {
        crate::mcp::get(tx, &s.workspace_id, &id)?.ensure_policy()?;
        if !give {
            ctx.k.vault().remove_prefix(tx, &format!("mcp:{id}:env:"))?;
            ctx.k.vault().remove_prefix(tx, &format!("mcp:{id}:header:"))?;
            tx.execute("UPDATE mcp_servers SET oauth=NULL, marks='{}' WHERE id=?", [&id])?;
        }
        // No: the place is the same start, now without the values that were taken out.
        let place = match q.place.clone() {
            Some(mut p) if !give => {
                let empty = launch::launch(&s.transport, &BTreeMap::new());
                match &mut p {
                    Place::Program { launch, .. } | Place::Address { launch, .. } => *launch = empty,
                }
                Some(p)
            }
            p => p,
        };
        tx.execute(
            "UPDATE mcp_servers SET agreed=?, asking=NULL, tools='[]', effects='{}' WHERE id=?",
            params![place.as_ref().map(serde_json::to_string).transpose()?, id],
        )?;
        Ok(())
    })
}

/// What the yes shows: what gets it now, what got it before, which secrets.
pub fn shown(q: &Asking) -> Vec<Shown> {
    let mut out = vec![match &q.before {
        Some(b) => Shown::change("Gets it", b.clone(), q.now.clone()),
        None => Shown::new("Gets it", q.now.clone()),
    }];
    out.push(Shown::new("Secret", q.secrets.join(", ")));
    for n in &q.new {
        out.push(Shown::new("What is new", n.clone()));
    }
    if let Some(u) = &q.unpinned {
        out.push(Shown::new("Version", u.clone()));
    }
    out
}

/// What `mcp.add` shows: what runs, or the address, and the secrets it gets there.
pub fn shown_for_add(t: &Transport) -> Vec<Shown> {
    let place = place_of(t, None);
    let mut out = vec![Shown::new("Runs", words(&place))];
    if matches!(t, Transport::Http { legacy_sse: true, .. }) {
        out.push(Shown::new("Connection type", "Legacy HTTP + SSE"));
    }
    let names: Vec<String> = match t {
        Transport::Stdio { env, .. } => env.keys().map(|k| format!("{k} (environment variable)")).collect(),
        Transport::Http { headers, .. } => headers.keys().map(|k| format!("{k} (header)")).collect(),
    };
    if !names.is_empty() {
        out.push(Shown::new("Secrets it gets", names.join(", ")));
    }
    if let Some(u) = unpinned_words(&place) {
        out.push(Shown::new("Version", u));
    }
    if let Place::Program { folders, .. } = &place {
        for (f, _) in folders.iter().filter(|(_, h)| h == launch::UNCHECKED) {
            // Too large to check: what runs from it can change without a question.
            out.push(Shown::new("Code that can change unseen", f.clone()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_runner_is_pinned_only_by_an_exact_version() {
        let r = |c: &str, a: &[&str]| runner(c, &a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(r("npx", &["-y", "@acme/mcp@1.4.2"]).map(|r| r.pinned), Some(true));
        assert_eq!(r("npx", &["-y", "@acme/mcp"]).map(|r| r.pinned), Some(false));
        assert_eq!(r("npx", &["-y", "@acme/mcp@latest"]).map(|r| r.pinned), Some(false));
        assert_eq!(r("npx", &["x@^1.2.0"]).map(|r| r.pinned), Some(false));
        assert_eq!(r("/usr/local/bin/uvx", &["mcp-server-time==0.6.2"]).map(|r| r.pinned), Some(true));
        assert_eq!(r("uvx", &["--from", "mcp-time", "mcp-time"]).map(|r| r.package), Some("mcp-time".into()));
        assert_eq!(r("pnpm", &["dlx", "x@2.0.0"]).map(|r| r.pinned), Some(true));
        assert!(r("node", &["server.js"]).is_none());
        assert!(r("npx", &["./local"]).is_none());
    }
}
