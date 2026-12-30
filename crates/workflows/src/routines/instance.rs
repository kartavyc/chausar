//! A server ZIP supplies no local identifiers, execution state or authority.
use super::{RoutineAction, RoutineBody, RoutineSave, save};
use crate::{
    hands::{Hand, Part},
    schedule::Schedule,
};
use chausar_kernel::{Autonomy, Result, Tx};
use chausar_server::transfer::instance::{InstanceRoutines, InstanceSchedule, PortableRoutine};

pub(super) const TRANSFER: InstanceRoutines =
    InstanceRoutines { valid: |s, now| schedule(s).check(&s.timezone, now).is_ok(), add_paused };

fn schedule(s: &InstanceSchedule) -> Schedule {
    Schedule {
        cron: s.cron.clone(),
        crons: s.crons.clone(),
        every: s.every.clone(),
        timezone: Some(s.timezone.clone()),
        at: None,
    }
}

fn add_paused(tx: &Tx, ws: &str, agent: &str, r: &PortableRoutine) -> Result<()> {
    let schedule = schedule(&r.schedule);
    schedule.check(&r.schedule.timezone, tx.now)?;
    let input = RoutineSave {
        id: None,
        expected: None,
        only_if_new: false,
        title: r.title.clone(),
        paused: true,
        origin: Some("import".into()),
        body: RoutineBody {
            schedule,
            quiet: r.quiet,
            action: RoutineAction::Agent {
                prompt: r.prompt.clone(),
                agent_id: Some(agent.into()),
                conversation_id: None,
                choice: None,
            },
            check: None,
            telegram_reply: None,
            ends_at: None,
            catch_up: Default::default(),
            limit_policy: Default::default(),
        },
    };
    save(tx, ws, input, &vec![Hand::new("import", Part::Wrote, Autonomy::Suggest)])?;
    Ok(())
}
