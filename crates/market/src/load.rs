//! Reading a playbook folder (or a map of files) into a `Playbook`, reporting every problem with
//! the file and line it is on.

use crate::format::*;
use crate::report::{Level, Report, locate};
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

/// Largest single file and whole playbook, so a package cannot exhaust memory.
pub const MAX_FILE: usize = 256 * 1024;
pub const MAX_TOTAL: usize = 8 * 1024 * 1024;

/// Read a folder into relative path → text. Refuses links, binary files and anything too large.
pub fn read_dir(dir: &Path) -> Result<BTreeMap<String, String>, String> {
    let mut out = BTreeMap::new();
    let mut total = 0usize;
    fn walk(
        root: &Path,
        dir: &Path,
        out: &mut BTreeMap<String, String>,
        total: &mut usize,
    ) -> Result<(), String> {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .map_err(|e| format!("cannot open {}: {e}", dir.display()))?
            .filter_map(|e| e.ok())
            .collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let meta = std::fs::symlink_metadata(e.path()).map_err(|e| e.to_string())?;
            let rel =
                e.path().strip_prefix(root).map_err(|e| e.to_string())?.to_string_lossy().replace('\\', "/");
            if meta.file_type().is_symlink() {
                return Err(format!("{rel} is a link; copy the file in instead"));
            }
            if meta.is_dir() {
                walk(root, &e.path(), out, total)?;
                continue;
            }
            if meta.len() as usize > MAX_FILE {
                return Err(format!("{rel} is larger than {} KB", MAX_FILE / 1024));
            }
            let bytes = plain(&e.path(), MAX_FILE).map_err(|why| format!("{rel} {why}"))?;
            *total += bytes.len();
            if *total > MAX_TOTAL {
                return Err("the playbook is larger than 8 MB".into());
            }
            let text = String::from_utf8(bytes).map_err(|_| format!("{rel} is not text"))?;
            out.insert(rel, text);
        }
        Ok(())
    }
    walk(dir, dir, &mut out, &mut total)?;
    Ok(out)
}

/// Read one plain file of at most `max` bytes. It is opened without following a link and without
/// waiting on a pipe, and what was opened is checked on the open handle: a pipe, socket, device or
/// link that took the name between a look and the read is refused, never read (safety finding 70).
pub fn plain(path: &Path, max: usize) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let mut o = std::fs::OpenOptions::new();
    o.read(true);
    #[cfg(unix)]
    {
        use rustix::fs::OFlags;
        use std::os::unix::fs::OpenOptionsExt;
        o.custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32);
    }
    let f = o.open(path).map_err(|_| "could not be opened as a plain file".to_string())?;
    let meta = f.metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("is not a plain file; copy the file in instead".into());
    }
    if meta.len() as usize > max {
        return Err(format!("is larger than {} KB", max / 1024));
    }
    let mut bytes = Vec::new();
    f.take(max as u64 + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() > max {
        return Err(format!("is larger than {} KB", max / 1024));
    }
    Ok(bytes)
}

/// Parse YAML (or JSON) text into a typed value, reporting the first problem with its line.
pub fn parse_file<T: DeserializeOwned>(r: &mut Report, file: &str, text: &str) -> Option<T> {
    let value: Value = if file.ends_with(".json") {
        match serde_json::from_str(text) {
            Ok(v) => v,
            Err(e) => {
                r.push(
                    Level::Error,
                    "syntax",
                    file,
                    Some(e.line()),
                    "",
                    format!("This is not valid JSON: {e}"),
                );
                return None;
            }
        }
    } else {
        match serde_norway::from_str(text) {
            Ok(v) => v,
            Err(e) => {
                let line = e.location().map(|l| l.line());
                r.push(Level::Error, "syntax", file, line, "", format!("This is not valid YAML: {e}"))
                    .fix("Check indentation (two spaces), and quote text that contains a colon.");
                return None;
            }
        }
    };
    typed(r, file, text, value)
}
pub fn typed<T: DeserializeOwned>(r: &mut Report, file: &str, text: &str, value: Value) -> Option<T> {
    match serde_path_to_error::deserialize::<_, T>(value) {
        Ok(v) => Some(v),
        Err(e) => {
            let path = e.path().to_string();
            let path = if path == "." { String::new() } else { path };
            let inner = e.inner().to_string();
            let line = locate(text, &path);
            // `{reason: a, so the files will arrive.}`: in a flow mapping the comma ends the text
            // and the rest becomes a field name. Say that, not "unknown field".
            let broken = inner
                .strip_prefix("unknown field `")
                .and_then(|x| x.split('`').next())
                .filter(|f| f.contains(' ') || f.ends_with('.'))
                .map(str::to_string);
            let msg = match &broken {
                Some(f) => format!(
                    "{}: \"{f}\" was read as a field name. In {{...}} a comma ends the text before it, so the words after it became a field. Put the text in quotes.",
                    if path.is_empty() { "The file" } else { &path }
                ),
                None => format!("{}: {inner}", if path.is_empty() { "The file" } else { &path }),
            };
            let p = r.push(Level::Error, "shape", file, line, &path, msg);
            if broken.is_some() {
                p.fix("Write it as reason: \"the whole text, commas and all\".");
            } else if inner.contains("unknown field") {
                p.fix("Check the spelling against docs/guides/playbooks.md; unknown fields are refused.");
            }
            None
        }
    }
}

