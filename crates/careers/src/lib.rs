//! The job-search domain: candidates and what they said, where jobs come from, matching, tailored
//! documents, applications, interviews, reports, and moving a service off Hermes. The service's
//! own agents, wording and dashboards are data that sits on top of these operations.

pub mod access;
pub mod applications;
pub mod approach;
mod approach_consent;
mod approach_mailbox;
mod booking;
mod booking_review;
pub mod candidates;
mod client_consent;
pub mod conflicts;
pub mod contacts;
pub mod cutover;
pub mod db;
pub mod documents;
pub mod due;
pub mod enquiries;
pub mod evidence;
pub mod filter;
pub mod flags;
pub mod forget;
pub mod guard;
mod handoff_email;
pub mod heard;
pub mod import;
pub mod inbound;
pub mod interviews;
pub mod leads;
pub mod lint;
pub mod machines;
pub mod matching;
pub mod messages;
pub mod notices;
pub mod numbers_more;
pub mod old_mail;
pub mod openers;
pub mod opportunities;
pub mod out;
pub mod page;
pub mod payments;
pub mod policy;
pub mod prefs;
pub mod project;
pub mod released;
pub mod report;
mod review_email;
pub mod roles;
mod service_email;
pub mod shadow;
pub mod sources;
pub mod stages;
pub mod strangers;
pub mod templates;
pub mod terms;
pub mod text;
pub mod think;
pub mod time;
pub mod topics;
pub mod waiting;
pub mod waking;
pub mod whose;
pub mod wording;

pub use page::Pages;

use applications::{Bridge, Submitter};
use chausar_kernel::{
    Actor, Ctx, DONE, Empty, JobCtx, JobHandler, Kernel, MINUTE, Migration, Module, NewJob, Op, Outcome,
    Result, Setup,
};
use sources::adapters::Bases;
use sources::fetch::Reader;
use std::sync::Arc;

/// What the module needs from whoever assembles it.
pub struct Config {
    pub reader: Reader,
    pub bases: Bases,
    pub submitters: Vec<Arc<dyn Submitter>>,
    pub bridge: Option<Bridge>,
}
impl Config {
    pub fn of(c: &Ctx) -> Arc<Config> {
        c.k.ext::<Config>().expect("the careers module provides its own settings")
    }
}

pub struct Careers {
    /// Run the clock by itself. Tests turn it off and call `careers.tick`.
    pub timers: bool,
    pub bases: Bases,
    /// Additional adapters supplied by the embedding engine.
    pub submitters: Vec<Arc<dyn Submitter>>,
    pub bridge: Option<Bridge>,
}
impl Default for Careers {
    fn default() -> Self {
        Self { timers: true, bases: Bases::default(), submitters: vec![], bridge: Bridge::configured() }
    }
}

const EVERY: i64 = 10 * MINUTE;

/// Everything that comes due with time, for one workspace.
async fn tick(c: &Ctx) -> Result<()> {
    let ws = c.workspace()?.to_string();
    c.write(|tx| {
        stages::tick(tx, &ws)?;
        notices::tick(tx, &ws)?;
        roles::age_out(tx, &ws)?;
        cutover::copy::remind(tx, &ws)?;
        sources::queue_due(tx, &ws)
    })?;
    let mut retention_error = None;
    for id in c.read(|db| stages::expired(db, &ws, c.k.now()))? {
        if let Err(error) = forget::expire(c, &id) {
            tracing::error!(%id, error = %error.message, "candidate retention erasure failed");
            retention_error.get_or_insert(error);
        }
    }
    // A missing consent record is a gap in the books, not a reason to stop the clock.
    if let Err(e) = messages::reconcile(c).await {
        tracing::warn!(error = %e.message, "consent records could not be checked");
    }
    retention_error.map_or(Ok(()), Err)
}
/// The clock of one workspace. Reading a late clock once is enough to catch up after a restart.
struct Clock;
#[async_trait::async_trait]
impl JobHandler for Clock {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        if let Err(e) = tick(&job).await {
            // One bad record must not stop every reminder for good.
            tracing::error!(error = %e.message, detail = ?e.detail, "the careers clock had a problem");
        }
        Ok(Outcome::Again { at: job.k.now() + EVERY })
    }
}
fn wind(k: &Kernel, ws: Option<&str>) -> Result<()> {
    k.db().write_as("system:careers", |tx| {
        let all = match ws {
            Some(w) => vec![w.to_string()],
            None => db::strings(tx, "SELECT id FROM workspaces", [])?,
        };
        for w in all {
            tx.enqueue(
                NewJob::new(&w, "careers.clock", serde_json::json!({}))
                    .dedupe(format!("careers.clock:{w}"))
                    .attempts(1000),
            )?;
        }
        Ok(())
    })
}
struct NewWorkspace;
#[async_trait::async_trait]
impl chausar_kernel::Subscriber for NewWorkspace {
    async fn on_event(&self, k: &Kernel, e: &chausar_kernel::Event) -> Result<()> {
        if e.kind == "created" { wind(k, Some(&e.entity_id)) } else { Ok(()) }
    }
}

