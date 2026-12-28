use super::*;

fn fixture(test: impl FnOnce(&Path)) {
    let id = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos();
    let home = std::env::temp_dir().join(format!("chausar-db-check-{}-{id}", std::process::id()));
    fs::create_dir(&home).unwrap();
    test(&home);
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn inspection_never_creates_a_database_or_follows_a_non_file() {
    fixture(|home| {
        assert_eq!(inspect(home, None), Finding::Unavailable);
        assert!(!can_replace(home, None));
        assert_eq!(fs::read_dir(home).unwrap().count(), 0);
        fs::create_dir(home.join(DATABASE)).unwrap();
        assert_eq!(inspect(home, None), Finding::Unavailable);
    });
}

#[test]
fn a_readable_header_is_not_a_clean_bill_of_health_and_no_bytes_escape() {
    fixture(|home| {
        let db = home.join(DATABASE);
        let wal = home.join("chausar.sqlite-wal");
        fs::write(&wal, b"synthetic journal").unwrap();
        for (bytes, expected) in [
            (&b"short"[..], Finding::InvalidHeader),
            (b"synthetic-private-row", Finding::InvalidHeader),
            (b"SQLite format 3\0synthetic-private-row", Finding::Recognized),
        ] {
            fs::write(&db, bytes).unwrap();
            let before = Snapshot::read(home).unwrap();
            assert_eq!(inspect(home, Some(before)), expected);
            assert_eq!(Snapshot::read(home), Some(before));
            assert_eq!(fs::read(&db).unwrap(), bytes);
            assert_eq!(fs::read(&wal).unwrap(), b"synthetic journal");
            assert_eq!(fs::read_dir(home).unwrap().count(), 2);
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
        assert_eq!(inspect(home, failed), Finding::Changed);
        assert!(!can_replace(home, failed));
        let failed = Snapshot::read(home);
        fs::write(home.join(DATABASE), b"new database").unwrap();
        assert_eq!(inspect(home, failed), Finding::Changed);
        assert!(!can_replace(home, failed));
        assert_eq!(inspect(home, None), Finding::Changed);
        fs::remove_file(home.join(DATABASE)).unwrap();
        assert_eq!(inspect(home, failed), Finding::Unavailable);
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
