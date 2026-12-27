//! `careers.figures`, recalculated by hand: people by stage, how many went on from each stage (a
//! share only over ten people, with the counts behind it), people whose history does not start at
//! the beginning left out of the steps, and what each assistant of the service did and cost.
//!
//! The rows are written straight into the tables, so the numbers are known before the screen reads
//! them. `runs` and `agents` belong to the agents module, which these tests do not start: the test
//! makes the columns the count reads.

mod common;

use chausar_kernel::testkit;
use common::world;
use serde_json::{Value, json};

const T: i64 = 1_765_000_000_000;

#[tokio::test]
async fn the_figures_are_what_the_records_say() {
    let w = world().await;
    let ws = w.c.workspace().unwrap().to_string();
    w.k.db()
        .write(|tx| {
            let person = |id: &str, name: &str, state: &str, test: bool| {
                tx.execute(
                    "INSERT INTO careers_candidates(id,workspace_id,ref,name,state,stage_at,is_test,last_activity_at,created_at,updated_at)
                     VALUES(?,?,?,?,?,?,?,?,?,?)",
                    rusqlite::params![id, ws, id, name, state, T, test as i64, T, T, T],
                )
            };
            let step = |id: &str, from: Option<&str>, to: &str, at: i64| {
                tx.execute(
                    "INSERT INTO careers_stage_log(workspace_id,candidate_id,from_stage,to_stage,actor,at) VALUES(?,?,?,?,'owner',?)",
                    rusqlite::params![ws, id, from, to, T + at],
                )
            };
            // Twelve people from the start. All were picked, eleven agreed, four were onboarded, and
            // one of those went straight to an interview.
            for n in 1..=12 {
                let id = format!("cand_{n:02}");
                let state = match n {
                    1 => "interview",
                    2..=4 => "onboarded",
                    5..=11 => "opted_in",
                    _ => "closed",
                };
                person(&id, &format!("Person {n:02}"), state, false)?;
                step(&id, None, "picked", 1)?;
                if n <= 11 {
                    step(&id, Some("picked"), "opted_in", 2)?;
                }
                if n <= 4 {
                    step(&id, Some("opted_in"), "onboarded", 3)?;
                }
                if n == 1 {
                    step(&id, Some("onboarded"), "interview", 4)?;
                }
            }
            // Brought over with only the end of its history: left out of the steps.
            person("cand_13", "Person 13", "sent", false)?;
            step("cand_13", Some("drafting"), "sent", 1)?;
            // A test person is never counted.
            person("cand_test", "Test Person", "interview", true)?;
            step("cand_test", None, "picked", 1)?;
            step("cand_test", Some("picked"), "interview", 2)?;

            // Two assistants work in the service; a third does not.
            for a in ["agt_finder", "agt_writer"] {
                tx.execute(
                    "INSERT INTO careers_access(workspace_id,agent_id,mode,at) VALUES(?,?,'everyone',?)",
                    rusqlite::params![ws, a, T],
                )?;
            }
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS agents(id TEXT PRIMARY KEY, name TEXT NOT NULL);
                 CREATE TABLE IF NOT EXISTS runs(id TEXT PRIMARY KEY, workspace_id TEXT, agent_id TEXT, state TEXT, used TEXT);",
            )?;
            tx.execute("INSERT INTO agents(id,name) VALUES('agt_finder','Role finder')", [])?;
            for (id, agent, state, used, at) in [
                ("run_1", "agt_finder", "done", r#"{"cost_micros":1500}"#, ws.as_str()),
                ("run_2", "agt_finder", "failed", "{}", ws.as_str()),
                ("run_3", "agt_finder", "blocked", r#"{"cost_micros":2500}"#, ws.as_str()),
                ("run_4", "agt_other", "done", r#"{"cost_micros":9000}"#, ws.as_str()),
                ("run_5", "agt_finder", "done", r#"{"cost_micros":7000}"#, "ws_elsewhere"),
            ] {
                tx.execute(
                    "INSERT INTO runs(id,workspace_id,agent_id,state,used) VALUES(?,?,?,?,?)",
                    rusqlite::params![id, at, agent, state, used],
                )?;
            }
            let finder = r#"{"kind":"agent","agent_id":"agt_finder","run_id":"run_1"}"#;
            for (n, (state, actor)) in [
                ("done", finder),
                ("done", finder),
                ("declined", finder),
                ("expired", finder),
                ("pending", finder),
                ("declined", r#"{"kind":"owner"}"#),
            ]
            .into_iter()
            .enumerate()
            {
                tx.execute(
                    "INSERT INTO approvals(id,workspace_id,tool,title,summary,effect,input,facts,because,actor,digest,state,expires_at,created_at,updated_at)
                     VALUES(?,?,'careers.send','Send','Send an email','send','{}','{}','',?,?,?,?,?,?)",
                    rusqlite::params![format!("apr_{n}"), ws, actor, format!("d{n}"), state, T + 1, T, T],
                )?;
            }
            for (kind, micros) in [("model", 1000), ("model", 2000)] {
                tx.execute(
                    "INSERT INTO careers_costs(workspace_id,kind,micros,currency,source,at) VALUES(?,?,?,'INR','hermes',?)",
                    rusqlite::params![ws, kind, micros, T],
                )?;
            }
            Ok(())
        })
        .unwrap();

    let f = w.c.call("careers.figures", json!({})).await.unwrap();
    let names = |v: &Value| {
        v.as_array().unwrap().iter().map(|p| p["id"].as_str().unwrap().to_string()).collect::<Vec<_>>()
    };
    let count = |v: &Value| v.as_array().unwrap().len();

    // Now: live people by stage, in the order of the service. The closed one and the test one are out.
    let stages: Vec<(String, usize)> = f["stages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (s["stage"].as_str().unwrap().to_string(), count(&s["people"])))
        .collect();
    assert_eq!(
        stages,
        [("opted_in".into(), 7), ("onboarded".into(), 3), ("sent".into(), 1), ("interview".into(), 1)]
    );

    // Steps: 11 of 12 went on from picked (11 x 100 / 12 = 91.7, said 92); 4 of 11 from opted in
    // (36.4, said 36); 1 of 4 from onboarded, too few for a share; nobody reached a shortlist.
    let step = |n: usize| &f["steps"][n];
    assert_eq!((step(0)["from"].as_str().unwrap(), step(0)["to"].as_str().unwrap()), ("picked", "opted_in"));
    assert_eq!(
        (count(&step(0)["reached"]), count(&step(0)["went_on"]), step(0)["share"].as_i64()),
        (12, 11, Some(92))
    );
    assert_eq!(
        (count(&step(1)["reached"]), count(&step(1)["went_on"]), step(1)["share"].as_i64()),
        (11, 4, Some(36))
    );
    assert_eq!((count(&step(2)["reached"]), count(&step(2)["went_on"])), (4, 1));
    assert!(step(2)["share"].is_null(), "no share under ten people");
    assert_eq!(names(&step(2)["went_on"]), ["cand_01"], "every count names the people behind it");
    assert_eq!(count(&step(3)["reached"]), 0);
    assert_eq!(f["steps"].as_array().unwrap().len(), 6);
    assert_eq!(names(&f["without_history"]), ["cand_13"]);

    // The assistants: runs, failures and cost only from this workspace and only theirs; requests by
    // their state; the owner's own request is nobody's.
    let a = &f["assistants"][0];
    assert_eq!(a["name"], "Role finder");
    assert_eq!((a["runs"].as_i64(), a["runs_failed"].as_i64()), (Some(3), Some(2)));
    assert_eq!((a["cost_micros"].as_i64(), a["runs_without_cost"].as_i64()), (Some(4000), Some(1)));
    assert_eq!(
        [&a["asked"], &a["said_yes"], &a["refused"], &a["not_answered"], &a["waiting"]]
            .map(|x| x.as_i64().unwrap()),
        [5, 2, 1, 1, 1]
    );
    let b = &f["assistants"][1];
    assert_eq!(b["name"], "agt_writer", "without a name, its id");
    assert_eq!((b["runs"].as_i64(), b["asked"].as_i64()), (Some(0), Some(0)));
    assert!(b["cost_micros"].is_null(), "no run reported a cost: not known, not zero");
    assert_eq!(f["assistants"].as_array().unwrap().len(), 2);

    // What the old service spent, as it recorded it.
    assert_eq!(f["old_costs"], json!([{"kind": "model", "currency": "INR", "micros": 3000, "entries": 2}]));

    // People's names and what the assistants did are for the person at the screen only.
    assert!(testkit::agent(&w.k, "agt_finder").call("careers.figures", json!({})).await.is_err());
}
