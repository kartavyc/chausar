use super::{Action::*, Event::*, *};

fn exhaust(book: &mut Recovery, label: &str) {
    for seconds in [1, 5] {
        let Some(Wait(delay, ticket)) = book.handle(label, Terminated, true) else {
            panic!("expected a delayed reload");
        };
        assert_eq!(delay, Duration::from_secs(seconds));
        assert_eq!(book.handle(label, Terminated, true), None);
        assert_eq!(book.handle(label, Focused, true), None);
        assert_eq!(book.handle(label, Timer(ticket), true), Some(Reload));
        assert_eq!(book.handle(label, Timer(ticket), true), None);
        book.navigating(label);
    }
}

#[test]
fn reloads_back_off_then_require_a_fresh_decision_after_every_crash() {
    let mut book = Recovery::default();
    exhaust(&mut book, "main");
    for _ in 0..3 {
        let Some(Ask(id)) = book.handle("main", Terminated, true) else { panic!() };
        assert_eq!(book.handle("main", Terminated, true), None);
        assert_eq!(book.handle("main", Focused, true), None);
        assert_eq!(book.handle("main", Answer(id, true), true), Some(Reload));
        assert_eq!(book.handle("main", Answer(id, true), true), None);
        book.navigating("main");
    }
}

#[test]
fn hidden_or_minimized_windows_wait_and_later_does_not_reopen_the_sheet_on_dismissal() {
    let mut book = Recovery::default();
    exhaust(&mut book, "compact");
    assert_eq!(book.handle("compact", Terminated, false), None);
    assert!(book.waiting_for_focus("compact"));
    assert_eq!(book.handle("compact", Focused, false), None);
    let Some(Ask(id)) = book.handle("compact", Focused, true) else { panic!() };
    assert_eq!(book.handle("compact", Answer(id, false), true), None);
    assert!(!book.waiting_for_focus("compact"));
    assert_eq!(book.handle("compact", Focused, true), None);
    book.blurred("compact");
    assert!(book.waiting_for_focus("compact"));
    assert!(matches!(book.handle("compact", Focused, true), Some(Ask(_))));
    book.navigating("compact");
    assert_eq!(book.handle("compact", Focused, true), None);
}

#[test]
fn a_new_navigation_cancels_pending_work_without_granting_more_retries() {
    let mut book = Recovery::default();
    let Some(Wait(_, old)) = book.handle("main", Terminated, true) else { panic!() };
    book.navigating("main");
    let Some(Wait(delay, current)) = book.handle("main", Terminated, true) else { panic!() };
    assert_eq!(delay, Duration::from_secs(5));
    assert_eq!(book.handle("main", Timer(old), true), None);
    assert_eq!(book.handle("main", Timer(current), true), Some(Reload));
    let Some(Ask(id)) = book.handle("main", Terminated, true) else { panic!() };
    book.navigating("main");
    assert_eq!(book.handle("main", Answer(id, true), true), None);
    assert!(matches!(book.handle("main", Terminated, true), Some(Ask(_))));
}

#[test]
fn timers_and_dialog_answers_never_follow_a_reused_label_or_another_window() {
    let mut book = Recovery::default();
    let Some(Wait(_, old)) = book.handle("compact", Terminated, true) else { panic!() };
    book.closed("compact");
    let Some(Wait(_, new)) = book.handle("compact", Terminated, true) else { panic!() };
    assert_eq!(book.handle("compact", Timer(old), true), None);
    exhaust(&mut book, "main");
    let Some(Ask(id)) = book.handle("main", Terminated, true) else { panic!() };
    assert_eq!(book.handle("compact", Answer(id, true), true), None);
    assert_eq!(book.handle("compact", Timer(new), true), Some(Reload));
    book.closed("main");
    exhaust(&mut book, "main");
    let Some(Ask(next)) = book.handle("main", Terminated, true) else { panic!() };
    assert_eq!(book.handle("main", Answer(id, true), true), None);
    assert_eq!(book.handle("main", Answer(next, true), true), Some(Reload));
}

