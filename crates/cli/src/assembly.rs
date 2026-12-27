//! The list of modules lives in `crates/engine`, so the tests and the desktop app run the same one.
//! Add yours there.

pub use chausar_engine::{modules, routes};

#[cfg(debug_assertions)]
pub fn review_stand_in(modules: &mut [Box<dyn chausar_kernel::Module>]) -> anyhow::Result<()> {
    use anyhow::Context;
    use chausar_kernel::Secret;
    use chausar_providers::{
        manage::{ProviderKind, Providers},
        models::{Api, Kind},
    };
    use std::sync::Arc;

    let Ok(port) = std::env::var("CHAUSAR_E2E_REVIEW_STAND_IN_PORT") else { return Ok(()) };
    let port: u16 = port.parse()?;
    anyhow::ensure!(port != 0, "The review stand-in needs a bound loopback port");
    let id = "review-fixture";
    let name = "Review fixture";
    // The Playwright fixture speaks the official wire protocol on loopback with a synthetic key.
    let api = Api::new(
        id,
        name,
        Kind::OpenAi,
        &format!("http://127.0.0.1:{port}/v1"),
        Arc::new(|| Ok(Some(Secret::new("good-test-key")))),
    )?
    .as_official();
    let providers =
        modules.iter_mut().find(|module| module.name() == "providers").context("No providers module")?;
    *providers = Box::new(Providers::only(vec![(id, name, ProviderKind::Api, Arc::new(api))]));
    Ok(())
}
