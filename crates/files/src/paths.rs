//! Workspace paths that cannot escape.
//!
//! Every path from a person, an agent or a zip file goes through `RelPath::parse` before it touches
//! the disk, and through `Roots::resolve` to become a real location. Together they refuse `..`,
//! absolute paths, symbolic links, device names and characters some systems cannot store, and they
//! compare names the way the most forgiving file system would (case and Unicode form ignored), so the
//! same file is the same file on macOS, Windows and Linux.

use chausar_kernel::{Code, Error, Result};
use std::path::{Path, PathBuf};
use unicode_normalization::UnicodeNormalization;

/// Top-level folder under which owner-linked folders appear.
pub const LINKED: &str = "Linked";
/// Prefix of Chausar's own temporary files; never listed, never synced.
pub const TEMP_PREFIX: &str = ".chausar-";
const MAX_NAME: usize = 255;
const MAX_PATH: usize = 1024;

/// A clean path relative to a workspace's files: NFC, `/`-separated, no empty, `.` or `..` parts.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RelPath(String);

impl RelPath {
    pub fn root() -> Self {
        RelPath(String::new())
    }
    pub fn parse(input: &str) -> Result<Self> {
        let raw = input.trim().replace('\\', "/");
        if raw.chars().any(|c| c.is_control()) {
            return Err(bad(input, "has characters that cannot be part of a file name"));
        }
        if raw.starts_with('~') || raw.as_bytes().get(1) == Some(&b':') {
            return Err(bad(input, "points outside this workspace"));
        }
        let mut parts = Vec::new();
        for part in raw.split('/') {
            match part {
                "" | "." => continue,
                ".." => return Err(bad(input, "points outside this workspace")),
                p => parts.push(check_name(p).map_err(|why| bad(input, why))?),
            }
        }
        // The agent settings editor owns these two files at the managed workspace root.
        // Keep their bytes out of general file access, version history, and the search index.
        if let [area, _, file, ..] = parts.as_slice()
            && area.eq_ignore_ascii_case("Agents")
            && ["AGENTS.md", "CLAUDE.md"].iter().any(|name| file.eq_ignore_ascii_case(name))
        {
            return Err(Error::new(Code::Denied, "Open this instruction file from the agent’s settings."));
        }
        let s = parts.join("/");
        if s.len() > MAX_PATH {
            return Err(bad(input, "is too long"));
        }
        Ok(RelPath(s))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
    pub fn is_root(&self) -> bool {
        self.0.is_empty()
    }
    /// The comparison form: two paths with the same key are the same file.
    pub fn key(&self) -> String {
        key_of(&self.0)
    }
    pub fn name(&self) -> &str {
        self.0.rsplit('/').next().unwrap_or("")
    }
    pub fn parent(&self) -> RelPath {
        match self.0.rfind('/') {
            Some(i) => RelPath(self.0[..i].to_string()),
            None => RelPath::root(),
        }
    }
    pub fn join(&self, name: &str) -> Result<RelPath> {
        RelPath::parse(&format!("{}/{name}", self.0))
    }
    pub fn components(&self) -> impl Iterator<Item = &str> {
        self.0.split('/').filter(|p| !p.is_empty())
    }
    /// Whether `self` is `other` or inside it.
    pub fn within(&self, other: &RelPath) -> bool {
        let (a, b) = (self.key(), other.key());
        b.is_empty() || a == b || a.starts_with(&format!("{b}/"))
    }
    /// Replace the leading `from` with `to`.
    pub fn rebase(&self, from: &RelPath, to: &RelPath) -> Result<RelPath> {
        let rest = self.0.get(from.0.len()..).unwrap_or("").trim_start_matches('/');
        if rest.is_empty() { Ok(to.clone()) } else { to.join(rest) }
    }
}
impl std::fmt::Display for RelPath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

pub fn key_of(s: &str) -> String {
    s.nfc().flat_map(char::to_lowercase).collect()
}

fn bad(input: &str, why: &str) -> Error {
    Error::new(Code::InvalidInput, format!("\"{}\" {why}.", input.chars().take(120).collect::<String>()))
        .recovery("Use a path inside the workspace, like Reports/2026/summary.pdf.")
}

fn check_name(p: &str) -> std::result::Result<String, &'static str> {
    let name: String = p.nfc().collect();
    if name.len() > MAX_NAME {
        return Err("has a name that is too long");
    }
    if name.ends_with(' ') || name.ends_with('.') {
        return Err("has a name ending in a space or dot, which some computers cannot store");
    }
    if name.chars().any(|c| matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*')) {
        return Err("has one of < > : \" | ? * in a name");
    }
    let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit());
    if device {
        return Err("uses a name reserved by Windows");
    }
    if name.starts_with(TEMP_PREFIX) {
        return Err("uses a name Chausar keeps for itself");
    }
    Ok(name)
}

