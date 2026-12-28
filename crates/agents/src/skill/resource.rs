//! Local skill imports keep script sources as revision text.
use super::{Skill, SkillFile};
use chausar_kernel::{Code, Error, Result};
use regex::Regex;
use std::collections::HashSet;
use std::sync::LazyLock;

const LIMIT: usize = 64_000;
const LOCAL: &str = "skill-file";

fn script_folder(path: &str) -> bool {
    path.split(['/', '\\']).any(|part| part.eq_ignore_ascii_case("scripts"))
}

pub(super) fn is_script_source(path: &str) -> bool {
    let Some((folder, rest)) = path.split_once('/') else { return false };
    folder.eq_ignore_ascii_case("scripts")
        && rest.rsplit_once('.').is_some_and(|(_, ext)| {
            ["sh", "bash", "py", "js", "mjs", "ts"].iter().any(|allowed| ext.eq_ignore_ascii_case(allowed))
        })
}

pub(super) fn validate_import(origin: Option<&str>, files: &[SkillFile], owner: bool) -> Result<()> {
    if origin != Some(LOCAL) || !files.iter().any(|f| script_folder(&f.path)) {
        return Ok(());
    }
    if !owner {
        return Err(Error::new(Code::Denied, "The owner has not given you this skill."));
    }
    static SEGMENT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[\p{L}\p{N}_-][\p{L}\p{N}\p{M}_. -]*$").unwrap());
    static PRIVATE_NAME: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?:^|[/_. -])(?:credentials?|cookies?|secrets?|passwords?|tokens?|private[_-]?key)(?:[/_. -]|$)").unwrap()
    });
    static CONTROL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\p{Cc}\p{Cf}]").unwrap());
    let mut paths = HashSet::new();
    for file in files {
        let path = &file.path;
        if !paths.insert(path.to_lowercase()) {
            return Err(invalid_source());
        }
        if !script_folder(path) {
            continue;
        }
        if file.text.len() > LIMIT {
            return Err(Error::invalid("That skill is too large."));
        }
        let text = file.text.strip_prefix('\u{feff}').unwrap_or(&file.text);
        if !is_script_source(path)
            || path.encode_utf16().count() > 320
            || path.split('/').count() > 10
            || !path.split('/').all(|part| SEGMENT.is_match(part) && !part.ends_with(['.', ' ']))
            || PRIVATE_NAME.is_match(path)
            || !crate::redact::safe_to_share(path)
            || !crate::redact::safe_to_share(text)
            || text.trim().is_empty()
            || CONTROL.find_iter(text).any(|m| !matches!(m.as_str(), "\n" | "\r" | "\t"))
        {
            return Err(invalid_source());
        }
    }
    Ok(())
}

fn invalid_source() -> Error {
    Error::invalid("That is not a skill file.")
}

/// Agent discovery keeps the procedure and sends source reads through the revision-pinned operation.
pub(crate) fn hide_scripts(skill: &mut Skill) {
    for version in skill.current.iter_mut().chain(&mut skill.proposed) {
        version.files.retain(|file| !is_script_source(&file.path));
    }
}
