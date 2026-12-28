//! Copy only the owner’s repeating prompts. Existing routine bindings, prior
//! approvals, triggers, runs and waiting work always stay with the source.
use super::{RoutineAction, RoutineSave, RoutineState, get, save};
use chausar_kernel::{Error, Result, Tx, base, kernel::CheckInCopy};
use std::collections::HashSet;

pub(super) fn paused(tx: &Tx, copy: CheckInCopy<'_>) -> Result<()> {
    let changed = || Error::conflict("A check-in changed or cannot be copied. Review the check-ins again.");
    let ws = copy.workspace;
    let zone = base::workspace(tx, ws)?.timezone;
    let mut seen = HashSet::new();
    for (id, expected) in copy.selected {
        let r = get(tx, ws, id)?;
        r.check_revision(Some(expected))?;
        if !matches!(r.state, RoutineState::Paused | RoutineState::Active | RoutineState::Failing)
            || r.origin.as_deref() != Some("owner")
            || !r.hands.is_empty()
            || r.body.check.is_some()
            || r.body.schedule.at.is_some()
        {
            return Err(changed());
        }
        let mut body = r.body;
        body.telegram_reply = None;
        let RoutineAction::Agent { prompt, agent_id, conversation_id: None, .. } = &mut body.action else {
            return Err(changed());
        };
        if prompt.trim().is_empty() || !agent_id.as_ref().map_or(copy.lead, |id| id == copy.source) {
            return Err(changed());
        }
        body.schedule.check(&zone, tx.now)?;
        *agent_id = Some(copy.target.to_owned());
        // This is a brand new agent. Only other selected rows could collide.
        if !seen.insert(body.hash()?) {
            return Err(Error::conflict("Two check-ins do the same work at the same time. Choose one."));
        }
        let input = RoutineSave {
            id: None,
            expected: None,
            title: format!("{} · {}", copy.name, r.title),
            paused: true,
            only_if_new: false,
            origin: None,
            body,
        };
        save(tx, ws, input, &r.hands)?;
    }
    Ok(())
}
