use super::*;

struct Fake {
    now: Instant,
    host: Arc<Conn>,
    unlocked: bool,
    supply: Supply,
    reads: usize,
    system: bool,
    display: bool,
    failure: Option<Hold>,
    changes: Vec<(Hold, bool)>,
}

impl Default for Fake {
    fn default() -> Self {
        Self {
            now: Instant::now(),
            host: Arc::new(Conn { url: String::new(), token: String::new(), version: String::new(), pid: 1 }),
            unlocked: true,
            supply: Supply::Plugged,
            reads: 0,
            system: false,
            display: false,
            failure: None,
            changes: vec![],
        }
    }
}

impl Fake {
    fn change(&mut self, kind: Hold, on: bool) {
        let current = match kind {
            Hold::Display => &mut self.display,
            Hold::System => &mut self.system,
        };
        if *current != on {
            *current = on;
            self.changes.push((kind, on));
        }
    }
}

impl Helper for Fake {
    fn now(&self) -> Instant {
        self.now
    }
    fn power(&mut self) -> Supply {
        self.reads += 1;
        self.supply
    }
    fn current(&self, connection: &Arc<Conn>) -> bool {
        self.unlocked && Arc::ptr_eq(&self.host, connection)
    }
    fn hold(&mut self, kind: Hold) -> bool {
        let ok = self.failure != Some(kind);
        self.change(kind, ok);
        ok
    }
    fn release(&mut self, kind: Hold) {
        self.change(kind, false);
    }
}

fn home() -> PathBuf {
    std::env::temp_dir().join(format!("test-power-{}", uuid::Uuid::new_v4()))
}

fn plugged() -> Watch<Fake> {
    let mut watch = Watch::open(&home(), Fake::default());
    watch.status.mode = Mode::Plugged;
    watch.refresh();
    watch
}

impl Watch<Fake> {
    fn advance(&mut self) -> Instant {
        self.helper.now += Duration::from_secs(1);
        self.helper.now
    }

    fn agents(&mut self, rows: &[(&str, i64)]) -> Instant {
        let checked = self.advance();
        let connection = self.helper.host.clone();
        let agents = rows.iter().map(|(id, revision)| (id.to_string(), *revision)).collect();
        self.observe(checked, Some((&connection, &agents)));
        checked
    }

    fn assert_holds(&self, system: bool, display: bool) {
        assert_eq!((self.helper.system, self.helper.display), (system, display));
        assert_eq!(self.status.active, system);
        assert_eq!(self.status.display == Display::Active, display);
    }
}

#[test]
fn idle_handover_and_errors_restore_the_owners_system_hold() {
    let mut w = plugged();
    w.agents(&[]);
    w.assert_holds(true, false);
    let checked = w.agents(&[("one", 4)]);
    w.assert_holds(true, true);
    w.agents(&[]);
    w.assert_holds(true, false);
    let host = w.helper.host.clone();
    w.observe(checked, Some((&host, &BTreeMap::from([("one".into(), 4)]))));
    w.assert_holds(true, false);
    w.agents(&[("one", 6)]);
    let failed = w.advance();
    w.observe(failed, None);
    w.assert_holds(true, false);
    assert_eq!(
        w.helper.changes,
        [
            (Hold::System, true),
            (Hold::Display, true),
            (Hold::Display, false),
            (Hold::Display, true),
            (Hold::Display, false),
        ]
    );
}

#[test]
fn tray_stops_share_one_assertion_and_fence_older_polls() {
    let mut w = plugged();
    let host = w.helper.host.clone();
    let rows = BTreeMap::from([("one".into(), 7), ("two".into(), 5)]);
    w.agents(&[("one", 7)]);
    w.agents(&[("one", 7), ("two", 5)]);
    let delayed = w.advance();
    let stop = w.advance();
    w.stopped(&host, Some(("one", 7)), stop);
    w.assert_holds(true, true);
    w.observe(delayed, Some((&host, &rows)));
    let stop = w.advance();
    w.stopped(&host, Some(("two", 5)), stop);
    w.assert_holds(true, false);
    assert_eq!(w.helper.changes, [(Hold::System, true), (Hold::Display, true), (Hold::Display, false)]);

    w.agents(&[("one", 9)]);
    let stale = w.advance();
    w.stopped(&host, Some(("one", 7)), stale);
    w.assert_holds(true, true);
    let stop_all = w.advance();
    w.stopped(&host, None, stop_all);
    w.observe(stale, Some((&host, &rows)));
    w.assert_holds(true, false);
}

