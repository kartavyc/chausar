//! The one place that knows every feature. The command line, the desktop app's engine, the playbook
//! checker and the integration tests all build the same list, so what is tested is what ships.
//!
//! Adding a module: depend on its crate, add one line to `modules` (and to `routes` if it serves
//! HTTP), then run `cargo test -p chausar-engine`.

use chausar_kernel::Module;
use chausar_server::Routes;

pub fn modules() -> Vec<Box<dyn Module>> {
    vec![
        Box::new(chausar_server::ServerModule::default()),
        Box::new(chausar_billing::Billing),
        Box::new(chausar_providers::manage::Providers::default()),
        Box::new(chausar_agents::Agents),
        Box::new(chausar_business::Business),
        Box::new(chausar_dashboards::Dashboards),
        Box::new(chausar_connect::Connect::default()),
        Box::new(chausar_files::FilesModule::default()),
        Box::new(chausar_browser::BrowserModule),
        Box::new(chausar_computer::ComputerModule),
        Box::new(chausar_content::ContentModule),
        Box::new(chausar_content::voice::VoiceModule),
        Box::new(chausar_content::site::SitesModule),
        Box::new(chausar_outreach::Outreach),
        Box::new(chausar_social::Social),
        Box::new(chausar_careers::Careers::default()),
        Box::new(chausar_workflows::Workflows),
        Box::new(chausar_plans::Plans),
        Box::new(chausar_market::Market::new(modules)),
    ]
}

pub fn routes() -> Vec<Box<dyn Routes>> {
    vec![
        Box::new(chausar_connect::wire::Hooks),
        Box::new(chausar_workflows::Hooks),
        Box::new(chausar_agents::Mcp),
        Box::new(chausar_agents::AppViewer),
        Box::new(chausar_dashboards::Dashboards),
        Box::new(chausar_files::FileRoutes),
        Box::new(chausar_server::market_preview::MarketPreview(
            chausar_market::catalog::community::links::page,
        )),
        Box::new(chausar_careers::Pages),
        Box::new(chausar_content::site::SiteRoutes),
    ]
}
