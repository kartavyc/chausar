//! Chausar's own browser: a managed Chrome or Chromium with its own profiles, driven over the
//! DevTools protocol. Agents see pages as snapshots with refs and act by ref; anything that would
//! send, publish or pay goes through policy as its own operation; sign-ins and checks for people go
//! to the owner, who takes over in the live view and hands the tab back.

pub mod agreement;
mod batch;
pub mod cdp;
mod chat;
mod checkout;
pub mod chrome;
mod chrome_panel;
pub mod classify;
mod defaults;
mod elements;
pub mod empty;
mod foreground;
pub mod forget;
pub mod gate;
mod handoff;
pub mod held;
pub mod hub;
mod language;
mod location;
mod memory;
pub mod model;
mod navigation;
mod network;
pub mod ops;
pub mod page;
mod pictures;
mod private;
pub mod profiles;
mod reader;
pub mod reading;
pub mod recordings;
mod repeat;
pub mod saved_signins;
mod site_reset;
pub mod sites;
mod snapshot_delta;
mod supervised;
pub mod top;

use chausar_kernel::{Kernel, Migration, Module, Result, Setup};
use std::sync::Arc;

#[derive(Default)]
pub struct BrowserModule;

#[async_trait::async_trait]
impl Module for BrowserModule {
    /// Nothing here starts by itself; browser profiles stay with each computer.
    fn waking(
        &self,
        _: &chausar_kernel::rusqlite::Connection,
        _: &str,
    ) -> chausar_kernel::Result<Option<Vec<chausar_kernel::hold::Waking>>> {
        Ok(Some(vec![]))
    }
    fn name(&self) -> &'static str {
        "browser"
    }
    fn migrations(&self) -> Vec<Migration> {
        vec![
            Migration { module: "browser", version: 1, sql: include_str!("schema.sql") },
            Migration { module: "browser", version: 2, sql: include_str!("schema_2.sql") },
            Migration { module: "browser", version: 3, sql: include_str!("schema_3.sql") },
            Migration { module: "browser", version: 4, sql: include_str!("schema_4.sql") },
            Migration { module: "browser", version: 5, sql: include_str!("schema_5.sql") },
            Migration { module: "browser", version: 6, sql: include_str!("schema_6.sql") },
            Migration { module: "browser", version: 7, sql: include_str!("schema_7.sql") },
            Migration { module: "browser", version: 8, sql: include_str!("schema_8.sql") },
            Migration { module: "browser", version: 9, sql: include_str!("schema_9.sql") },
            Migration { module: "browser", version: 10, sql: include_str!("schema_10.sql") },
        ]
    }
    fn forget(
        &self,
        tx: &chausar_kernel::Tx,
        f: &chausar_kernel::Forget,
    ) -> Result<Option<Vec<chausar_kernel::Kept>>> {
        forget::forget(tx, f).map(Some)
    }
    fn register(&self, s: &mut Setup) {
        s.machine::<model::HandoffMachine>();
        s.machine::<model::DownloadMachine>();
        s.provide(Arc::new(hub::Hub::default()));
        s.provide(Arc::new(chausar_kernel::kernel::ShareBrowserTab(chat::share)));
        ops::register(s);
        handoff::register(s);
        hub::recent::register(s);
        foreground::register(s);
        location::register(s);
        defaults::register(s);
        elements::register(s);
        batch::register(s);
        pictures::register(s);
        private::register(s);
        reader::register(s);
        saved_signins::register(s);
        site_reset::register(s);
        network::register(s);
        chrome_panel::register(s);
        supervised::register(s);
    }
    async fn start(&self, k: &Kernel) -> Result<()> {
        // Nothing starts until a tab is used; open tabs come back then.
        k.db().write(|tx| {
            tx.execute(
                "UPDATE browser_downloads SET state='failed', updated_at=? WHERE state='saving'",
                [tx.now],
            )?;
            Ok(())
        })?;
        private::start(k)?;
        supervised::start(k)?;
        hub::start_sweeper(k.clone());
        Ok(())
    }
}
