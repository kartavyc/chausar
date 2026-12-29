//! Outreach: whether a person may be contacted, and messages in steps that stop when they should.
//!
//! Start with `preflight`: one function decides for every message Chausar sends. `consent` and
//! `suppression` are what it reads first. `sequence` sends approved messages one at a time;
//! `reply` notices what comes back. Nothing here knows about any particular business.

pub mod calendar;
pub mod condition;
pub mod consent;
pub mod dispatch;
pub mod erase;
pub mod forget;
pub mod limits;
pub mod ops;
pub mod outside;
pub mod preflight;
pub mod project;
pub mod reply;
pub mod rules;
pub mod sequence;
pub mod settings;
pub mod shows;
pub mod suppression;
pub mod unplaced;
pub mod waking;
pub mod wording;

/// How addresses are read and compared. One way for all of Chausar.
pub use chausar_kernel::address;

use chausar_kernel::forget::Known;
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{
    Actor, Code, Ctx, Error, Forget, Kept, Kernel, Migration, Module, Result, Role, Setup, Tx,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A record something is about: a customer, an invoice, an application.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "OutreachAbout")]
pub struct About {
    #[serde(rename = "type")]
    pub kind: String,
    pub id: String,
}

/// The existing record that gives a message its basis.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "OutreachBasis")]
pub struct Basis {
    #[serde(flatten)]
    pub record: About,
    /// An exact version of work the message depends on, checked by the module that owns it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires: Option<RecordVersion>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "OutreachRecordVersion")]
pub struct RecordVersion {
    #[serde(flatten)]
    pub record: About,
    pub version: String,
}

/// The connected account a message goes out from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "SendingAccount")]
pub struct From {
    pub connection_id: String,
}

/// Where a message goes out from, as asked for: exactly one of the two.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "SendingFrom")]
pub struct Sender {
    /// One connected account, by id (`connections.list`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection_id: Option<String>,
    /// Whose account, such as the client `{type: "client", id}`: the one usable account the owner
    /// said belongs to that record and carries the channel. None, or more than one, is refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub whose: Option<About>,
}
impl Sender {
    pub fn account(id: &str) -> Sender {
        Sender { connection_id: Some(id.into()), whose: None }
    }
}

/// Someone who can answer for a decision: the owner, or a person who works alongside them.
pub fn is_person(a: &Actor) -> bool {
    matches!(a, Actor::Owner | Actor::Person { role: Role::Member | Role::Owner, .. })
}
pub fn is_owner(a: &Actor) -> bool {
    matches!(a, Actor::Owner | Actor::Person { role: Role::Owner, .. })
}
/// Refuses agents, workflows and Chausar itself, whatever a policy or an earlier permission says.
pub fn person_only(c: &Ctx, what: &str) -> Result<()> {
    if is_person(&c.actor) {
        return Ok(());
    }
    Err(Error::new(Code::Denied, format!("Only a person can {what}."))
        .recovery("Ask the owner to do it on the outreach screen."))
}
pub fn owner_only(c: &Ctx, what: &str) -> Result<()> {
    if is_owner(&c.actor) {
        return Ok(());
    }
    Err(Error::new(Code::Denied, format!("Only the owner can {what}."))
        .recovery("Ask the owner to do it on the outreach screen."))
}

pub const MIGRATIONS: &[Migration] = &[
    Migration { module: "outreach", version: 1, sql: include_str!("schema.sql") },
    Migration { module: "outreach", version: 2, sql: include_str!("schema_2.sql") },
    Migration { module: "outreach", version: 3, sql: include_str!("schema_3.sql") },
    Migration { module: "outreach", version: 4, sql: include_str!("schema_4.sql") },
    Migration { module: "outreach", version: 5, sql: include_str!("schema_5.sql") },
    Migration { module: "outreach", version: 6, sql: include_str!("schema_6.sql") },
    Migration { module: "outreach", version: 7, sql: include_str!("schema_7.sql") },
    Migration { module: "outreach", version: 8, sql: include_str!("schema_8.sql") },
    Migration { module: "outreach", version: 9, sql: include_str!("schema_9.sql") },
    Migration { module: "outreach", version: 10, sql: include_str!("schema_10.sql") },
];

/// The outreach module. Add it to the engine assembly.
pub struct Outreach;

#[async_trait::async_trait]
impl Module for Outreach {
    fn name(&self) -> &'static str {
        "outreach"
    }
    fn migrations(&self) -> Vec<Migration> {
        MIGRATIONS.to_vec()
    }
    fn register(&self, s: &mut Setup) {
        s.machine::<sequence::SequenceMachine>();
        s.machine::<sequence::StepMachine>();
        s.machine::<limits::BreakerMachine>();
        s.provide(std::sync::Arc::new(chausar_connect::inbox::SendGuard(dispatch::last_look)));
        s.job(sequence::plan::SEND_JOB, sequence::run::Sender);
        s.job(sequence::reconcile::JOB, sequence::reconcile::Check);
        consent::register(s);
        suppression::register(s);
        reply::register(s);
        project::register(s);
        ops::register(s);
    }
    fn also_known(&self, c: &Connection, f: &Forget) -> Result<Known> {
        forget::also_known(c, f)
    }
    fn waking(&self, c: &Connection, ws: &str) -> Result<Option<Vec<chausar_kernel::hold::Waking>>> {
        waking::waking(c, ws).map(Some)
    }
    fn wake(&self, tx: &Tx, ws: &str, keep: &chausar_kernel::hold::Keep) -> Result<()> {
        waking::wake(tx, ws, keep)
    }
    fn forget(&self, tx: &Tx, f: &Forget) -> Result<Option<Vec<Kept>>> {
        forget::forget(tx, f).map(Some)
    }
    async fn start(&self, k: &Kernel) -> Result<()> {
        let lost = k.db().write(sequence::run::recover)?;
        if lost > 0 {
            tracing::warn!(
                lost,
                "messages were on their way when Chausar stopped; a person has to say what happened"
            );
        }
        Ok(())
    }
}