#[test]
fn quitting_drops_timers_prompts_and_hidden_requests() {
    let mut book = Recovery::default();
    let Some(Wait(_, timer)) = book.handle("compact", Terminated, true) else { panic!() };
    exhaust(&mut book, "main");
    exhaust(&mut book, "main-2");
    let Some(Ask(prompt)) = book.handle("main", Terminated, true) else { panic!() };
    assert_eq!(book.handle("main-2", Terminated, false), None);
    book.stop();
    assert_eq!(book.handle("compact", Timer(timer), true), None);
    assert_eq!(book.handle("main", Answer(prompt, true), true), None);
    assert_eq!(book.handle("main-2", Focused, true), None);
    assert_eq!(book.handle("main-3", Terminated, true), None);
}

#[test]
fn a_rejected_reload_does_not_wait_for_another_termination_signal() {
    let mut book = Recovery::default();
    let Some(Wait(_, id)) = book.handle("main", Terminated, true) else { panic!() };
    assert_eq!(book.handle("main", Timer(id), true), Some(Reload));
    assert_eq!(book.handle("main", ReloadFailed, false), None);
    assert!(matches!(book.handle("main", Focused, true), Some(Ask(_))));
}

#[test]
fn a_failed_reload_after_an_accepted_prompt_needs_a_new_answer() {
    let mut book = Recovery::default();
    exhaust(&mut book, "main");
    let Some(Ask(old)) = book.handle("main", Terminated, true) else { panic!() };
    assert_eq!(book.handle("main", Answer(old, true), true), Some(Reload));
    let Some(Ask(current)) = book.handle("main", ReloadFailed, true) else { panic!() };
    assert_ne!(old, current);
    // The first sheet's answers must neither reload nor dismiss the second.
    assert_eq!(book.handle("main", Answer(old, true), true), None);
    assert_eq!(book.handle("main", Answer(old, false), true), None);
    assert!(!book.waiting_for_focus("main"));
    assert_eq!(book.handle("main", Answer(current, true), true), Some(Reload));
}

#[test]
fn a_late_reload_failure_cannot_replace_a_newer_decision() {
    let mut book = Recovery::default();
    assert_eq!(book.handle("main", ReloadFailed, true), None);
    let Some(Wait(_, timer)) = book.handle("main", Terminated, true) else { panic!() };
    assert_eq!(book.handle("main", ReloadFailed, true), None);
    assert_eq!(book.handle("main", Timer(timer), true), Some(Reload));
    exhaust(&mut book, "compact");
    let Some(Ask(id)) = book.handle("compact", Terminated, true) else { panic!() };
    assert_eq!(book.handle("compact", ReloadFailed, true), None);
    assert_eq!(book.handle("compact", Answer(id, false), true), None);
    // "Later" stands: neither a repeated signal nor a stale failure asks again.
    assert_eq!(book.handle("compact", Terminated, true), None);
    assert_eq!(book.handle("compact", ReloadFailed, true), None);
    assert_eq!(book.handle("compact", Answer(id, true), true), None);
    book.closed("compact");
    assert_eq!(book.handle("compact", ReloadFailed, true), None);
    assert!(!book.waiting_for_focus("compact"));
}

#[test]
fn a_hidden_window_still_reloads_within_its_budget() {
    let mut book = Recovery::default();
    let Some(Wait(_, first)) = book.handle("compact", Terminated, false) else { panic!() };
    assert_eq!(book.handle("compact", Timer(first), false), Some(Reload));
    let Some(Wait(delay, second)) = book.handle("compact", Terminated, false) else { panic!() };
    assert_eq!(delay, Duration::from_secs(5));
    assert_eq!(book.handle("compact", Timer(first), false), None);
    assert_eq!(book.handle("compact", Timer(second), false), Some(Reload));
    assert_eq!(book.handle("compact", Terminated, false), None);
    assert!(book.waiting_for_focus("compact"));
}