#[async_trait::async_trait]
impl Module for Careers {
    fn name(&self) -> &'static str {
        "careers"
    }
    fn migrations(&self) -> Vec<Migration> {
        vec![
            Migration { module: "careers", version: 1, sql: include_str!("schema.sql") },
            Migration { module: "careers", version: 2, sql: include_str!("schema_2.sql") },
            Migration { module: "careers", version: 3, sql: include_str!("schema_3.sql") },
            Migration { module: "careers", version: 4, sql: include_str!("schema_4.sql") },
            Migration { module: "careers", version: 5, sql: include_str!("schema_5.sql") },
            Migration { module: "careers", version: 6, sql: include_str!("schema_6.sql") },
            Migration { module: "careers", version: 7, sql: include_str!("schema_7.sql") },
        ]
    }
    fn register(&self, s: &mut Setup) {
        s.provide(Arc::new(Config {
            reader: Reader::new(self.bases.local),
            bases: self.bases.clone(),
            submitters: self.submitters.clone(),
            bridge: self.bridge.clone(),
        }));
        machines::register(s);
        s.job("careers.call", db::CallJob);
        s.job("careers.clock", Clock);
        for part in [
            access::register,
            applications::register,
            booking::register,
            approach::register,
            released::register,
            candidates::register,
            conflicts::register,
            contacts::register,
            cutover::register,
            documents::register,
            enquiries::register,
            evidence::register,
            flags::register,
            forget::register,
            guard::register,
            import::register,
            inbound::register,
            interviews::register,
            leads::register,
            matching::register,
            messages::register,
            notices::register,
            numbers_more::register,
            openers::register,
            opportunities::register,
            page::register,
            payments::register,
            policy::register,
            prefs::register,
            project::register,
            report::register,
            review_email::register,
            roles::register,
            shadow::register,
            sources::register,
            strangers::register,
            terms::register,
            whose::register,
            wording::register,
        ] {
            part(s);
        }
        s.ops.add(
            Op::write("careers.tick", "Catch up job-search deadlines now")
                .describe("Runs on its own every few minutes. Use it after the computer was off."),
            |c: Ctx, _: Empty| async move {
                tick(&c.with_actor(Actor::system("careers"))).await?;
                Ok(DONE)
            },
        );
        if self.timers {
            s.subscribe("careers.workspaces", &["workspaces"], NewWorkspace);
        }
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
        forget::forget(tx, f).map(Some)
    }
    fn waking(
        &self,
        c: &chausar_kernel::rusqlite::Connection,
        ws: &str,
    ) -> Result<Option<Vec<chausar_kernel::hold::Waking>>> {
        waking::waking(c, ws).map(Some)
    }
    fn wake(&self, tx: &chausar_kernel::Tx, ws: &str, keep: &chausar_kernel::hold::Keep) -> Result<()> {
        waking::wake(tx, ws, keep)
    }
    fn leave_alone(
        &self,
        c: &chausar_kernel::rusqlite::Connection,
        ws: &str,
        m: &chausar_kernel::Writing,
    ) -> Result<Option<String>> {
        out::leave_alone(c, ws, m)
    }
    fn withheld(
        &self,
        c: &chausar_kernel::rusqlite::Connection,
        ws: &str,
        m: &chausar_kernel::Releasing,
    ) -> Result<Option<chausar_kernel::Withheld>> {
        if let Some(why) = service_email::withheld(c, ws, m)? {
            return Ok(Some(why));
        }
        if let Some(review) = review_email::withheld(c, ws, m)? {
            return Ok(Some(review));
        }
        if let Some(handoff) = handoff_email::withheld(c, ws, m)? {
            return Ok(Some(handoff));
        }
        approach_consent::withheld(c, ws, m)
    }
    async fn start(&self, k: &Kernel) -> Result<()> {
        // Older versions left the original employer interest open after confirmation.
        k.db().write_as("system:careers", |tx| flags::clear_answered_interest(tx, None))?;
        booking_review::recover(k)?;
        applications::recover(k)?;
        payments::recover(k)?;
        if self.timers {
            wind(k, None)?;
        }
        Ok(())
    }
}
