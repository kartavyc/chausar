//! A package's own content must not be able to crash the engine or keep it busy for ever:
//! YAML aliases that multiply ("billion laughs"), nesting deeper than the stack, and scenario
//! steps that ask for absurd amounts of time.

use chausar_market::{Market, Modules, check, load, report::Report};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn files() -> BTreeMap<String, String> {
    load::read_dir(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tidy-books")).unwrap()
}

fn loads_quickly(name: &str, text: String) -> Report {
    let mut f = files();
    f.insert(name.into(), text);
    let mut r = Report::default();
    let t = Instant::now();
    let _ = load::load(&f, &mut r);
    assert!(t.elapsed() < Duration::from_secs(5), "{name} took {:?}", t.elapsed());
    r
}

#[test]
fn yaml_aliases_that_multiply_are_refused() {
    let mut y = String::from("a0: &a0 [x, x, x, x, x, x, x, x, x, x]\n");
    for i in 1..10 {
        let p = i - 1;
        y.push_str(&format!(
            "a{i}: &a{i} [*a{p}, *a{p}, *a{p}, *a{p}, *a{p}, *a{p}, *a{p}, *a{p}, *a{p}, *a{p}]\n"
        ));
    }
    let r = loads_quickly("business.yaml", y);
    assert!(!r.problems.is_empty());
}

#[test]
fn nesting_deeper_than_the_stack_is_refused() {
    let deep = |open: &str, close: &str| format!("{}{}", open.repeat(200_000), close.repeat(200_000));
    let r = loads_quickly("business.yaml", deep("[", "]"));
    assert!(!r.problems.is_empty());
    let r = loads_quickly("workflows/welcome.json", deep("[", "]"));
    assert!(!r.problems.is_empty());
    let r = loads_quickly("tests/deep.yaml", format!("id: deep\n{}", deep("{a: ", "}")));
    assert!(!r.problems.is_empty());
}

fn modules() -> Vec<Box<dyn chausar_kernel::Module>> {
    vec![
        Box::new(chausar_business::Business),
        Box::new(chausar_workflows::Workflows),
        Box::new(chausar_outreach::Outreach),
        Box::new(chausar_dashboards::Dashboards),
        Box::new(chausar_agents::Agents),
        Box::new(Market::new(modules)),
    ]
}

#[tokio::test(flavor = "multi_thread")]
async fn a_scenario_cannot_ask_for_absurd_time() {
    let mut f = files();
    let (name, text) =
        f.iter().find(|(k, _)| k.starts_with("tests/")).map(|(k, v)| (k.clone(), v.clone())).unwrap();
    let text = text.replacen("steps:\n", "steps:\n  - next_day: {days: 4000000000}\n", 1);
    f.insert(name, text);
    // Metrics worked out from metrics worked out from metrics could branch without end.
    let measure = f["measure.yaml"].replacen(
        "metrics:\n",
        "metrics:\n  - {id: twice, title: Twice, definition: Twice the clients., expr: \"m.active_clients + m.active_clients\", unit: count, good: up}\n  - {id: four, title: Four times, definition: Twice twice., expr: \"m.twice + m.twice\", unit: count, good: up}\n",
        1,
    );
    f.insert("measure.yaml".into(), measure);
    let m: Modules = Arc::new(modules);
    let (k, home) = chausar_market::scratch_engine(&m).await;
    let r = check::check(&k, &f, &[]).await;
    k.shutdown().await;
    let _ = std::fs::remove_dir_all(home);
    assert!(r.problems.iter().any(|p| p.message.contains("3660 days")), "{:#?}", r.problems);
    assert!(
        r.problems.iter().any(|p| p.message.contains("twice is worked out from other metrics")),
        "{:#?}",
        r.problems
    );
}

#[test]
fn times_within_a_day_read_in_the_business_zone() {
    use chausar_market::expr::run;
    use serde_json::json;
    // 17 December 2026, 05:00 UTC is 10:30 in Kolkata.
    let at = 1_797_483_600_000_i64;
    let ctx =
        json!({"fields": {"starts_at": at}, "now": at - 2 * 3_600_000 - 60_000, "timezone": "Asia/Kolkata"});
    assert_eq!(run("time(fields.starts_at)", &ctx).unwrap().to_json(), json!("10:30"));
    assert_eq!(run("hours_until(fields.starts_at)", &ctx).unwrap().to_json(), json!(2));
    assert_eq!(
        run("datetime(fields.starts_at)", &ctx).unwrap().to_json(),
        json!("17 December 2026 at 10:30")
    );
    assert!(run("time(fields.starts_at)", &json!({"fields": {"starts_at": at}})).is_err());
}

#[test]
fn a_comma_in_a_flow_mapping_is_explained() {
    let text = "{note: the bank pays weekly, so the files will arrive., records: []}";
    let v: serde_json::Value = serde_norway::from_str(text).unwrap();
    let mut r = chausar_market::report::Report::default();
    let _ = chausar_market::load::typed::<chausar_market::format::FixtureFile>(
        &mut r,
        "fixtures/x.yaml",
        text,
        v,
    );
    let m = &r.problems[0].message;
    assert!(m.contains("a comma ends the text") && m.contains("so the files will arrive."), "{m}");
}