/// Split `---` front matter from a Markdown body. Returns (front matter, body, body line).
pub fn front_matter(text: &str) -> Option<(&str, &str, usize)> {
    let rest = text.strip_prefix("---\n").or_else(|| text.strip_prefix("---\r\n"))?;
    let end = rest.find("\n---")?;
    let fm = &rest[..end];
    let after = &rest[end + 4..];
    let body = after.strip_prefix('\n').or_else(|| after.strip_prefix("\r\n")).unwrap_or(after);
    let line = fm.lines().count() + 3;
    Some((fm, body, line))
}

#[derive(serde::Deserialize)]
struct SkillFront {
    name: String,
    description: String,
    #[serde(default)]
    #[allow(dead_code)]
    license: Option<String>,
    #[serde(default, rename = "allowed-tools")]
    #[allow(dead_code)]
    allowed_tools: Option<Value>,
    #[serde(default)]
    #[allow(dead_code)]
    metadata: Option<Value>,
    #[serde(default)]
    #[allow(dead_code)]
    version: Option<Value>,
}

/// Parse a SKILL.md in the common format.
pub fn skill(
    r: &mut Report,
    file: &str,
    id: &str,
    text: &str,
    files: BTreeMap<String, String>,
) -> Option<SkillDoc> {
    let Some((fm, body, _)) = front_matter(text) else {
        r.push(
            Level::Error,
            "skill_front_matter",
            file,
            Some(1),
            "",
            "A SKILL.md starts with --- front matter holding name and description.",
        );
        return None;
    };
    let v: Value = match serde_norway::from_str(fm) {
        Ok(v) => v,
        Err(e) => {
            r.push(
                Level::Error,
                "syntax",
                file,
                e.location().map(|l| l.line() + 1),
                "",
                format!("The front matter is not valid YAML: {e}"),
            );
            return None;
        }
    };
    let f: SkillFront = typed(r, file, fm, v)?;
    if f.name != id {
        r.push(
            Level::Warning,
            "skill_name",
            file,
            Some(2),
            "name",
            format!("The skill is named \"{}\" but its folder is \"{id}\".", f.name),
        )
        .fix("Use the folder name as the skill name.");
    }
    if f.description.trim().len() < 20 {
        r.push(
            Level::Error,
            "skill_description",
            file,
            Some(3),
            "description",
            "Say in a sentence what the skill does and when to use it; agents choose skills by this text.",
        );
    }
    if body.trim().len() < 200 {
        r.push(
            Level::Warning,
            "skill_thin",
            file,
            None,
            "",
            "The skill body is very short. A skill teaches a procedure: steps, rules and an example.",
        );
    }
    Some(SkillDoc { id: id.into(), name: f.name, description: f.description, body: body.into(), files })
}

