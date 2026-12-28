//! Packages, the marketplace and playbooks. A playbook is an executable service business written
//! as a folder of readable files (`format`); `check` proves it runs against a real engine; the
//! install module turns it into types, agents, workflows, routines, dashboards and permissions
//! through their owners' operations. Read `docs/guides/playbooks.md` first.

pub mod catalog;
pub mod check;
pub mod cli;
pub mod engine;
pub mod expr;
pub mod format;
pub mod install;
pub mod lint;
pub mod live;
pub mod load;
pub mod merge;
pub mod metrics;
pub mod ops;
pub mod report;
pub mod runtime;
pub mod show;
pub mod since;
pub mod store;
pub mod template;
pub mod whose;

mod candidate_review;
mod departure;
mod desk_mail;
mod employer_email;
mod final_notice;
mod forget_client;
mod job_search_fee;
mod legacy_erasure;

use chausar_kernel::{Kernel, Module, Setup};
use std::sync::Arc;

/// Builds the engine's full module list, so the validator can load a playbook into a throwaway
/// engine with every module, exactly as installed.
pub type Modules = Arc<dyn Fn() -> Vec<Box<dyn Module>> + Send + Sync>;

pub struct Market {
    modules: Modules,
}
impl Market {
    /// `modules` is the assembly's own list; it is called lazily, only when checking.
    pub fn new(modules: impl Fn() -> Vec<Box<dyn Module>> + Send + Sync + 'static) -> Self {
        Market { modules: Arc::new(modules) }
    }
}

#[async_trait::async_trait]
impl Module for Market {
    /// What a package installed (agents, workflows, routines) is listed by the module that runs it.
    fn waking(
        &self,
        _: &chausar_kernel::rusqlite::Connection,
        _: &str,
    ) -> chausar_kernel::Result<Option<Vec<chausar_kernel::hold::Waking>>> {
        Ok(Some(vec![]))
    }
    fn name(&self) -> &'static str {
        "market"
    }
    fn migrations(&self) -> Vec<chausar_kernel::Migration> {
        [store::migrations(), catalog::migrations()].concat()
    }
    fn withheld(
        &self,
        c: &chausar_kernel::rusqlite::Connection,
        ws: &str,
        message: &chausar_kernel::Releasing<'_>,
    ) -> chausar_kernel::Result<Option<chausar_kernel::Withheld>> {
        desk_mail::withheld(c, ws, message)
    }
    fn register(&self, s: &mut Setup) {
        s.record_stage(employer_email::check_stage);
        candidate_review::register(s);
        departure::register(s);
        ops::register(s, self.modules.clone());
        live::register(s);
        forget_client::register(s);
        job_search_fee::register(s);
        legacy_erasure::register(s);
        whose::register(s);
        install::run::register(s);
        install::update::register(s);
        let parsed = std::sync::Arc::new(engine::Parsed::default());
        engine::rollup::register(s, parsed.clone());
        engine::clock::register(s, parsed.clone());
        engine::billing::register(s, parsed);
        engine::form::register(s);
        catalog::register(s);
    }
}

/// The real connector catalogue, from the connect module started on its own. The checking
/// engine sends through sandbox mailboxes instead of connect, so it asks here.
async fn catalogue(modules: &Modules) -> Option<serde_json::Value> {
    let connect: Vec<Box<dyn Module>> = modules().into_iter().filter(|m| m.name() == "connect").collect();
    if connect.is_empty() {
        return None;
    }
    let home = chausar_kernel::testkit::temp_home();
    let root = home.root().to_path_buf();
    let k = chausar_kernel::testkit::open(home, chausar_kernel::Clock::System, connect);
    let v = match k.start().await {
        Ok(_) => chausar_kernel::testkit::owner(&k).call("connectors.list", serde_json::json!({})).await.ok(),
        Err(_) => None,
    };
    k.shutdown().await;
    let _ = std::fs::remove_dir_all(root);
    v
}

/// A started engine on a temporary home with every module, for checking. Remove the home after.
pub async fn scratch_engine(modules: &Modules) -> (Kernel, std::path::PathBuf) {
    let home = chausar_kernel::testkit::temp_home();
    let root = home.root().to_path_buf();
    // A manual clock at 10:00 UTC on the scenarios' default day, so runs on "the next day" can
    // be checked without waiting.
    let start = crate::show::day(crate::format::DEFAULT_TODAY).unwrap_or(0) * 86_400_000 + 36_000_000;
    // Only the modules a check needs. Files only inside this home and without terminals; no
    // browser, computer, web, content, providers or connectors: mailboxes are stand-in senders,
    // invoices are printed by a stand-in printer and AI answers are the scenario's own scripted
    // replies, so nothing a scenario does can leave the process, even by mistake.
    let mut ms: Vec<Box<dyn Module>> = Vec::new();
    for m in modules() {
        if m.name() == "files" {
            ms.push(Box::new(check::standins::Files(m)));
        } else if m.name() == "careers" {
            ms.push(Box::new(check::standins::Careers(m)));
        } else if m.name() == "content" {
            ms.push(Box::new(check::standins::Library(m)));
        } else if check::standins::MODULES.contains(&m.name()) {
            ms.push(m);
        }
    }
    ms.push(Box::new(check::senders::Senders::with_catalogue(catalogue(modules).await)));
    ms.push(Box::new(check::standins::Printer));
    ms.extend(check::standins::model());
    let k = chausar_kernel::testkit::open(home, chausar_kernel::Clock::manual(start), ms);
    let _ = k.start().await;
    (k, root)
}
