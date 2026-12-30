//! Hermes supplies provider-qualified choices. Keep the complete wire ID, even
//! when two services offer the same model or a custom endpoint has its own slug.

use super::Acp;
use crate::{fault, models::compatible::valid_id, runtime::ModelInfo};
use schemars::JsonSchema;
use serde::Serialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Read-only discovery of the owner's existing Hermes Agent installation (never copies secrets).
#[derive(Debug, Clone, Serialize, JsonSchema, PartialEq, Eq)]
pub struct HermesEnvironment {
    pub exists: bool,
    pub has_soul_md: bool,
    pub memory_files: usize,
    pub skills: Vec<String>,
}

pub fn default_home() -> Option<PathBuf> {
    if let Ok(custom) = std::env::var("HERMES_HOME") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed));
        }
    }
    std::env::var("HOME").ok().filter(|h| !h.is_empty()).map(|h| PathBuf::from(h).join(".hermes"))
}

/// Inspect the user's Hermes home directory read-only for SOUL.md, memories, skills and skill names.
pub fn inspect_environment(home_override: Option<&Path>) -> HermesEnvironment {
    let home = home_override
        .map(Path::to_path_buf)
        .or_else(default_home)
        .unwrap_or_else(|| PathBuf::from(".hermes"));
    let exists = home.is_dir();
    let has_soul_md = exists && (home.join("SOUL.md").is_file() || home.join("soul.md").is_file());
    let memory_files = if exists {
        let mem_dir = home.join("memories");
        std::fs::read_dir(mem_dir)
            .ok()
            .map(|rd| rd.filter_map(Result::ok).filter(|e| e.path().is_file()).count())
            .unwrap_or(0)
    } else {
        0
    };
    let mut skills = Vec::new();
    if exists && let Ok(rd) = std::fs::read_dir(home.join("skills")) {
        for entry in rd.filter_map(Result::ok) {
            if entry.file_type().is_ok_and(|ty| ty.is_dir())
                && let Some(name) = entry.file_name().to_str()
                && !name.starts_with('.')
            {
                skills.push(name.to_string());
            }
        }
        skills.sort();
    }
    HermesEnvironment { exists, has_soul_md, memory_files, skills }
}

impl Acp {
    pub(super) fn is_hermes(&self) -> bool {
        self.about.id == "hermes"
    }
}

pub(super) fn clean(models: &mut Vec<ModelInfo>) {
    let mut seen = HashSet::new();
    models.retain_mut(|m| {
        let id = &m.id;
        if seen.len() >= 4096
            || !valid_id(id)
            || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-.:/+".contains(&b))
            || id.split([':', '/']).any(|part| part.is_empty() || fault::scrub(part) != part)
            || !seen.insert(id.clone())
        {
            return false;
        }
        // Labels and descriptions may contain private endpoint or account details.
        m.name.clone_from(id);
        m.description = None;
        true
    });
}