#[test]
fn an_unpainted_first_document_and_silent_reloads_share_the_crash_limit() {
    let mut book = Recovery::default();
    for seconds in [1, 5] {
        let id = book.watch("main").unwrap();
        assert_eq!(book.handle("main", Check(id), true), Some(Probe(id)));
        let Some(Wait(delay, timer)) = book.handle("main", Timeout(id), true) else { panic!() };
        assert_eq!(delay, Duration::from_secs(seconds));
        assert_eq!(book.handle("main", Terminated, true), None);
        assert_eq!(book.handle("main", Timer(timer), true), Some(Reload));
    }
    let id = book.watch("main").unwrap();
    assert_eq!(book.handle("main", Check(id), true), Some(Probe(id)));
    let Some(Ask(prompt)) = book.handle("main", Timeout(id), true) else { panic!() };
    assert_eq!(book.handle("main", Healthy(id), true), None);
    assert_eq!(book.handle("main", Answer(prompt, true), true), Some(Reload));
    let next = book.watch("main").unwrap();
    assert_eq!(book.handle("main", Check(next), true), Some(Probe(next)));
    assert!(matches!(book.handle("main", Timeout(next), true), Some(Ask(_))));
}

#[test]
fn a_healthy_replacement_cancels_the_watch_but_does_not_reset_the_budget() {
    let mut book = Recovery::default();
    let first = book.watch("main").unwrap();
    book.handle("main", Check(first), true);
    let Some(Wait(_, timer)) = book.handle("main", Terminated, true) else { panic!() };
    let current = book.watch("main").unwrap();
    assert_eq!(book.handle("main", Timer(timer), true), None);
    assert_eq!(book.handle("main", Check(current), true), Some(Probe(current)));
    assert_eq!(book.handle("main", Timeout(first), true), None);
    book.handle("main", Healthy(current), true);
    assert_eq!(book.handle("main", Timeout(current), true), None);
    let Some(Wait(delay, _)) = book.handle("main", Terminated, true) else { panic!() };
    assert_eq!(delay, Duration::from_secs(5));
}

#[test]
fn obsolete_paint_checks_cannot_affect_another_window_or_a_new_document() {
    let mut book = Recovery::default();
    let old = book.watch("compact").unwrap();
    book.closed("compact");
    let new = book.watch("compact").unwrap();
    assert_eq!(book.handle("compact", Check(old), true), None);
    assert_eq!(book.handle("compact", Check(new), true), Some(Probe(new)));
    assert_eq!(book.handle("main", Timeout(new), true), None);
    assert_eq!(book.handle("compact", Healthy(old), true), None);
    assert_eq!(book.handle("compact", Timeout(old), true), None);
    assert!(matches!(book.handle("compact", Timeout(new), true), Some(Wait(_, _))));
    let pending = book.watch("main").unwrap();
    book.navigating("main");
    assert_eq!(book.handle("main", Check(pending), true), None);
    book.stop();
    assert_eq!(book.watch("main"), None);
}

#[test]
fn suspended_script_execution_is_not_a_crash() {
    let mut book = Recovery::default();
    let id = book.watch("main").unwrap();
    assert_eq!(book.handle("main", Check(id), false), Some(Monitor(id)));
    assert_eq!(book.handle("main", Timeout(id), false), None);
    assert_eq!(book.handle("main", Check(id), true), Some(Probe(id)));
    let Some(Monitor(resumed)) = book.handle("main", Timeout(id), false) else { panic!() };
    assert_ne!(resumed, id);
    assert_eq!(book.handle("main", Check(resumed), true), Some(Probe(resumed)));
    assert_eq!(book.handle("main", Healthy(id), true), None);
    let next = book.handle("main", Healthy(resumed), true);
    if cfg!(target_os = "macos") {
        assert_eq!(next, None);
    } else {
        let Some(Monitor(fresh)) = next else { panic!() };
        assert_ne!(fresh, id);
        assert_eq!(book.handle("main", Timeout(id), true), None);
        assert_eq!(book.handle("main", Check(fresh), true), Some(Probe(fresh)));
    }
}
