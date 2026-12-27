//! The owner's database is opened by every later version. A step of its layout that has once been
//! applied is never applied again, so changing one would shut the owner out of their own data (the
//! kernel refuses to start, see `Db::migrate`). Steps are only ever added: a new version at the end of
//! its module, and then its line in `layout.txt`.

use chausar_kernel::testkit;
use std::collections::BTreeMap;

/// `module version checksum`, one line for each step that any build given to the owner has had.
const GIVEN_OUT: &str = include_str!("layout.txt");

type Steps = BTreeMap<(String, i64), String>;

fn steps(text: &str) -> Steps {
    text.lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(|l| {
            let p: Vec<&str> = l.split_whitespace().collect();
            ((p[0].into(), p[1].parse().unwrap()), p[2].into())
        })
        .collect()
}

#[tokio::test]
async fn no_step_of_the_layout_changes_after_it_was_given_out() {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let now: Steps = k
        .db()
        .read(|c| {
            let mut s = c.prepare("SELECT module, version, checksum FROM schema_migrations")?;
            let rows = s.query_map([], |r| Ok(((r.get(0)?, r.get(1)?), r.get(2)?)))?;
            Ok(rows.collect::<Result<Steps, _>>()?)
        })
        .unwrap();
    let given = steps(GIVEN_OUT);
    let show = |(m, v): &(String, i64), s: &str| format!("{m} {v} {s}");
    let changed: Vec<String> =
        given.iter().filter(|(k, s)| now.get(*k) != Some(s)).map(|(k, s)| show(k, s)).collect();
    assert!(
        changed.is_empty(),
        "changed or gone, so the owner's own data would not open any more. Put these back as they were \
         and add a new step instead: {changed:#?}"
    );
    let new: Vec<String> =
        now.iter().filter(|(k, _)| !given.contains_key(*k)).map(|(k, s)| show(k, s)).collect();
    assert!(
        new.is_empty(),
        "new steps. Once you are sure of them, add these lines to crates/engine/tests/layout.txt:\n{}",
        new.join("\n")
    );
    // Nothing is slipped in between steps that were applied long ago: it would run in another order for
    // the owner than in our tests. The agents module once skipped a number; it stays skipped.
    let gaps: Vec<_> = given
        .keys()
        .filter(|(m, v)| *v > 1 && !given.contains_key(&(m.clone(), v - 1)))
        .map(|(m, v)| (m.as_str(), v - 1))
        .collect();
    assert_eq!(gaps, [("agents", 3)], "a step has to follow the one before it");
}
