//! Property tests: money arithmetic is exact, and the query engine agrees with a plain filter in
//! Rust for any values, including hostile text.

use chausar_business::Business;
use chausar_business::money::calc::{self, LineInput, Treatment};
use chausar_kernel::testkit::{self, owner};
use proptest::prelude::*;
use serde_json::{Value, json};

fn line() -> impl Strategy<Value = LineInput> {
    (0i64..1_000_000_000, 1i64..1000, 0i64..=10_000, 0i64..=2800).prop_map(|(u, q, d, t)| LineInput {
        description: "x".into(),
        unit_minor: Some(u),
        unit: None,
        qty: q,
        discount_bps: d,
        tax_bps: t,
        service: None,
        code: None,
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]
    #[test]
    fn totals_are_sums_of_lines(lines in prop::collection::vec(line(), 1..8), split in any::<bool>()) {
        let tr = if split { Treatment::CgstSgst } else { Treatment::Single };
        let (ls, t) = calc::price(&lines, "INR", tr).unwrap();
        prop_assert_eq!(t.taxable, ls.iter().map(|l| l.taxable).sum::<i64>());
        prop_assert_eq!(t.tax, ls.iter().map(|l| l.tax).sum::<i64>());
        prop_assert_eq!(t.tax, t.tax_lines.iter().map(|l| l.amount).sum::<i64>());
        prop_assert_eq!(t.total, t.taxable + t.tax);
        prop_assert_eq!(t.subtotal - t.discount, t.taxable);
        for l in &ls {
            prop_assert!(l.discount <= l.subtotal && l.tax >= 0);
            if split { prop_assert_eq!(l.tax_lines[0].amount, l.tax_lines[1].amount); }
        }
    }

    #[test]
    fn parts_always_add_up(lines in prop::collection::vec(line(), 1..4), shares in prop::collection::vec(1i64..4000, 0..4)) {
        let (_, whole) = calc::price(&lines, "INR", Treatment::Igst).unwrap();
        prop_assume!(whole.taxable > 0);
        let mut parts = Vec::new();
        let mut used = 0;
        for s in shares {
            if used + s >= 10_000 { break; }
            used += s;
            parts.push(calc::scale(&whole, s, 10_000).unwrap());
        }
        let last = calc::remainder(&whole, &parts);
        parts.push(last);
        for (f, w) in [(|t: &calc::Totals| t.taxable) as fn(&calc::Totals) -> i64, |t| t.tax, |t| t.total] .iter().map(|f| (f, f(&whole))) {
            prop_assert_eq!(parts.iter().map(f).sum::<i64>(), w);
        }
        prop_assert!(parts.iter().all(|p| p.tax >= 0));
    }
}

const HOSTILE: &[&str] = &[
    "'",
    "\"",
    "'; DROP TABLE objects; --",
    "%",
    "_",
    "\\",
    ") OR 1=1 --",
    "x' OR '1'='1",
    "NEAR(",
    "*",
    "\u{0}",
    "Pune",
];

#[test]
fn query_matches_a_plain_filter_for_any_value() {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let k = rt.block_on(testkit::kernel(vec![Box::new(Business)]));
    let c = owner(&k);
    let cities = ["Pune", "Goa", "'; DROP TABLE objects; --", "50%", "a_b", "Delhi"];
    let mut rows = Vec::new();
    for n in 0..60i64 {
        let city = cities[(n as usize) % cities.len()];
        let o = rt
            .block_on(c.call("objects.create", json!({"type": "customer", "fields": {"name": format!("C{n}"), "city": city, "since": format!("2025-{:02}-10", 1 + n % 12)}})))
            .unwrap();
        rows.push((o["id"].as_str().unwrap().to_string(), city.to_string(), n));
    }
    let mut runner = proptest::test_runner::TestRunner::new(ProptestConfig::with_cases(200));
    let strat = (
        prop::sample::select(vec!["eq", "ne", "contains", "gt", "lt", "in"]),
        prop_oneof![
            prop::sample::select(HOSTILE.to_vec()).prop_map(str::to_string),
            prop::sample::select(cities.to_vec()).prop_map(str::to_string),
            ".{0,12}"
        ],
    );
    runner
        .run(&strat, |(op, val)| {
            let value = if op == "in" { json!([val.clone(), "Goa"]) } else { json!(val.clone()) };
            let r = rt.block_on(c.call("objects.query", json!({"type": "customer", "where": [{"field": "city", "op": op, "value": value}], "limit": 1000})));
            let r = match r {
                Ok(r) => r,
                Err(e) => {
                    prop_assert_eq!(e.code, chausar_kernel::Code::InvalidInput, "{} {:?}: {:?}", op, val, e);
                    return Ok(());
                }
            };
            let want: usize = rows
                .iter()
                .filter(|(_, city, _)| match op {
                    "eq" => *city == val,
                    "ne" => *city != val,
                    "contains" => city.to_lowercase().contains(&val.to_lowercase()),
                    "gt" => city.as_str() > val.as_str(),
                    "lt" => city.as_str() < val.as_str(),
                    _ => *city == val || city == "Goa",
                })
                .count();
            prop_assert_eq!(r["total"].as_u64().unwrap() as usize, want, "{} {:?}", op, val);
            Ok(())
        })
        .unwrap();
    // Searching hostile text is safe too, and the table is still there.
    for h in HOSTILE {
        let r = rt.block_on(c.call("objects.query", json!({"type": "customer", "search": h})));
        assert!(r.is_ok() || r.unwrap_err().code == chausar_kernel::Code::InvalidInput);
    }
    // Field names are checked against the type, never spliced in.
    for f in ["city) OR 1=1 --", "fields", "x.y.z", "organisation.name'--"] {
        let e = rt
            .block_on(c.call(
                "objects.query",
                json!({"type": "customer", "where": [{"field": f, "op": "eq", "value": 1}]}),
            ))
            .unwrap_err();
        assert_eq!(e.code, chausar_kernel::Code::InvalidInput, "{f}");
    }
    let groups = rt.block_on(c.call("objects.query", json!({"type": "customer", "group_by": [{"field": "since", "bucket": "quarter"}], "measures": [{"fn": "count", "as": "n"}]}))).unwrap();
    let total: u64 = groups["groups"].as_array().unwrap().iter().map(|g| g["count"].as_u64().unwrap()).sum();
    assert_eq!(total, 60);
    let _: Value = rt.block_on(c.call("objects.query", json!({"type": "customer"}))).unwrap();
}
