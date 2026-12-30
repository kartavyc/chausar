//! Connect: the outside world. Connectors and their sign-in, MCP servers, the inbox for every
//! channel, and calendars.
//!
//! Read `manifest` (what a connector promises), `connector` (the adapter contract), `signin`
//! (connecting), `tools` (how connected services become `<connector>.<verb>` tools), then
//! `inbox` and `calendar`.

pub mod adapters;
mod addresses;
pub mod allowance;
pub mod attach;
pub mod belongs;
pub mod calendar;
pub mod connection;
pub mod connector;
mod directory;
mod forget;
mod held;
pub mod http;
pub mod hub;
pub mod inbox;
mod inventory;
mod mail_autoconfig;
pub mod manifest;
pub mod mcp;
pub mod mcp_import;
pub mod mcp_launch;
pub mod mcp_oauth;
pub mod mcp_place;
mod meetings;
pub mod need;
pub mod oauth;
mod phone;
pub mod poll;
mod removal;
pub mod signin;
pub mod tools;
pub mod waking;
pub mod who;
pub mod wire;
pub mod wording;

use chausar_kernel::{Kernel, Migration, Module, Result, Setup};
use std::sync::Arc;

pub use connector::{Conn, Connector, Identity, Inbound};
pub use hub::Hub;

/// A hash of exactly what would leave (`Facts.content`): after a yes, a call runs only if it is
/// still the same. Never include times or counters.
pub(crate) fn content_hash(v: &serde_json::Value) -> String {
    use sha2::Digest;
    hex::encode(sha2::Sha256::digest(v.to_string().as_bytes()))
}

pub const MIGRATIONS: &[Migration] = &[
    Migration { module: "phone", version: 1, sql: include_str!("phone/line.sql") },
    Migration { module: "connect", version: 1, sql: include_str!("sql/001_connections.sql") },
    Migration { module: "connect", version: 2, sql: include_str!("sql/002_inbox.sql") },
    Migration { module: "connect", version: 3, sql: include_str!("sql/003_calendar.sql") },
    Migration { module: "connect", version: 4, sql: include_str!("sql/004_thread_accounts.sql") },
    Migration { module: "connect", version: 5, sql: include_str!("sql/005_followup_actor.sql") },
    Migration { module: "connect", version: 6, sql: include_str!("sql/006_followup_approval.sql") },
    Migration { module: "connect", version: 7, sql: include_str!("sql/007_mcp_oauth.sql") },
    Migration { module: "connect", version: 8, sql: include_str!("sql/008_mcp_switch.sql") },
    Migration { module: "connect", version: 9, sql: include_str!("sql/009_forgotten_again.sql") },
    Migration { module: "connect", version: 10, sql: include_str!("sql/010_belongs.sql") },
    Migration { module: "connect", version: 11, sql: include_str!("sql/011_record_confirmed.sql") },
    Migration { module: "connect", version: 12, sql: include_str!("sql/012_confirmed_move.sql") },
    Migration { module: "connect", version: 13, sql: include_str!("sql/013_mcp_places.sql") },
    Migration { module: "connect", version: 14, sql: include_str!("sql/014_reply_watch.sql") },
    Migration { module: "connect", version: 15, sql: include_str!("sql/015_reply_address.sql") },
    Migration { module: "connect", version: 16, sql: include_str!("sql/016_reply_facts.sql") },
    Migration { module: "connect", version: 17, sql: include_str!("sql/017_reply_library.sql") },
    Migration { module: "connect", version: 18, sql: include_str!("sql/018_booking_checks.sql") },
    Migration { module: "connect", version: 19, sql: include_str!("sql/019_reply_watches.sql") },
    Migration { module: "connect", version: 20, sql: include_str!("sql/020_mcp_selection.sql") },
    Migration { module: "connect", version: 21, sql: include_str!("sql/021_mcp_offers.sql") },
    Migration { module: "connect", version: 22, sql: include_str!("sql/022_meeting_attendance.sql") },
    Migration { module: "connect", version: 23, sql: include_str!("sql/023_mcp_event_epoch.sql") },
    Migration { module: "connect", version: 24, sql: include_str!("sql/024_outlook_folders.sql") },
    Migration { module: "connect", version: 25, sql: include_str!("sql/025_mail_folders.sql") },
    Migration { module: "connect", version: 26, sql: include_str!("sql/026_agent_mail_run.sql") },
    Migration { module: "connect", version: 27, sql: include_str!("sql/027_telegram_groups.sql") },
    Migration { module: "connect", version: 28, sql: include_str!("sql/028_slack_reviews.sql") },
    Migration { module: "connect", version: 29, sql: include_str!("sql/029_mail_filing_rules.sql") },
    Migration { module: "connect", version: 30, sql: include_str!("sql/030_business_notes.sql") },
    Migration { module: "connect", version: 31, sql: include_str!("sql/031_mail_recovery.sql") },
];