#[test]
fn a_stop_does_not_renew_another_session_or_allow_late_work() {
    let mut w = plugged();
    let host = w.helper.host.clone();
    let checked = w.agents(&[("one", 1), ("two", 1)]);
    let stop = w.advance();
    w.stopped(&host, Some(("one", 1)), stop);
    w.helper.now = checked + crate::tray::MAX_AGE;
    w.expire(w.helper.now);
    w.assert_holds(true, false);
    let delayed = w.advance();
    w.helper.now += crate::tray::MAX_AGE;
    w.observe(delayed, Some((&host, &BTreeMap::from([("one".into(), 2)]))));
    w.assert_holds(true, false);
}

#[test]
fn lock_disconnect_and_same_address_reattach_need_new_evidence() {
    let mut w = plugged();
    let original = w.helper.host.clone();
    w.agents(&[("one", 2)]);
    w.helper.unlocked = false;
    let locked = w.advance();
    w.expire(locked);
    w.assert_holds(true, false);
    w.helper.unlocked = true;
    w.refresh();
    w.assert_holds(true, false);
    w.agents(&[("one", 2)]);
    w.assert_holds(true, true);
    w.helper.host = Arc::new((*original).clone());
    let disconnected = w.advance();
    w.expire(disconnected);
    w.assert_holds(true, false);
    let late = w.advance();
    w.observe(late, Some((&original, &BTreeMap::from([("one".into(), 2)]))));
    w.assert_holds(true, false);
    w.agents(&[("one", 2)]);
    let late_stop = w.advance();
    w.stopped(&original, None, late_stop);
    w.assert_holds(true, true);
}

#[test]
fn respects_battery_changes_and_releases_on_quit() {
    let home = home();
    fs::create_dir(&home).unwrap();
    let mut w = Watch::open(&home, Fake::default());
    assert_eq!(w.status.mode, Mode::Off);
    w.agents(&[("one", 1)]);
    w.assert_holds(false, false);
    assert_eq!(w.helper.reads, 0);
    w.helper.supply = supply("Now drawing from 'AC Power'\n -InternalBattery...");
    w.set("plugged", Some("off")).unwrap();
    w.assert_holds(true, false);
    w.agents(&[("one", 1)]);
    w.assert_holds(true, true);
    w.helper.supply = supply("Now drawing from 'Battery Power'");
    w.agents(&[("one", 1)]);
    w.assert_holds(false, false);
    assert_eq!(w.set("always", Some("off")), Err("changed"));
    w.set("always", Some("plugged")).unwrap();
    w.agents(&[("one", 1)]);
    w.assert_holds(true, true);
    w.close();
    w.agents(&[("one", 1)]);
    w.assert_holds(false, false);
    assert!(w.set("always", Some("always")).is_err());
    let mut again = Watch::open(&home, Fake::default());
    assert_eq!(again.status.mode, Mode::Always);
    again.refresh();
    again.assert_holds(true, false);
    again.agents(&[("two", 1)]);
    again.set("off", Some("always")).unwrap();
    again.agents(&[("two", 1)]);
    again.assert_holds(false, false);
    assert_eq!(Watch::open(&home, Fake::default()).status.mode, Mode::Off);
    fs::remove_file(&again.pref).unwrap();
    fs::remove_dir(home).unwrap();
}

#[test]
fn failed_saves_never_expand_permission_or_prevent_opting_out() {
    let mut w = plugged();
    assert_eq!(w.set("always", Some("plugged")), Err("save"));
    w.status.mode = Mode::Always;
    w.helper.supply = supply("Now drawing from 'UPS Power'");
    w.agents(&[("one", 1)]);
    w.assert_holds(true, true);
    w.set("plugged", Some("always")).unwrap();
    w.assert_holds(false, false);
    assert!(w.status.unsaved);
    w.helper.supply = Supply::Plugged;
    w.agents(&[("one", 1)]);
    w.assert_holds(true, true);
    w.set("off", Some("plugged")).unwrap();
    assert!(w.status.unsaved);
    w.assert_holds(false, false);
}

#[test]
fn unavailable_power_or_a_failed_helper_never_claims_a_display_hold() {
    let mut w = plugged();
    w.agents(&[("one", 1)]);
    w.helper.failure = Some(Hold::Display);
    w.agents(&[("one", 1)]);
    w.assert_holds(true, false);
    assert_eq!(w.status.display, Display::Unavailable);
    w.helper.failure = None;
    w.agents(&[("one", 1)]);
    w.assert_holds(true, true);
    w.helper.failure = Some(Hold::System);
    w.agents(&[("one", 1)]);
    w.assert_holds(false, false);
    w.helper.failure = None;
    w.refresh();
    w.assert_holds(true, false);
    w.agents(&[("one", 1)]);
    w.helper.supply = supply("unavailable");
    w.refresh();
    w.assert_holds(false, false);
}
