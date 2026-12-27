//! The market's operations. One surface: screens, CLI, agents and workflows call these.

use crate::check::{self, CheckReport};
use crate::{Modules, load};
use chausar_kernel::{Ctx, Error, Op, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct CheckInput {
    /// A playbook folder on this computer.
    #[serde(default)]
    pub path: Option<String>,
    /// Or the files themselves, by relative path.
    #[serde(default)]
    pub files: Option<BTreeMap<String, String>>,
}

/// Other playbooks next to `dir`, for the copied-text check.
pub fn siblings(dir: &std::path::Path) -> Vec<(String, BTreeMap<String, String>)> {
    let Some(parent) = dir.parent() else { return vec![] };
    let Ok(rd) = std::fs::read_dir(parent) else { return vec![] };
    let mut out = Vec::new();
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir()
            && p != dir
            && p.join("playbook.yaml").exists()
            && let Ok(files) = load::read_dir(&p)
        {
            out.push((e.file_name().to_string_lossy().to_string(), files));
        }
    }
    out
}

pub fn register(s: &mut Setup, modules: Modules) {
    let m = modules.clone();
    s.ops.add(
        Op::read("playbooks.check", "Check a playbook")
            .describe("Validate a playbook folder or set of files: shape, every reference, tools against this engine, templates, formulas, and its test scenarios run with invented data. Returns problems by file and line.")
            .timeout(600),
        move |_c: Ctx, i: CheckInput| {
            let m = m.clone();
            async move {
                let (files, others) = match (i.path, i.files) {
                    (Some(p), _) => {
                        let dir = PathBuf::from(p);
                        (load::read_dir(&dir).map_err(Error::invalid)?, siblings(&dir))
                    }
                    (None, Some(f)) => (f, vec![]),
                    _ => return Err(Error::invalid("Give a folder path or the files.")),
                };
                let (k, home) = crate::scratch_engine(&m).await;
                let report: CheckReport = check::check(&k, &files, &others).await;
                k.shutdown().await;
                let _ = std::fs::remove_dir_all(home);
                Ok(report)
            }
        },
    );
}
