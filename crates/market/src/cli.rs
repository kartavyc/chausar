//! `chausar playbook check <dir>`: the validator for authors, printing problems as
//! `file:line: level: message`.

use crate::check::{self, Verdict};
use crate::report::Level;
use crate::{Modules, load, ops};
use std::path::Path;

/// Returns the process exit code: 0 when it passes (or is only incomplete without `strict`).
pub async fn playbook_check(dir: &Path, modules: Modules, json: bool, strict: bool) -> i32 {
    let files = match load::read_dir(dir) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("{}: {e}", dir.display());
            return 2;
        }
    };
    let others = ops::siblings(dir);
    let (k, home) = crate::scratch_engine(&modules).await;
    let rep = check::check(&k, &files, &others).await;
    k.shutdown().await;
    let _ = std::fs::remove_dir_all(home);
    if json {
        println!("{}", serde_json::to_string_pretty(&rep).unwrap_or_default());
    } else {
        for p in &rep.problems {
            let level = match p.level {
                Level::Error => "error",
                Level::Warning => "warning",
                Level::Blocked => "blocked",
            };
            let at = p.line.map(|l| format!(":{l}")).unwrap_or_default();
            println!("{}/{}{at}: {level}[{}]: {}", dir.display(), p.file, p.code, p.message);
            if let Some(f) = &p.fix {
                println!("    fix: {f}");
            }
        }
        for s in &rep.scenarios {
            println!(
                "scenario {} ({}): {} passed, {} failed, {} blocked",
                s.id, s.file, s.passed, s.failed, s.blocked
            );
        }
        println!(
            "{}: {} errors, {} warnings, {} blocked, checked against {} operations",
            match rep.verdict {
                Verdict::Pass => "pass",
                Verdict::Incomplete => "incomplete (no errors; some checks need modules this engine lacks)",
                Verdict::Fail => "fail",
            },
            rep.errors,
            rep.warnings,
            rep.blocked,
            rep.engine_ops
        );
    }
    match rep.verdict {
        Verdict::Pass => 0,
        Verdict::Incomplete if !strict => 0,
        _ => 1,
    }
}
