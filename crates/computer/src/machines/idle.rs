//! Deadlines for a single running generation of a metered computer.

const MINUTE: i64 = 60_000;

#[derive(Clone, Copy)]
pub(super) struct IdlePolicy {
    /// The inactivity window and maximum delay between checks while a hold applies.
    pub(super) idle_ms: i64,
    /// None disables the passive cap.
    pub(super) passive_limit_ms: Option<i64>,
    /// None disables the background cap.
    pub(super) background_limit_ms: Option<i64>,
}

impl Default for IdlePolicy {
    fn default() -> Self {
        Self {
            idle_ms: 10 * MINUTE,
            passive_limit_ms: Some(120 * MINUTE),
            background_limit_ms: Some(120 * MINUTE),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum BackgroundWork {
    Idle,
    Active,
    Unknown,
}

pub(super) struct IdleSnapshot {
    /// True only for a managed backend known to bill while running.
    pub(super) metered: bool,
    /// Set only while running. Stamped once when this generation enters running.
    pub(super) running_since: Option<i64>,
    /// Actual foreground input or work launched in the foreground.
    pub(super) last_foreground_at: Option<i64>,
    pub(super) awake_until: Option<i64>,
    pub(super) active_control_until: Option<i64>,
    pub(super) passive_view_until: Option<i64>,
    /// True only for confirmed execution, including a coding agent.
    pub(super) executing: bool,
    pub(super) background: BackgroundWork,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StopReason {
    Idle,
    PassiveLimit,
    BackgroundLimit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Decision {
    Ignore,
    RecheckAt(i64),
    Stop(StopReason),
}

/// Use the engine's Unix-millisecond clock and activity from the same scoped generation.
/// A stop decision is advisory until the worker rechecks it while claiming the transition.
pub(super) fn evaluate(now: i64, policy: IdlePolicy, snapshot: &IdleSnapshot) -> Decision {
    let Some(running_since) = snapshot.running_since.filter(|_| snapshot.metered) else {
        return Decision::Ignore;
    };
    let idle_ms = policy.idle_ms.max(1);
    let next_check = now.saturating_add(idle_ms);
    if snapshot.executing {
        return Decision::RecheckAt(next_check);
    }
    if let Some(until) = snapshot.awake_until.filter(|until| *until > now) {
        return Decision::RecheckAt(until.min(next_check));
    }

    // Ignore input from a previous running generation.
    let last_foreground = snapshot.last_foreground_at.filter(|at| *at >= running_since);
    let foreground_or_start = last_foreground.unwrap_or(running_since);
    let idle_at = foreground_or_start.saturating_add(idle_ms);
    if let (Some(_), Some(lease_end)) = (last_foreground, snapshot.active_control_until) {
        let until = lease_end.min(idle_at);
        if until > now {
            return Decision::RecheckAt(until);
        }
    }

    // An unavailable probe gives background work grace, but cannot renew that grace.
    if snapshot.background != BackgroundWork::Idle {
        let background_end =
            policy.background_limit_ms.map(|limit| foreground_or_start.saturating_add(limit));
        if background_end.is_none_or(|end| end > now) {
            return Decision::RecheckAt(background_end.map_or(next_check, |end| end.min(next_check)));
        }
    }

    let passive_end = policy.passive_limit_ms.map(|limit| running_since.saturating_add(limit));
    if passive_end.is_some_and(|end| end <= now) {
        return Decision::Stop(StopReason::PassiveLimit);
    }
    // Views can postpone ordinary idle sleep while the session is live. A view update must
    // never be recorded as foreground activity or change the running generation's start.
    let idle_at = idle_at.max(snapshot.passive_view_until.unwrap_or(idle_at));
    let until = passive_end.map_or(idle_at, |end| end.min(idle_at));
    if until > now {
        return Decision::RecheckAt(until.min(next_check));
    }
    let reason = if snapshot.background == BackgroundWork::Idle {
        StopReason::Idle
    } else {
        StopReason::BackgroundLimit
    };
    Decision::Stop(reason)
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: i64 = 1_800_000_000_000;

    struct TestClock(i64);

    impl TestClock {
        fn advance(&mut self, ms: i64) {
            self.0 += ms;
        }

        fn decide(&self, snapshot: &IdleSnapshot) -> Decision {
            evaluate(self.0, IdlePolicy::default(), snapshot)
        }
    }

    fn running() -> IdleSnapshot {
        IdleSnapshot {
            metered: true,
            running_since: Some(START),
            last_foreground_at: None,
            awake_until: None,
            active_control_until: None,
            passive_view_until: None,
            executing: false,
            background: BackgroundWork::Idle,
        }
    }

    #[test]
    fn only_managed_metered_running_computers_can_be_stopped() {
        let clock = TestClock(START + 120 * MINUTE);
        let mut machine = running();
        machine.metered = false;
        assert_eq!(clock.decide(&machine), Decision::Ignore);
        machine.metered = true;
        machine.running_since = None;
        assert_eq!(clock.decide(&machine), Decision::Ignore);
    }

    #[test]
    fn idle_deadline_follows_foreground_activity() {
        let mut clock = TestClock(START);
        let mut machine = running();
        assert_eq!(clock.decide(&machine), Decision::RecheckAt(START + 10 * MINUTE));
        clock.advance(9 * MINUTE);
        machine.last_foreground_at = Some(clock.0);
        clock.advance(10 * MINUTE - 1);
        assert_eq!(clock.decide(&machine), Decision::RecheckAt(START + 19 * MINUTE));
        clock.advance(1);
        assert_eq!(clock.decide(&machine), Decision::Stop(StopReason::Idle));
    }

    #[test]
    fn passive_view_renewals_never_extend_the_cap() {
        let mut clock = TestClock(START + 9 * MINUTE);
        let mut machine = running();
        for _ in 0..11 {
            machine.passive_view_until = Some(clock.0 + 20 * MINUTE);
            assert_eq!(
                clock.decide(&machine),
                Decision::RecheckAt((clock.0 + 10 * MINUTE).min(START + 120 * MINUTE))
            );
            clock.advance(10 * MINUTE);
        }
        clock.advance(MINUTE - 1);
        assert_eq!(clock.decide(&machine), Decision::RecheckAt(clock.0 + 1));
        clock.advance(1);
        assert_eq!(clock.decide(&machine), Decision::Stop(StopReason::PassiveLimit));
    }

    #[test]
    fn a_disconnected_viewer_no_longer_holds_the_machine() {
        let mut clock = TestClock(START + 19 * MINUTE);
        let mut machine = running();
        machine.passive_view_until = Some(START + 20 * MINUTE);
        assert_eq!(clock.decide(&machine), Decision::RecheckAt(START + 20 * MINUTE));
        clock.advance(MINUTE);
        assert_eq!(clock.decide(&machine), Decision::Stop(StopReason::Idle));
    }

    #[test]
    fn real_execution_outlasts_the_cap_and_finishing_releases_it() {
        let mut machine = running();
        machine.executing = true;
        let mut clock = TestClock(START + 150 * MINUTE);
        assert_eq!(clock.decide(&machine), Decision::RecheckAt(START + 160 * MINUTE));
        clock.advance(MINUTE);
        machine.executing = false;
        assert_eq!(clock.decide(&machine), Decision::Stop(StopReason::PassiveLimit));
    }

    #[test]
    fn explicit_hold_expires_even_with_a_live_viewer() {
        let mut machine = running();
        let mut clock = TestClock(START + 150 * MINUTE);
        machine.awake_until = Some(clock.0 + MINUTE);
        machine.passive_view_until = Some(clock.0 + 10 * MINUTE);
        assert_eq!(clock.decide(&machine), Decision::RecheckAt(clock.0 + MINUTE));
        clock.advance(MINUTE);
        assert_eq!(clock.decide(&machine), Decision::Stop(StopReason::PassiveLimit));
    }

    #[test]
    fn post_cap_control_needs_both_valid_lease_and_recent_input() {
        let mut machine = running();
        let mut clock = TestClock(START + 120 * MINUTE);
        machine.active_control_until = Some(clock.0 + 20 * MINUTE);
        assert_eq!(clock.decide(&machine), Decision::Stop(StopReason::PassiveLimit));
        machine.last_foreground_at = Some(clock.0);
        assert_eq!(clock.decide(&machine), Decision::RecheckAt(clock.0 + 10 * MINUTE));
        clock.advance(10 * MINUTE);
        assert_eq!(clock.decide(&machine), Decision::Stop(StopReason::PassiveLimit));
        machine.last_foreground_at = Some(clock.0);
        machine.active_control_until = Some(clock.0 + MINUTE);
        assert_eq!(clock.decide(&machine), Decision::RecheckAt(clock.0 + MINUTE));
        clock.advance(MINUTE);
        assert_eq!(clock.decide(&machine), Decision::Stop(StopReason::PassiveLimit));
    }

    #[test]
    fn background_work_and_unknown_probes_share_a_bounded_grace_period() {
        let mut machine = running();
        let mut clock = TestClock(START + 150 * MINUTE);
        machine.last_foreground_at = Some(clock.0 - 119 * MINUTE);
        for background in [BackgroundWork::Active, BackgroundWork::Unknown] {
            machine.background = background;
            assert_eq!(clock.decide(&machine), Decision::RecheckAt(clock.0 + MINUTE));
        }
        clock.advance(MINUTE);
        for background in [BackgroundWork::Active, BackgroundWork::Unknown] {
            machine.background = background;
            assert_eq!(clock.decide(&machine), Decision::Stop(StopReason::PassiveLimit));
        }
    }

    #[test]
    fn background_cap_can_end_before_the_passive_cap() {
        let mut machine = running();
        machine.background = BackgroundWork::Unknown;
        let policy = IdlePolicy { background_limit_ms: Some(30 * MINUTE), ..IdlePolicy::default() };
        assert_eq!(
            evaluate(START + 30 * MINUTE, policy, &machine),
            Decision::Stop(StopReason::BackgroundLimit)
        );
    }

    #[test]
    fn disabling_the_passive_cap_keeps_the_idle_cutoff() {
        let mut machine = running();
        let now = START + 150 * MINUTE;
        let policy = IdlePolicy { passive_limit_ms: None, ..IdlePolicy::default() };
        machine.passive_view_until = Some(now + MINUTE);
        assert_eq!(evaluate(now, policy, &machine), Decision::RecheckAt(now + MINUTE));
        assert_eq!(evaluate(now + MINUTE, policy, &machine), Decision::Stop(StopReason::Idle));
    }

    #[test]
    fn disabling_the_background_cap_still_caps_passive_viewers() {
        let mut machine = running();
        let now = START + 150 * MINUTE;
        let policy = IdlePolicy { background_limit_ms: None, ..IdlePolicy::default() };
        machine.background = BackgroundWork::Active;
        assert_eq!(evaluate(now, policy, &machine), Decision::RecheckAt(now + 10 * MINUTE));
        machine.background = BackgroundWork::Idle;
        machine.passive_view_until = Some(now + MINUTE);
        assert_eq!(evaluate(now, policy, &machine), Decision::Stop(StopReason::PassiveLimit));
    }

    #[test]
    fn restart_sets_a_fresh_cap_and_ignores_old_foreground_input() {
        let mut machine = running();
        machine.last_foreground_at = Some(START + 119 * MINUTE);
        let clock = TestClock(START + 120 * MINUTE);
        assert_eq!(clock.decide(&machine), Decision::Stop(StopReason::PassiveLimit));
        machine.running_since = Some(clock.0);
        assert_eq!(clock.decide(&machine), Decision::RecheckAt(clock.0 + 10 * MINUTE));
    }
}
