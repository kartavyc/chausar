//! The business model: object types as data, objects and links, one query engine, money documents,
//! privacy, insights and briefings. Read `types`, then `objects`, then `query`.

pub mod actions;
pub mod briefing_send;
pub mod briefing_text;
pub mod briefings;
mod crm;
pub mod csvio;
mod customer_brief;
pub mod detectors;
pub mod detectors_work;
pub mod goal;
pub mod initiative;
pub mod insights;
pub mod intake;
pub mod merge;
pub mod money;
pub mod objects;
pub mod ops_data;
pub mod ops_insights;
pub mod ops_money;
pub mod ops_objects;
pub mod privacy;
pub mod projection;
pub mod query;
pub mod says;
mod table_links;
pub mod types;
pub mod util;
pub mod watch;
pub mod whose;
pub mod writers;
pub mod yes;

use chausar_kernel::{Migration, Module, Setup};

pub const MIGRATIONS: &[Migration] = &[
    Migration { module: "business", version: 1, sql: include_str!("schema.sql") },
    Migration { module: "business", version: 2, sql: include_str!("schema_v2.sql") },
    Migration { module: "business", version: 3, sql: include_str!("schema_v3.sql") },
    Migration { module: "business", version: 4, sql: include_str!("schema_v4.sql") },
    Migration { module: "business", version: 5, sql: include_str!("schema_v5.sql") },
    Migration { module: "business", version: 6, sql: include_str!("schema_v6.sql") },
    Migration { module: "business", version: 7, sql: include_str!("schema_v7.sql") },
    Migration { module: "business", version: 8, sql: include_str!("schema_v8.sql") },
    Migration { module: "business", version: 9, sql: include_str!("schema_v9.sql") },
];

/// The business module. Add it to the engine assembly.
pub struct Business;

#[async_trait::async_trait]
impl Module for Business {
    /// Buttons on records run only when a person presses them. What reaches outside by itself is
    /// the daily look at each watched subject; unless the owner keeps it, it is paused.
    fn waking(
        &self,
        c: &chausar_kernel::rusqlite::Connection,
        ws: &str,
    ) -> chausar_kernel::Result<Option<Vec<chausar_kernel::hold::Waking>>> {
        watch::waking(c, ws).map(Some)
    }
    fn wake(
        &self,
        tx: &chausar_kernel::Tx,
        ws: &str,
        keep: &chausar_kernel::hold::Keep,
    ) -> chausar_kernel::Result<()> {
        insights::recover(tx, Some(ws))?;
        watch::wake(tx, ws, keep)
    }
    fn name(&self) -> &'static str {
        "business"
    }
    /// A record a call names, as a yes about it is tied to it: every field, an invoice's lines one by
    /// one, without what changes by itself (`yes::stamp`).
    fn stamp(
        &self,
        c: &chausar_kernel::rusqlite::Connection,
        ws: &str,
        id: &str,
    ) -> chausar_kernel::Result<Option<chausar_kernel::shown::Stamp>> {
        yes::stamp(c, ws, id)
    }
    fn migrations(&self) -> Vec<Migration> {
        MIGRATIONS.to_vec()
    }
    fn register(&self, s: &mut Setup) {
        s.machine::<money::machines::InvoiceMachine>();
        s.machine::<money::machines::OfferMachine>();
        s.machine::<money::machines::OrderMachine>();
        s.machine::<money::machines::PaymentMachine>();
        s.machine::<money::machines::RecurringMachine>();
        s.machine::<money::machines::BankLineMachine>();
        s.machine::<intake::store::LayoutMachine>();
        s.machine::<intake::store::ImportMachine>();
        ops_objects::register(s);
        table_links::register(s);
        ops_money::register(s);
        ops_insights::register(s);
        crm::register(s);
        customer_brief::register(s);
        briefing_send::register(s);
        initiative::register(s);
        watch::register(s);
        ops_data::register(s);
        intake::ops::register(s);
    }
    async fn start(&self, k: &chausar_kernel::Kernel) -> chausar_kernel::Result<()> {
        // Expression indexes for every built-in field that is filtered or grouped on.
        k.db().write(|tx| {
            for t in types::builtins() {
                types::ensure_indexes(tx, &t)?;
            }
            // Records from before the engine remembered whose they are belong to whom they belong now.
            whose::note_existing(tx)?;
            insights::recover(tx, None)?;
            Ok(())
        })?;
        ops_insights::schedule_all(k)?;
        briefing_send::schedule_all(k)?;
        watch::schedule_all(k)
    }
    fn forget(
        &self,
        tx: &chausar_kernel::Tx,
        f: &chausar_kernel::Forget,
    ) -> chausar_kernel::Result<Option<Vec<chausar_kernel::Kept>>> {
        privacy::forget(tx, f).map(Some)
    }
    fn held(
        &self,
        c: &chausar_kernel::forget::ReadOnly<'_>,
        f: &chausar_kernel::Forget,
    ) -> chausar_kernel::Result<Option<chausar_kernel::forget::Held>> {
        privacy::held(c, f).map(Some)
    }
    fn also_known(
        &self,
        c: &rusqlite::Connection,
        f: &chausar_kernel::Forget,
    ) -> chausar_kernel::Result<chausar_kernel::Known> {
        privacy::also_known(c, f)
    }
}
