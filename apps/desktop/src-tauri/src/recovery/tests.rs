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
