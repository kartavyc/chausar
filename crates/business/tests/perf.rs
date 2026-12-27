//! Query speed at 100,000 objects. Run with:
//! `cargo test -p chausar-business --release --test perf -- --ignored --nocapture`
//!
//! Recorded 2026-12-16, Apple silicon laptop, release build, 100,000 customers, 500 organisations,
//! 20,000 expenses (best of five):
//!   date range filter, count and first page          94 ms  (33,333 rows, covering index objx_since)
//!   text equality, sorted by an indexed date         118 ms
//!   filter through one relation                     332 ms
//!   full-text search                                  1 ms
//!   group 100,000 by month                          476 ms
//!   group 100,000 by state and city                 488 ms  (city is plain text: full scan)
//!   money per currency by month (20,000)            201 ms
//!   money by category with record ids               133 ms
//! Loading 120,500 objects through `objects::create` (validation, links, history, search) took 77 s.

use chausar_business::Business;
use chausar_business::objects::{self, Managed, NewObject, Source};
use chausar_kernel::testkit::{self, first_workspace, owner};
use serde_json::{Value, json};
use std::time::Instant;

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn hundred_thousand_objects() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let ws = first_workspace(&k);
    let c = owner(&k);
    let t = Instant::now();
    let orgs: Vec<String> = k
        .db()
        .write(|tx| {
            (0..500)
                .map(|n| {
                    objects::create(tx, &ws, NewObject { type_: "organisation".into(), fields: json!({"name": format!("Org {n}"), "city": (["Pune", "Goa", "Delhi", "Mumbai"][n % 4])}).as_object().unwrap().clone(), links: vec![], origin: None, state: None }, &Source::default(), Managed::No).map(|o| o.id)
                })
                .collect()
        })
        .unwrap();
    for batch in 0..10 {
        k.db()
            .write(|tx| {
                for i in 0..10_000usize {
                    let n = batch * 10_000 + i;
                    let f = json!({"name": format!("Customer {n} {}", (["alpha", "bravo", "charlie", "delta"][n % 4])), "email": format!("c{n}@example.test"),
                        "city": (["Pune", "Goa", "Delhi", "Mumbai", "Chennai"][n % 5]), "since": format!("202{}-{:02}-{:02}", 4 + n % 3, 1 + n % 12, 1 + n % 28),
                        "organisation": orgs[n % orgs.len()]});
                    objects::create(tx, &ws, NewObject { type_: "customer".into(), fields: f.as_object().unwrap().clone(), links: vec![], origin: None, state: None }, &Source::default(), Managed::No)?;
                }
                Ok(())
            })
            .unwrap();
    }
    k.db()
        .write(|tx| {
            for n in 0..20_000usize {
                let f = json!({"description": "Tools", "amount": {"minor": 1000 + n as i64, "currency": if n % 10 == 0 { "USD" } else { "INR" }}, "spent_on": format!("2026-{:02}-{:02}", 1 + n % 12, 1 + n % 28), "category": (["tools", "agents", "travel"][n % 3])});
                objects::create(tx, &ws, NewObject { type_: "expense".into(), fields: f.as_object().unwrap().clone(), links: vec![], origin: None, state: None }, &Source::default(), Managed::Yes)?;
            }
            Ok(())
        })
        .unwrap();
    eprintln!("loaded 120,500 objects in {:?}", t.elapsed());
    k.db().write(|tx| Ok(tx.execute_batch("ANALYZE")?)).unwrap();

    let cases: Vec<(&str, Value)> = vec![
        (
            "filter select-like date range, count",
            json!({"type": "customer", "where": [{"field": "since", "op": "gte", "value": "2026-01-01"}], "limit": 50}),
        ),
        (
            "filter text eq + sort by date, page 50",
            json!({"type": "customer", "where": [{"field": "city", "op": "eq", "value": "Goa"}], "sort": [{"field": "since", "dir": "desc"}], "limit": 50}),
        ),
        (
            "through one relation",
            json!({"type": "customer", "where": [{"field": "organisation.city", "op": "eq", "value": "Pune"}], "limit": 50}),
        ),
        ("full-text search", json!({"type": "customer", "search": "charlie 4242", "limit": 50})),
        (
            "group by month, count",
            json!({"type": "customer", "group_by": [{"field": "since", "bucket": "month"}], "measures": [{"fn": "count", "as": "n"}]}),
        ),
        (
            "group by state + city",
            json!({"type": "customer", "group_by": [{"field": "state"}, {"field": "city"}], "measures": [{"fn": "count", "as": "n"}]}),
        ),
        (
            "money sum per currency by month",
            json!({"type": "expense", "group_by": [{"field": "spent_on", "bucket": "month"}], "measures": [{"fn": "sum", "field": "amount", "as": "spent"}]}),
        ),
        (
            "money sum by category with ids",
            json!({"type": "expense", "group_by": [{"field": "category"}], "measures": [{"fn": "sum", "field": "amount", "as": "spent"}], "with_ids": true}),
        ),
    ];
    for (name, q) in cases {
        let _ = c.call("objects.query", q.clone()).await.unwrap();
        let mut best = u128::MAX;
        let mut total = 0;
        for _ in 0..5 {
            let t = Instant::now();
            let r = c.call("objects.query", q.clone()).await.unwrap();
            best = best.min(t.elapsed().as_micros());
            total = r["total"].as_u64().unwrap();
        }
        eprintln!("{name:42} {:>8.1} ms  (total {total})", best as f64 / 1000.0);
    }
    let plan: Vec<String> = k
        .db()
        .read(|c| {
            let mut q = c.prepare("EXPLAIN QUERY PLAN SELECT count(*) FROM objects WHERE workspace_id=?1 AND type='customer' AND json_extract(fields, '$.since') >= '2026-01-01'")?;
            Ok(q.query_map([&ws], |r| r.get::<_, String>(3))?.collect::<rusqlite::Result<_>>()?)
        })
        .unwrap();
    eprintln!("plan for a date filter: {plan:?}");
    assert!(plan.iter().any(|p| p.contains("objx_since")), "the date filter uses its expression index");
}