/// Where a workspace's files live, and the folders the owner linked.
#[derive(Debug, Clone)]
pub struct Roots {
    /// The workspace's own folder.
    pub files: PathBuf,
    /// `(name, canonical disk path)` for each linked folder.
    pub linked: Vec<(String, PathBuf)>,
}

/// A resolved location on disk.
#[derive(Debug, Clone)]
pub struct Located {
    pub rel: RelPath,
    pub disk: PathBuf,
    /// The folder no path may leave.
    pub base: PathBuf,
}

impl Roots {
    /// Find `rel` on disk. Existing parts are matched case- and form-insensitively and must not be
    /// symbolic links; missing parts keep the spelling given. Never returns a path outside its base.
    pub fn resolve(&self, rel: &RelPath) -> Result<Located> {
        let mut parts: Vec<&str> = rel.components().collect();
        let (base, mut shown) = match parts.first() {
            Some(first) if key_of(first) == key_of(LINKED) => {
                let Some(name) = parts.get(1) else {
                    return Ok(Located {
                        rel: rel.clone(),
                        disk: self.files.join(LINKED),
                        base: self.files.clone(),
                    });
                };
                let (n, p) =
                    self.linked.iter().find(|(n, _)| key_of(n) == key_of(name)).ok_or_else(|| {
                        Error::new(Code::NotFound, format!("There is no linked folder called \"{name}\"."))
                    })?;
                parts.drain(..2);
                (p.clone(), vec![LINKED.to_string(), n.clone()])
            }
            _ => (self.files.clone(), vec![]),
        };
        let mut disk = base.clone();
        let mut exists = true;
        for part in parts {
            let actual = if exists { match_entry(&disk, part)? } else { None };
            let name = match actual {
                Some(a) => a,
                None => {
                    exists = false;
                    part.to_string()
                }
            };
            disk.push(&name);
            if exists {
                let meta = std::fs::symlink_metadata(&disk)?;
                if meta.file_type().is_symlink() {
                    return Err(Error::new(
                        Code::Denied,
                        "That path goes through a shortcut (symbolic link), which Chausar does not follow.",
                    )
                    .recovery("Link the real folder instead.")
                    .detail(disk.display()));
                }
            }
            shown.push(name.nfc().collect());
        }
        debug_assert!(disk.starts_with(&base));
        Ok(Located { rel: RelPath(shown.join("/")), disk, base })
    }
}

