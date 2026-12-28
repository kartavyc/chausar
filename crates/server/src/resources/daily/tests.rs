use super::*;
use crate::ServerModule;
use chausar_kernel::{Role, testkit};
use serde_json::{Value, json};

fn fixture() -> Resources {
    Resources {
        version: "private-build".into(),
        os: "/synthetic/private".into(),
        arch: "synthetic".into(),
        cpus: 4,
        cpu_percent: 12.6,
        engine_cpu_percent: 120.0,
        memory_total: 8,
        memory_used: 2,
        engine_memory: 1,
        disk_total: 500,
        disk_free: 150,
        data_bytes: 111_111,
        uptime_secs: 123_456,
        pid: 765_432,
        daily: None,
    }
}

#[test]
fn persists_only_the_seven_utc_days_of_checks_and_independent_highs() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let mut r = fixture();
    update(home, DAY * 12, &r, true).unwrap();
    r.cpu_percent = 0.0;
    r.memory_used = 7;
    r.disk_free = 250;
    let days = update(home, DAY * 13 - 1, &r, true).unwrap();
    let first = json!({
        "day": DAY * 12, "checks": 2, "cpu_percent": 13, "memory_percent": 88, "disk_percent": 70
    });
    assert_eq!(json!(days[0]), first);
    let days = update(home, DAY * 18, &r, true).unwrap();
    assert_eq!(days.len(), 7);
    assert_eq!(json!(days[6]), first);
    assert_eq!(days[0].cpu_percent, Some(0));
    assert!(days[1..6].iter().all(|d| d.checks == 0 && d.cpu_percent.is_none()));
    let days = update(home, DAY * 19, &r, true).unwrap();
    assert_eq!(days[6].day, DAY * 13);
    assert_eq!(days[6].checks, 0);
    let file = home.join(FILE);
    let bytes = fs::read(&file).unwrap();
    assert!((bytes.len() as u64) <= MAX_BYTES);
    let saved: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(saved, json!(days));
    assert!(saved.as_array().unwrap().iter().all(|d| d.as_object().unwrap().len() == 5));
    assert_eq!(fs::read_dir(home).unwrap().count(), 1);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(file).unwrap().permissions().mode() & 0o077, 0);
    }
}

#[test]
fn invalid_cold_or_unavailable_metrics_are_distinct_from_zero() {
    let mut day = ResourceDay::default();
    let mut r = fixture();
    r.memory_total = 0;
    r.disk_free = 501;
    day.observe(&r, false);
    r.cpu_percent = f32::NAN;
    r.disk_total = 0;
    r.disk_free = 0;
    r.memory_total = 1;
    day.observe(&r, true);
    assert_eq!((day.cpu_percent, day.memory_percent, day.disk_percent), (None, None, None));
    r.cpu_percent = 0.0;
    r.memory_used = 0;
    r.disk_total = u64::MAX;
    day.observe(&r, true);
    assert_eq!((day.cpu_percent, day.memory_percent, day.disk_percent), (Some(0), Some(0), Some(100)));
    assert_eq!(day.checks, 3);
}

#[test]
fn damaged_or_oversized_history_restarts_without_replaying_untrusted_fields() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join(FILE);
    for bytes in [
        b"truncated".to_vec(),
        vec![b' '; MAX_BYTES as usize + 1],
        serde_json::to_vec(&json!([{"day": DAY, "checks": 99, "cpu_percent": 100, "command": "private"}]))
            .unwrap(),
        serde_json::to_vec(&json!([{"day": DAY, "checks": 99, "cpu_percent": 101}])).unwrap(),
    ] {
        fs::write(&path, bytes).unwrap();
        let days = update(tmp.path(), DAY, &fixture(), false).unwrap();
        assert_eq!(days[0].checks, 1);
        assert_eq!(days[0].cpu_percent, None);
        assert!(!fs::read_to_string(&path).unwrap().contains("private"));
    }
}

#[tokio::test]
async fn only_a_current_owner_can_sample_or_request_the_history() {
    let k = testkit::kernel(vec![Box::new(ServerModule::default())]).await;
    let owner = testkit::owner(&k);
    let path = k.home().root().join(FILE);
    let sample = |_: &Path, _: bool| (fixture(), true);
    let paired = owner.clone().with_device(Some("fixture"), true);
    for blocked in [
        owner.clone().with_actor(Actor::Person { device_id: "fixture".into(), role: Role::Viewer }),
        testkit::agent(&k, "fixture"),
        owner.clone().with_model_request("fixture".into()),
        owner.clone().with_paired(true),
        paired.clone(),
    ] {
        assert!(report(&blocked, true, sample).is_err());
        assert!(report(&blocked, false, sample).unwrap().daily.is_none());
        assert!(!path.exists());
    }
    let live = report(&owner, false, sample).unwrap();
    assert!(json!(live).get("daily").is_none());
    k.db().write(|tx| {
        tx.execute("INSERT INTO devices(id,name,role,token_hash,created_at) VALUES('fixture','Sample','owner','hash',0)", [])?;
        Ok(())
    }).unwrap();
    assert_eq!(report(&paired, true, sample).unwrap().daily.unwrap()[0].checks, 2);
    let stale = report(&paired, true, |_, _| {
        k.db()
            .write(|tx| {
                tx.execute("UPDATE devices SET revoked_at=? WHERE id='fixture'", [tx.now])?;
                Ok(())
            })
            .unwrap();
        (fixture(), true)
    });
    assert!(stale.is_err());
    assert_eq!(load(&path).unwrap()[0].checks, 2);
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert!(report(&owner, true, sample).unwrap().daily.is_none());
    assert_eq!(report(&owner, false, sample).unwrap().disk_free, 150);
    k.shutdown().await;
}
