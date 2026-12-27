use super::{FAILED, registry::Registry};
use std::fs::File;
use std::io;

/// Claim before the OS call so a restarted window can never repeat an uncertain notice.
pub(super) fn claim_notice(registry: &Registry, run: &str) -> Result<bool, &'static str> {
    let valid = run.strip_prefix("run_").is_some_and(|id| {
        id.len() == 32 && id.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
    });
    if !valid {
        return Err(FAILED);
    }
    let folder = registry.0.join("answer-notices");
    std::fs::create_dir_all(&folder).map_err(|_| FAILED)?;
    let file = match File::create_new(folder.join(run)) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Ok(false),
        Err(_) => return Err(FAILED),
    };
    file.sync_all().map_err(|_| FAILED)?;
    #[cfg(unix)]
    {
        File::open(&folder).and_then(|directory| directory.sync_all()).map_err(|_| FAILED)?;
        File::open(&registry.0).and_then(|directory| directory.sync_all()).map_err(|_| FAILED)?;
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_window_or_process_cannot_claim_the_same_notice() {
        let root = std::env::temp_dir().join(format!("chausar-desktop-notice-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let registry = Registry(root.clone());
        let run = "run_00000000000000000000000000000001";
        let results = std::thread::scope(|scope| {
            let first = scope.spawn(|| claim_notice(&registry, run).unwrap());
            let second = scope.spawn(|| claim_notice(&registry, run).unwrap());
            (first.join().unwrap(), second.join().unwrap())
        });
        assert_ne!(results.0, results.1);
        let reopened = Registry(root.clone());
        assert!(!claim_notice(&reopened, run).unwrap());
        assert!(claim_notice(&reopened, "run_00000000000000000000000000000002").unwrap());
        assert!(claim_notice(&reopened, "../../other").is_err());
        std::fs::remove_dir_all(root).unwrap();
    }
}
