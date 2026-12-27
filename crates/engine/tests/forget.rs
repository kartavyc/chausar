//! Forgetting a person across the whole engine. One invented person is written in through each
//! module's own operations, in every form the review asked for: capitals outside ASCII, a
//! Devanagari name, a first name that is also part of an ordinary word, a phone number written with
//! spaces, an address used as a JSON key, a Telegram account, a published sequence and a published
//! consent. After `privacy.forget`, every column of every table is searched. Anything left is named
//! with its module and table. Modules without a hook are listed; once there are none, anything left
//! fails the test. A bystander's text must not change.

mod common;

use chausar_kernel::{Actor, Kernel, testkit};
use common::*;
use serde_json::json;
use std::collections::BTreeMap;

/// Every way the person could still be in a row.
const NEEDLES: &[&str] = &[NAME, "Zéphyrine", "Ødegård", HINDI, EMAIL, SPACED, "9812345670", TELEGRAM];

/// Which module made each table, from the modules' own migrations; the rest is the kernel's.
fn owners() -> Vec<(String, &'static str)> {
    let mut out = vec![];
    for m in chausar_engine::modules() {
        for mig in m.migrations() {
            let sql = mig.sql.replace(['\n', '\t'], " ");
            let words: Vec<&str> = sql.split_whitespace().collect();
            for (i, w) in words.iter().enumerate() {
                if w.eq_ignore_ascii_case("TABLE")
                    && i > 0
                    && (words[i - 1].eq_ignore_ascii_case("CREATE")
                        || words[i - 1].eq_ignore_ascii_case("VIRTUAL"))
                {
                    let mut j = i + 1;
                    if words.get(j).is_some_and(|w| w.eq_ignore_ascii_case("IF")) {
                        j += 3;
                    }
                    if let Some(name) = words.get(j) {
                        let name = name.split('(').next().unwrap_or_default().trim_matches('"').to_string();
                        out.push((name, mig.module));
                    }
                }
            }
        }
    }
    out.sort_by_key(|(n, _)| std::cmp::Reverse(n.len()));
    out
}
fn module_of(owners: &[(String, &'static str)], table: &str) -> &'static str {
    owners
        .iter()
        .find(|(n, _)| table == n || table.strip_prefix(n.as_str()).is_some_and(|r| r.starts_with('_')))
        .map_or("kernel", |(_, m)| m)
}

/// `table.column (rows)` for every needle found, case and accents as written.
fn search(k: &Kernel) -> Vec<(String, String)> {
    k.db()
        .read(|c| {
            let tables: Vec<String> = c
                .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'")?
                .query_map([], |r| r.get(0))?
                .collect::<Result<_, _>>()?;
            let mut hits = vec![];
            for t in tables {
                let cols: Vec<String> = match c.prepare(&format!("SELECT name FROM pragma_table_info('{t}')"))
                {
                    Ok(mut s) => s.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?,
                    Err(_) => continue,
                };
                for col in cols {
                    let sql = format!("SELECT CAST(\"{col}\" AS TEXT) FROM \"{t}\"");
                    let Ok(mut s) = c.prepare(&sql) else { continue };
                    let vals: Vec<Option<String>> =
                        s.query_map([], |r| r.get(0))?.filter_map(Result::ok).collect();
                    for n in NEEDLES {
                        let lower = n.to_lowercase();
                        let found = vals
                            .iter()
                            .flatten()
                            .filter(|v| v.contains(n) || v.to_lowercase().contains(&lower))
                            .count();
                        if found > 0 {
                            hits.push((t.clone(), format!("{t}.{col} has \"{n}\" ({found})")));
                        }
                    }
                }
            }
            Ok(hits)
        })
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_person_leaves_every_module() {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let me = testkit::owner(&k);
    mailbox(&k);
    let mut w = Writer { c: &me, failed: vec![] };
    let Written { bystander, other, .. } = person(&mut w).await;
    assert!(w.failed.is_empty(), "these writes did not go in:\n{}", w.failed.join("\n"));
    // The search is real: every module written to holds the person before.
    let owners = owners();
    let before = search(&k);
    for m in [
        "business",
        "agents",
        "dashboards",
        "connect",
        "files",
        "content",
        "outreach",
        "careers",
        "workflows",
    ] {
        assert!(
            before.iter().any(|(t, _)| module_of(&owners, t) == m),
            "{m} does not hold the person before forgetting: {before:?}"
        );
    }

    let out = me
        .call("privacy.forget", json!({"subject": EMAIL}))
        .await
        .unwrap_or_else(|e| panic!("forget: {e:?}"));
    // Steps that were running may write once more; the kernel looks again when they have ended.
    testkit::eventually("the second look", || {
        let open = "SELECT count(*) FROM jobs WHERE kind='kernel.forget_again' AND state IN ('queued','running','waiting')";
        k.db().read(|c| Ok(c.query_row(open, [], |r| r.get::<_, i64>(0))? == 0)).unwrap()
    })
    .await;
    let not_covered: Vec<String> = out["not_covered"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect();

    let recognised = out["recognised"].to_string();
    assert!(recognised.contains(TELEGRAM), "the Telegram account is recognised as theirs: {recognised}");
    let mut left: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for (t, hit) in search(&k) {
        left.entry(module_of(&owners, &t)).or_default().push(hit);
    }
    let in_covered: Vec<String> = left
        .iter()
        .filter(|(m, _)| !not_covered.iter().any(|n| n == *m))
        .flat_map(|(m, hits)| hits.iter().map(move |h| format!("{m}: {h}")))
        .collect();
    println!("modules without a forget hook: {not_covered:?}");
    for (m, hits) in &left {
        println!("left in {m}: {hits:#?}");
    }
    assert!(in_covered.is_empty(), "left behind by modules that have a hook:\n{}", in_covered.join("\n"));
    assert!(
        !not_covered.is_empty() || left.is_empty(),
        "every module has a hook, yet something is left: {left:#?}"
    );

    // Nobody else changed.
    let ws = testkit::first_workspace(&k);
    let mem: String = k
        .db()
        .read(|c| {
            Ok(c.query_row(
                "SELECT text FROM memories WHERE id=?",
                [bystander["id"].as_str().unwrap_or_default()],
                |r| r.get(0),
            )?)
        })
        .unwrap_or_default();
    assert_eq!(mem, BYSTANDER, "a bystander's memory changed");
    let ann = k.ctx(Actor::Owner, Some(&ws)).call("objects.get", json!({"id": other["id"]})).await.unwrap();
    assert_eq!(ann["fields"]["name"], "Ann Kowalczyk");
    assert_eq!(ann["fields"]["email"], "kowalczyk@example.test");

    assert!(k.db().checkpoint().unwrap());
    let bytes = std::fs::read(k.db().path()).unwrap();
    for n in [EMAIL, NAME, TELEGRAM] {
        assert!(
            !bytes.windows(n.len()).any(|w| w == n.as_bytes()) || !not_covered.is_empty(),
            "{n} is in the file"
        );
    }
}
