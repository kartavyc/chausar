//! The checker's list of contract operations says what each one really does. Every entry the
//! engine registers is compared with the registry, so the list cannot drift from the modules.

use chausar_market::check::tools::{CONTRACT, LEFT_OUT, module_of};

#[tokio::test(flavor = "multi_thread")]
async fn the_contract_list_matches_the_registry() {
    let k = chausar_kernel::testkit::kernel(chausar_engine::modules()).await;
    let mut wrong = vec![];
    let mut known = 0;
    for (name, effect) in CONTRACT {
        let Some(op) = k.ops().get(name) else {
            // The check trusts this list for modules it leaves out, so those entries must be real.
            if module_of(name).is_some_and(|m| LEFT_OUT.contains(&m)) {
                wrong.push(format!("{name}: listed, and its module is left out of the check, but the engine has no such operation"));
            }
            continue;
        };
        known += 1;
        if op.spec.effect != *effect {
            wrong.push(format!("{name}: the list says {effect:?}, the engine says {:?}", op.spec.effect));
        }
    }
    k.shutdown().await;
    assert!(known > 50, "only {known} entries are registered; is the engine assembled?");
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
