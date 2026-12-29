//! What happens in the background, with a clock the test moves.

use super::*;
use crate::testkit::{Account, Scripted};
use chausar_kernel::testkit::kernel;

fn health(found: Found) -> Health {
    let mut h = Health::new(found);
    if found == Found::Unproven {
        h = h.because("Not tried yet.", Fix::new(FixKind::Test, "Test it"));
    }
    h
}
async fn setup(found: Found) -> (Kernel, Desk, Arc<Account>) {
    let a = Account::new(Scripted::echo(), health(found));
    let m = Providers::only(vec![("a", "Acme", ProviderKind::Program, a.clone())]);
    let desk = Desk { hub: m.hub.clone(), roster: m.roster.clone() };
    let k = kernel(vec![Box::new(m)]).await;
    chausar_kernel::testkit::eventually("the first look", || a.glances() == 1).await;
    desk.look(&k, "a", Look::Glance).await.unwrap(); // waits for the first one to finish
    (k, desk, a)
}
fn state(k: &Kernel) -> Provider {
    k.db().read(|c| store::get(c, "a")).unwrap()
}
async fn later(k: &Kernel, d: &Desk, ms: i64) {
    k.clock().advance(ms);
    d.round(k, false).await.unwrap();
}

#[tokio::test]
async fn nobodys_program_is_started_before_the_owner_chose_it() {
    let (k, d, a) = setup(Found::Proven).await;
    assert_eq!(state(&k).state, ProviderState::Off, "being there is not being ready");
    for _ in 0..5 {
        later(&k, &d, HOUR).await;
    }
    assert_eq!((a.checks(), a.glances()), (0, 2));
    k.shutdown().await;
}

#[tokio::test]
async fn connected_ones_are_checked_and_recover_by_themselves() {
    let (k, d, a) = setup(Found::Proven).await;
    k.db().write(|tx| store::connect(tx, "a")).unwrap();
    d.look(&k, "a", Look::Check).await.unwrap();
    let p = state(&k);
    assert_eq!((p.state, p.answered_at), (ProviderState::Unhealthy, None), "signed in is not proof");
    assert_eq!(p.fix.unwrap().kind, FixKind::Test);
    d.hub.report(&k, "a", None).unwrap();
    assert_eq!((state(&k).state, state(&k).answered_at), (ProviderState::Ready, Some(k.now())));
    later(&k, &d, MINUTE).await;
    assert_eq!(a.checks(), 1, "nothing to do yet");

    for _ in 0..7 {
        later(&k, &d, 10 * MINUTE).await;
    }
    assert_eq!(a.checks(), 2, "once an hour, however often it was glanced at");

    // It goes away, which a glance notices, and comes back, which takes a check.
    a.becomes(health(Found::NotInstalled));
    later(&k, &d, 6 * MINUTE).await;
    assert_eq!(state(&k).state, ProviderState::NotInstalled);
    a.becomes(health(Found::Proven));
    later(&k, &d, 3 * MINUTE).await;
    assert_eq!(state(&k).state, ProviderState::Ready);

    // A turn that failed, and the check after it.
    d.hub.report(&k, "a", Some(&crate::fault::down("a", "Acme"))).unwrap();
    assert_eq!(state(&k).state, ProviderState::Unhealthy);
    later(&k, &d, 3 * MINUTE).await;
    assert_eq!(state(&k).state, ProviderState::Ready);
    assert_eq!(state(&k).reason, None);
    k.shutdown().await;
}

#[tokio::test]
async fn a_delayed_installation_scan_cannot_erase_a_sign_in_request() {
    let (k, d, a) = setup(Found::NeedsSignIn).await;
    k.db().write(|tx| store::connect(tx, "a")).unwrap();
    let signed_out = d.look(&k, "a", Look::Check).await.unwrap();
    assert_eq!(signed_out.state, ProviderState::NeedsSignIn);

    // A scan scheduled before Connect sees only the executable, never the account.
    k.clock().advance(MINUTE);
    a.becomes(health(Found::Unproven));
    let scan = d.look(&k, "a", Look::Glance).await.unwrap();
    assert_eq!(scan.state, ProviderState::NeedsSignIn);
    assert_eq!(scan.glanced_at, Some(k.now()));
    assert_eq!(Provider { glanced_at: signed_out.glanced_at, ..scan }, signed_out);

    // An actual account check can still move us forward.
    a.becomes(health(Found::Proven));
    let checked = d.look(&k, "a", Look::Check).await.unwrap();
    assert_eq!(checked.fix.unwrap().kind, FixKind::Test);
    k.shutdown().await;
}

