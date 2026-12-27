//! Checks on the whole engine that no single crate can make.

use chausar_kernel::{Effect, testkit};
use std::collections::BTreeMap;

#[tokio::test(flavor = "multi_thread")]
async fn every_module_starts_together_and_again_after_a_restart() {
    let home = testkit::temp_home();
    let root = home.root().to_path_buf();
    for round in ["first start", "restart"] {
        let k = testkit::open(
            chausar_kernel::Home::new(&root),
            chausar_kernel::Clock::System,
            chausar_engine::modules(),
        );
        k.start().await.unwrap_or_else(|e| panic!("{round}: {e:?}"));
        k.shutdown().await;
    }
    std::fs::remove_dir_all(root).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn lifecycles_have_no_dead_ends_or_unreachable_states() {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let problems: Vec<_> =
        k.machines().iter().flat_map(|m| m.audit().into_iter().map(|p| format!("{}: {p}", m.name))).collect();
    assert!(problems.is_empty(), "{problems:#?}");
}

/// Agents pick tools by name and description, and owners read titles in approvals, so both must be
/// present and distinct. An operation called like a removal must not claim to be a harmless read.
#[tokio::test(flavor = "multi_thread")]
async fn operations_are_described_and_honest_about_their_effect() {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let mut problems = vec![];
    let mut titles: BTreeMap<String, String> = BTreeMap::new();
    for op in k.ops().iter() {
        let s = &op.spec;
        if s.title.trim().is_empty() {
            problems.push(format!("{}: no title", s.name));
        }
        if let Some(other) = titles.insert(s.title.to_lowercase(), s.name.clone()) {
            problems.push(format!("{} and {other} share the title \"{}\"", s.name, s.title));
        }
        let verb = s.name.rsplit('.').next().unwrap_or_default();
        let changes = ["delete", "remove", "send", "publish", "create", "save", "revoke", "issue", "void"];
        if changes.iter().any(|v| verb == *v || verb.ends_with(&format!("_{v}"))) && s.effect <= Effect::Fetch
        {
            problems.push(format!("{} changes something but says {:?}", s.name, s.effect));
        }
    }
    assert!(problems.is_empty(), "{problems:#?}");
}