/// The real name of `want` in `dir`, matched exactly first, then ignoring case and Unicode form.
fn match_entry(dir: &Path, want: &str) -> Result<Option<String>> {
    match std::fs::symlink_metadata(dir.join(want)) {
        Ok(_) => {
            // On case-insensitive disks the lookup succeeds for any case; find the stored spelling.
            let k = key_of(want);
            if let Ok(rd) = std::fs::read_dir(dir) {
                for e in rd.flatten() {
                    let n = e.file_name().to_string_lossy().to_string();
                    if n == want {
                        return Ok(Some(n));
                    }
                    if key_of(&n) == k {
                        return Ok(Some(n));
                    }
                }
            }
            Ok(Some(want.to_string()))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let k = key_of(want);
            let Ok(rd) = std::fs::read_dir(dir) else { return Ok(None) };
            Ok(rd.flatten().map(|e| e.file_name().to_string_lossy().to_string()).find(|n| key_of(n) == k))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotADirectory => {
            Err(Error::conflict("A file is in the way of that folder.").detail(e))
        }
        Err(e) => Err(e.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn refuses_escapes() {
        for p in ["../x", "a/../../b", "~/x", "C:/Windows", "a/\0b", "con.txt", "a/b.", "x|y", ".chausar-tmp"]
        {
            assert!(RelPath::parse(p).is_err(), "{p} should be refused");
        }
        assert_eq!(RelPath::parse("/a//b/./c/").unwrap().as_str(), "a/b/c");
        assert_eq!(RelPath::parse("a\\b").unwrap().as_str(), "a/b");
    }

    #[test]
    fn managed_rules_use_the_agent_editor() {
        for path in ["Agents/Studio/AGENTS.md", "agents/Studio/claude.MD", "Agents/Studio/CLAUDE.md/other"] {
            assert_eq!(RelPath::parse(path).unwrap_err().code, Code::Denied, "{path}");
        }
        for path in ["Project/AGENTS.md", "Linked/Studio/AGENTS.md", "Agents/Studio/Project/CLAUDE.md"] {
            assert!(RelPath::parse(path).is_ok(), "{path}");
        }
    }

    #[test]
    fn same_file_whatever_case_or_form() {
        let nfd = "Re\u{301}sume\u{301}.pdf";
        let nfc = "Résumé.pdf";
        assert_eq!(RelPath::parse(nfd).unwrap().key(), RelPath::parse(&nfc.to_uppercase()).unwrap().key());
        assert_eq!(RelPath::parse(nfd).unwrap().as_str(), nfc);
    }

    #[test]
    fn resolves_inside_and_refuses_links() {
        let dir = tempfile::tempdir().unwrap();
        let files = dir.path().join("files");
        std::fs::create_dir_all(files.join("Docs")).unwrap();
        std::fs::write(files.join("Docs/Note.txt"), "x").unwrap();
        let roots = Roots { files: files.clone(), linked: vec![] };
        let l = roots.resolve(&RelPath::parse("docs/note.TXT").unwrap()).unwrap();
        assert_eq!(l.rel.as_str(), "Docs/Note.txt");
        assert_eq!(l.disk, files.join("Docs/Note.txt"));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/etc", files.join("out")).unwrap();
            let e = roots.resolve(&RelPath::parse("out/passwd").unwrap()).unwrap_err();
            assert_eq!(e.code, Code::Denied);
        }
    }

    #[test]
    fn linked_folders_map_to_their_disk_path() {
        let dir = tempfile::tempdir().unwrap();
        let site = dir.path().join("site");
        std::fs::create_dir_all(&site).unwrap();
        let roots = Roots { files: dir.path().join("files"), linked: vec![("Site".into(), site.clone())] };
        let l = roots.resolve(&RelPath::parse("linked/site/index.html").unwrap()).unwrap();
        assert_eq!(l.disk, site.join("index.html"));
        assert_eq!(l.rel.as_str(), "Linked/Site/index.html");
        assert!(roots.resolve(&RelPath::parse("Linked/Other/x").unwrap()).is_err());
    }

    proptest! {
        #[test]
        fn parsed_paths_never_escape(s in "[a-zA-Z0-9 ./\\\\_\u{e9}\u{301}-]{0,40}") {
            if let Ok(p) = RelPath::parse(&s) {
                prop_assert!(!p.as_str().split('/').any(|c| c == ".." || c == "." ));
                prop_assert!(!p.as_str().starts_with('/'));
                let dir = std::env::temp_dir().join("chausar-prop-root");
                let roots = Roots { files: dir.clone(), linked: vec![] };
                if let Ok(l) = roots.resolve(&p) { prop_assert!(l.disk.starts_with(&dir)); }
            }
        }
    }
}