pub struct Connect {
    hub: Arc<Hub>,
    /// Where attachments are kept, known once the module starts.
    home: std::sync::OnceLock<std::path::PathBuf>,
}
impl Default for Connect {
    fn default() -> Self {
        Self::with(adapters::all())
    }
}
impl Connect {
    /// A module with a chosen set of connectors (tests add fixtures this way).
    pub fn with(connectors: Vec<Arc<dyn Connector>>) -> Self {
        Connect { hub: Arc::new(Hub::new(connectors)), home: Default::default() }
    }
    pub fn hub(&self) -> Arc<Hub> {
        self.hub.clone()
    }
}

#[async_trait::async_trait]
impl Module for Connect {
    fn name(&self) -> &'static str {
        "connect"
    }
    fn migrations(&self) -> Vec<Migration> {
        // The address memory of `chausar_net` lives with connect.
        MIGRATIONS
            .iter()
            .chain(chausar_net::seen::MIGRATIONS)
            .cloned()
            .chain([calendar::reminders::MIGRATION])
            .collect()
    }
    fn register(&self, s: &mut Setup) {
        s.provide(self.hub.clone());
        let hub = self.hub.clone();
        s.provide(Arc::new(chausar_kernel::kernel::AppSignIn(Box::new(move || {
            let browser = !hub.pending().is_empty();
            browser || hub.mcp.flows().values().any(|flow| !flow.stop.is_cancelled())
        }))));
        s.machine::<connection::ConnectionMachine>();
        s.tools("connect", tools::Tools(self.hub.clone()));
        signin::register(s);
        inventory::register(s);
        mail_autoconfig::register(s);
        allowance::register(s);
        need::register(s);
        mcp::register(s);
        meetings::streaming::register(s);
        meetings::register(s);
        directory::register(s);
        poll::register(s);
        adapters::dev::recovery::register(s);
        adapters::mail::attachment::register(s);
        adapters::mail::folder_management::register(s);
        adapters::mail::filing::register(s);
        inbox::register(s);
        phone::register(s);
        calendar::register(s);
        s.provide(Arc::new(chausar_kernel::base::WorkspaceOffers(mcp::offers::new_workspace)));
        s.subscribe("connect.belongs", &["objects"], belongs::Watch);
    }
    fn also_known(
        &self,
        c: &chausar_kernel::rusqlite::Connection,
        f: &chausar_kernel::Forget,
    ) -> Result<chausar_kernel::forget::Known> {
        forget::also_known(c, f)
    }
    fn forget(
        &self,
        tx: &chausar_kernel::Tx,
        f: &chausar_kernel::Forget,
    ) -> Result<Option<Vec<chausar_kernel::Kept>>> {
        forget::forget(tx, f, self.home.get().map(|p| p.as_path())).map(Some)
    }
    fn held(
        &self,
        c: &chausar_kernel::forget::ReadOnly<'_>,
        f: &chausar_kernel::Forget,
    ) -> Result<Option<chausar_kernel::forget::Held>> {
        held::held(c, f).map(Some)
    }
    fn waking(
        &self,
        c: &chausar_kernel::rusqlite::Connection,
        ws: &str,
    ) -> Result<Option<Vec<chausar_kernel::hold::Waking>>> {
        waking::waking(c, ws).map(Some)
    }
    fn wake(&self, tx: &chausar_kernel::Tx, ws: &str, keep: &chausar_kernel::hold::Keep) -> Result<()> {
        for account in connection::list(tx, ws, None)? {
            connection::expire_if_missing(tx, &self.hub, &account)?;
        }
        waking::wake(tx, ws, keep)
    }
    async fn start(&self, k: &Kernel) -> Result<()> {
        let _ = self.home.set(k.home().root().to_path_buf());
        k.db().write(inbox::telegram_revocations)?;
        k.db().write(inbox::slack::revocations)?;
        k.db().write(inbox::discord::revocations)?;
        k.db().write(inbox::completion::recover)?;
        poll::schedule_all(k)?;
        calendar::reminders::schedule_all(k)?;
        meetings::streaming::start(k);
        Ok(())
    }
}
