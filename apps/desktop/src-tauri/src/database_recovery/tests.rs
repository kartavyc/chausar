use super::*;

fn fixture(test: impl FnOnce(&Path)) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let home = std::env::temp_dir().join(format!("chausar-db-check-{}-{id}", std::process::id()));
    fs::create_dir(&home).unwrap();
    test(&home);
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn inspection_never_creates_a_database_or_follows_a_non_file() {
    fixture(|home| {
        assert_eq!(inspect(home, None, || panic!("no check")), Finding::Unavailable);
        assert!(!can_replace(home, None));
        assert_eq!(fs::read_dir(home).unwrap().count(), 0);
        fs::create_dir(home.join(DATABASE)).unwrap();
        assert_eq!(inspect(home, None, || panic!("no check")), Finding::Unavailable);
    });
}

#[test]
fn only_confirmed_damage_offers_replacement() {
    fixture(|home| {
        let db = home.join(DATABASE);
        fs::write(&db, b"synthetic-private-row").unwrap();
        let before = Snapshot::read(home);
        for (code, expected, replace) in [
            (Some(0), Finding::Healthy, false),
            (Some(3), Finding::Busy, false),
            (Some(4), Finding::Damaged, true),
            (Some(5), Finding::Unavailable, false),
            (Some(6), Finding::Pending, false),
            (Some(7), Finding::InvalidHeader, true),
            (Some(1), Finding::Unavailable, false),
            (None, Finding::Unavailable, false),
        ] {
            let finding = inspect(home, before, || code);
            assert_eq!(finding, expected);
            assert_eq!(finding.offers_recovery(), replace);
        }
        assert_eq!(fs::read(&db).unwrap(), b"synthetic-private-row");
        for suffix in ["-shm", "-wal", "-journal"] {
            let before = Snapshot::read(home);
            let finding = inspect(home, before, || {
                fs::write(home.join(format!("{DATABASE}{suffix}")), b"changed").unwrap();
                Some(4)
            });
            assert_eq!(finding, Finding::Changed);
            assert!(!finding.offers_recovery());
        }
    });
}

#[test]
fn an_old_failure_cannot_offer_replacement_after_the_database_or_wal_changes() {
    fixture(|home| {
        fs::write(home.join(DATABASE), b"damaged").unwrap();
        let failed = Snapshot::read(home);
        assert!(can_replace(home, failed));
        fs::write(home.join("chausar.sqlite-wal"), b"new journal").unwrap();
        assert_eq!(inspect(home, failed, || panic!("no check")), Finding::Changed);
        assert!(!can_replace(home, failed));
        let failed = Snapshot::read(home);
        fs::write(home.join(DATABASE), b"new database").unwrap();
        assert_eq!(inspect(home, failed, || panic!("no check")), Finding::Changed);
        assert!(!can_replace(home, failed));
        assert_eq!(inspect(home, None, || panic!("no check")), Finding::Changed);
        fs::remove_file(home.join(DATABASE)).unwrap();
        assert_eq!(inspect(home, failed, || panic!("no check")), Finding::Unavailable);
    });
}

#[test]
fn only_a_failed_start_opens_review_and_retry_can_report_damage_again() {
    let mut phase = Phase::default();
    assert!(phase.begin(true).is_none());
    assert!(matches!(phase.begin(false), Some(Phase::Running)));
    assert!(phase.begin(false).is_none());
    assert!(phase.begin(true).is_none());
    phase = Phase::Later(None);
    assert!(phase.begin(false).is_none());
    assert!(matches!(phase.begin(true), Some(Phase::Later(None))));
    assert!(phase.begin(true).is_none());
    phase = Phase::Running;
    assert!(matches!(phase.begin(false), Some(Phase::Running)));
}