/// Load every part of a playbook. Returns `None` when a required part could not be read; the
/// report says why.
pub fn load(files: &BTreeMap<String, String>, r: &mut Report) -> Option<Playbook> {
    for path in files.keys() {
        let top = path.split('/').next().unwrap_or("");
        let known_file = REQUIRED_FILES.contains(&path.as_str())
            || OPTIONAL_FILES.contains(&path.as_str())
            || path == "README.md";
        let in_folder = FOLDERS.iter().any(|(d, exts)| {
            top == *d && path.contains('/') && exts.iter().any(|x| path.ends_with(&format!(".{x}")))
        });
        if !known_file && !in_folder {
            r.push(
                Level::Error,
                "unexpected_file",
                path,
                None,
                "",
                "This file is not part of the playbook format.",
            )
            .fix("Move it into one of the folders in docs/guides/playbooks.md, or remove it.");
        }
    }
    for f in REQUIRED_FILES {
        if !files.contains_key(*f) {
            r.push(Level::Error, "missing_file", f, None, "", format!("{f} is missing."))
                .fix("Every playbook has all nine section files.");
        }
    }
    let get = |r: &mut Report, f: &str| -> Option<Value> {
        let t = files.get(f)?;
        match serde_norway::from_str::<Value>(t) {
            Ok(v) => Some(v),
            Err(e) => {
                r.push(
                    Level::Error,
                    "syntax",
                    f,
                    e.location().map(|l| l.line()),
                    "",
                    format!("This is not valid YAML: {e}"),
                );
                None
            }
        }
    };
    macro_rules! section {
        ($f:literal) => {
            get(r, $f).and_then(|v| typed(r, $f, &files[$f], v))
        };
    }
    let manifest: Option<Manifest> = section!("playbook.yaml");
    let business: Option<Business> = section!("business.yaml");
    let sales: Option<Sales> = section!("sales.yaml");
    let objects: Option<Objects> = section!("objects.yaml");
    let team: Option<Team> = section!("team.yaml");
    let connectors: Option<Connectors> = section!("connectors.yaml");
    let delivery: Option<Delivery> = section!("delivery.yaml");
    let billing: Option<Billing> = section!("billing.yaml");
    let measure: Option<Measure> = section!("measure.yaml");
    let routines: Routines = if files.contains_key("routines.yaml") {
        section!("routines.yaml").unwrap_or_default()
    } else {
        Routines::default()
    };

    let mut workflows = Vec::new();
    let mut messages = Vec::new();
    let mut skills = Vec::new();
    let mut tests = Vec::new();
    let mut samples = Vec::new();
    for (path, text) in files {
        if path.starts_with("workflows/") {
            if let Some(w) = parse_file::<WorkflowFile>(r, path, text) {
                workflows.push(w);
            }
        } else if path.starts_with("messages/") {
            let Some((fm, body, body_line)) = front_matter(text) else {
                r.push(
                    Level::Error,
                    "message_front_matter",
                    path,
                    Some(1),
                    "",
                    "A message starts with --- front matter (id, title, channel, audience, purpose).",
                );
                continue;
            };
            let meta = match serde_norway::from_str::<Value>(fm) {
                Ok(v) => typed::<MessageMeta>(r, path, &format!("---\n{fm}"), v),
                Err(e) => {
                    r.push(
                        Level::Error,
                        "syntax",
                        path,
                        e.location().map(|l| l.line() + 1),
                        "",
                        format!("The front matter is not valid YAML: {e}"),
                    );
                    None
                }
            };
            if let Some(meta) = meta {
                messages.push(Message { path: path.clone(), meta, body: body.into(), body_line });
            }
        } else if let Some(rest) = path.strip_prefix("skills/") {
            let Some((id, file)) = rest.split_once('/') else {
                r.push(
                    Level::Error,
                    "skill_layout",
                    path,
                    None,
                    "",
                    "Skills live in their own folder: skills/<name>/SKILL.md.",
                );
                continue;
            };
            if file == "SKILL.md" {
                let extra: BTreeMap<String, String> = files
                    .iter()
                    .filter_map(|(p, t)| {
                        p.strip_prefix(&format!("skills/{id}/"))
                            .filter(|f| *f != "SKILL.md")
                            .map(|f| (f.to_string(), t.clone()))
                    })
                    .collect();
                if let Some(s) = skill(r, path, id, text, extra) {
                    skills.push(s);
                }
            }
        } else if path.starts_with("tests/") {
            if let Some(mut s) = parse_file::<Scenario>(r, path, text) {
                s.path = path.clone();
                tests.push(s);
            }
        } else if path.starts_with("samples/") {
            let title = text
                .lines()
                .find(|l| l.starts_with("# "))
                .map(|l| l[2..].trim().to_string())
                .unwrap_or_else(|| path.clone());
            samples.push(Sample { path: path.clone(), title, text: text.clone() });
        }
    }
    for (path, text) in files.iter().filter(|(p, _)| p.starts_with("skills/")) {
        let id = path.trim_start_matches("skills/").split('/').next().unwrap_or("");
        if !files.contains_key(&format!("skills/{id}/SKILL.md")) && path.ends_with(".md") && !text.is_empty()
        {
            r.push(Level::Error, "skill_layout", path, None, "", format!("skills/{id}/ has no SKILL.md."));
        }
    }
    Some(Playbook {
        manifest: manifest?,
        business: business?,
        sales: sales?,
        objects: objects?,
        team: team?,
        connectors: connectors?,
        routines,
        delivery: delivery?,
        billing: billing?,
        measure: measure?,
        workflows,
        messages,
        skills,
        tests,
        samples,
        files: files.clone(),
    })
}