#[tokio::test]
async fn what_only_a_turn_can_show_is_not_claimed_by_a_check() {
    let (k, d, a) = setup(Found::Unproven).await;
    k.db().write(|tx| store::connect(tx, "a")).unwrap();
    d.look(&k, "a", Look::Check).await.unwrap();
    let p = state(&k);
    assert_eq!((p.state, p.reason.as_deref()), (ProviderState::Unhealthy, Some("Not tried yet.")));
    let checks = a.checks();
    later(&k, &d, HOUR).await;
    later(&k, &d, HOUR).await;
    assert_eq!(a.checks(), checks, "checking again proves nothing");
    let same = Provider { glanced_at: p.glanced_at, ..state(&k) };
    assert_eq!(same, p, "and what to do stays the same");

    d.hub.report(&k, "a", None).unwrap();
    assert_eq!(state(&k).state, ProviderState::Ready);
    later(&k, &d, 2 * HOUR).await;
    assert_eq!(state(&k).state, ProviderState::Ready, "an uneventful check takes nothing back");

    // After a failed turn it has to be tried again.
    d.hub.report(&k, "a", Some(&crate::fault::down("a", "Acme"))).unwrap();
    later(&k, &d, 3 * MINUTE).await;
    later(&k, &d, 3 * MINUTE).await;
    let p = state(&k);
    assert_eq!((p.state, p.fix.unwrap().kind), (ProviderState::Unhealthy, FixKind::Test));
    assert_eq!(p.reason.as_deref(), Some("Acme is not answering right now."));
    k.shutdown().await;
}

#[tokio::test]
async fn a_spent_account_is_not_ready_because_it_answers_a_check() {
    let (k, d, _) = setup(Found::Proven).await;
    k.db().write(|tx| store::connect(tx, "a")).unwrap();
    d.hub.report(&k, "a", None).unwrap(); // it worked once
    d.hub.report(&k, "a", Some(&crate::fault::spent("a", "Acme"))).unwrap();
    d.look(&k, "a", Look::Check).await.unwrap();
    let p = state(&k);
    assert_eq!((p.state, p.fix.unwrap().kind), (ProviderState::Unhealthy, FixKind::Test));
    d.hub.report(&k, "a", None).unwrap();
    d.look(&k, "a", Look::Check).await.unwrap();
    assert_eq!(state(&k).state, ProviderState::Ready);
    k.shutdown().await;
}

#[tokio::test]
async fn an_openrouter_concurrency_ceiling_does_not_mark_the_account_spent() {
    let (k, d, _) = setup(Found::Proven).await;
    k.db().write(|tx| store::connect(tx, "a")).unwrap();
    d.hub.report(&k, "a", None).unwrap();
    let spend = |reason| {
        chausar_kernel::Error::new(chausar_kernel::Code::BudgetExceeded, "Fixture spending limit")
            .recovery("Review the limit.")
            .data(serde_json::json!({"provider":"a","reason":reason}))
    };
    d.hub.report(&k, "a", Some(&spend("openrouter_in_flight_budget"))).unwrap();
    let p = state(&k);
    assert_eq!(p.state, ProviderState::Ready);
    assert!(!p.spent);
    assert!(p.reason.is_none());

    d.hub.report(&k, "a", Some(&spend("openrouter_key_limit"))).unwrap();
    let p = state(&k);
    assert_eq!(p.state, ProviderState::Unhealthy);
    assert!(p.spent);
    let fix = p.fix.unwrap();
    assert_eq!((fix.kind, fix.label.as_str()), (FixKind::Test, "Review the limit."));
    k.shutdown().await;
}

#[tokio::test]
async fn the_clock_never_sends_a_test() {
    let brain = Scripted::echo();
    let a = Account::new(brain.clone(), health(Found::Proven));
    let m = Providers::only(vec![("a", "Acme", ProviderKind::Program, a.clone())]);
    let desk = Desk { hub: m.hub.clone(), roster: m.roster.clone() };
    let k = kernel(vec![Box::new(m)]).await;
    k.db().write(|tx| store::connect(tx, "a")).unwrap();
    for _ in 0..30 {
        later(&k, &desk, HOUR).await;
        a.tells(); // and neither does the provider
    }
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(brain.seen().is_empty());
    assert_ne!(state(&k).state, ProviderState::Ready);
    k.shutdown().await;
}

#[cfg(unix)]
mod antigravity;

#[tokio::test]
async fn a_replacement_login_never_inherits_a_model_list_or_quota() {
    use crate::runtime::Runtime;
    let (k, d, a) = setup(Found::Unproven).await;
    k.db().write(|tx| store::connect(tx, "a")).unwrap();
    let mut original = health(Found::Proven);
    original.account = Some("first@example.test".into());
    original.models = Scripted::echo().models().await.unwrap();
    original.limits.push(crate::backend::Limit {
        name: "Plan".into(),
        used_percent: 99.0,
        window_minutes: None,
        resets_at: None,
        credits_available: Some(true),
    });
    a.becomes(original);
    d.look(&k, "a", Look::Check).await.unwrap();
    d.hub.report(&k, "a", None).unwrap();
    assert_eq!(state(&k).limits.len(), 1);
    let mut replacement = health(Found::Unproven);
    replacement.account = Some("second@example.test".into());
    a.becomes(replacement);
    let current = d.look(&k, "a", Look::Check).await.unwrap();
    assert!(current.models.is_empty() && current.limits.is_empty());
    assert!(current.answered_at.is_none());
    assert_eq!(current.state, ProviderState::Unhealthy);
    k.shutdown().await;
}

mod opencode_go;
