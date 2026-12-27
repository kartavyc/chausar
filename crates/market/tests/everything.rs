//! The reference playbook installed with every module the engine ships: no errors, nothing
//! blocked, and every scenario passes.

use chausar_market::check::{self, Verdict};
use chausar_market::{Market, Modules, load};
use std::path::PathBuf;
use std::sync::Arc;

fn modules() -> Vec<Box<dyn chausar_kernel::Module>> {
    let mut all: Vec<Box<dyn chausar_kernel::Module>> =
        chausar_engine::modules().into_iter().filter(|m| m.name() != "market").collect();
    all.push(Box::new(Market::new(modules)));
    all
}

#[tokio::test(flavor = "multi_thread")]
async fn the_reference_passes_with_every_module() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../playbooks/overdue-payment-follow-up");
    let files = load::read_dir(&dir).expect("reference playbook");
    let m: Modules = Arc::new(modules);
    let (k, home) = chausar_market::scratch_engine(&m).await;
    let r = check::check(&k, &files, &[]).await;
    k.shutdown().await;
    let _ = std::fs::remove_dir_all(home);
    let shown: Vec<String> = r
        .problems
        .iter()
        .filter(|p| p.level != chausar_market::report::Level::Warning)
        .map(|p| format!("{:?} {} {}:{} {}", p.level, p.code, p.file, p.line.unwrap_or(0), p.message))
        .collect();
    assert_eq!(r.verdict, Verdict::Pass, "{}", shown.join("\n"));
    assert_eq!((r.errors, r.blocked), (0, 0));
}
