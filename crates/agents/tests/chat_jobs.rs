//! Follow background work from the requesting chat, even after that turn ends.
mod common;
use chausar_kernel::{Actor, Role};
use chausar_providers::testkit::{Scripted, Step, answer, call};
use common::*;
use serde_json::{Value, json};

async fn list(d: &Desk, chat: &str) -> Value {
    d.ok("tasks.chat_jobs", json!({"id":chat})).await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_job_survives_new_turns_and_restart_without_sending_anything() {
    let d = Desk::new(Scripted::replying(|s| {
        if s.text().contains("Anything else?") {
            vec![answer("A later answer.")]
        } else {
            vec![answer(&"क".repeat(1500))]
        }
    }))
    .await;
    let chat = d.chat().await;
    let a = id(&d.lead().await);
    let job=d.ok("tasks.create",json!({"title":"Prepare material","brief":"Keep this private","agent_id":a,"about":{"type":"conversation","id":chat}})).await;
    d.until(&text(&job, "run_id"), "done").await;
    let first = list(&d, &chat).await;
    assert_eq!(first["completed"], 1);
    assert_eq!(first["attention"], 0);
    assert_eq!(first["active"], 0);
    let row = &first["jobs"][0];
    assert_eq!(row["result"], "क".repeat(900) + "…");
    assert_eq!(row["conversation_id"], job["conversation_id"]);
    assert_eq!(row["id"], job["id"]);
    assert!(!first.to_string().contains("Keep this private"));
    assert!(d.said(&chat).await.is_empty());
    d.until(&text(&d.say(&chat, "Anything else?").await, "run_id"), "done").await;
    let d = d.restart().await;
    assert_eq!(list(&d, &chat).await, first);
    assert_eq!(d.brain.seen().len(), 2);
    d.ok("tasks.update", json!({"id":job["id"],"event":"reopen"})).await;
    let after = list(&d, &chat).await;
    assert_eq!(after["completed"], 0);
    assert!(after["jobs"][0]["result"].is_null());
    assert_ne!(after["jobs"][0]["revision"], row["revision"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn direct_delegation_only_never_nested_jobs_even_with_a_forged_subject() {
    let d = Desk::new(Scripted::replying(|s| {
        let first = s.system.lines().next().unwrap_or_default();
        if first.contains("Asha") {
            vec![call("tasks.delegate", json!({"agent":"Ravi","title":"Private details"})), Step::Hang]
        } else if first.contains("Ravi") {
            vec![Step::Hang]
        } else {
            vec![
                call("tasks.delegate", json!({"agent":"Asha","title":"Build a brief"})),
                answer("Waiting for Asha."),
            ]
        }
    }))
    .await;
    d.agent("Asha").await;
    d.agent("Ravi").await;
    let chat = d.chat().await;
    let root = text(&d.say(&chat, "Prepare a brief").await, "run_id");
    d.turns(3).await;
    let page = list(&d, &chat).await;
    assert_eq!(page["active"], 1);
    assert_eq!(page["jobs"][0]["title"], "Build a brief");
    let other = d.chat().await;
    let inputs = json!({"ids":[chat, other, chat]});
    let summary = d.ok("tasks.chat_activity", inputs.clone()).await;
    assert_eq!(summary, json!([{"id":chat,"active":1,"attention":0,"completed":0,"recent":[]}]));
    assert!(d.call("tasks.chat_activity", json!({"ids":vec![chat.clone();201]})).await.is_err());
    assert_eq!(list(&d, &other).await["jobs"], json!([]));
    let agent = d.owner().with_actor(Actor::Agent { run_id: root.clone(), agent_id: id(&d.lead().await) });
    assert!(agent.call("tasks.chat_activity", inputs.clone()).await.is_err());
    assert!(agent.call("tasks.chat_jobs", json!({"id":chat})).await.is_err());
    assert!(d.call("tasks.chat_jobs", json!({"id":page["jobs"][0]["conversation_id"]})).await.is_err());
    d.k.db()
        .write(|tx| {
            tx.execute(
                "UPDATE tasks SET about=? WHERE title='Private details'",
                [json!({"type":"conversation","id":chat}).to_string()],
            )?;
            tx.execute(
                "UPDATE tasks SET about=? WHERE title='Build a brief'",
                [json!({"type":"conversation","id":other}).to_string()],
            )?;
            Ok(())
        })
        .unwrap();
    assert_eq!(list(&d, &chat).await["jobs"], json!([]));
    assert_eq!(list(&d, &other).await["jobs"], json!([]));
    assert_eq!(d.ok("tasks.chat_activity", inputs).await, json!([]));
    d.ok("runs.stop", json!({"id":root})).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn counts_and_filtered_paging_include_only_available_assigned_work() {
    let d = Desk::new(Scripted::echo()).await;
    let chat = d.chat().await;
    let a = id(&d.lead().await);
    let before = id(&d.ok("tasks.create", json!({"title":"First"})).await);
    let about = json!({"type":"conversation","id":chat});
    for n in 0..14 {
        d.ok(
            "tasks.create",
            json!({"title":format!("Research {n}"),"about":about,"agent_id":a,"depends_on":[before]}),
        )
        .await;
    }
    d.ok("tasks.create", json!({"title":"Checklist item","about":about})).await;
    let cancelled = d
        .ok("tasks.create", json!({"title":"Do not show","about":about,"agent_id":a,"depends_on":[before]}))
        .await;
    d.ok("tasks.update", json!({"id":cancelled["id"],"event":"cancel"})).await;
    let first = list(&d, &chat).await;
    assert_eq!(first["jobs"].as_array().unwrap().len(), 12);
    assert_eq!(first["active"], 14);
    assert_eq!(first["more"], true);
    let second = d.ok("tasks.chat_jobs", json!({"id":chat,"offset":12})).await;
    assert_eq!(second["jobs"].as_array().unwrap().len(), 2);
    assert_eq!(second["more"], false);
    assert!(!first.to_string().contains(&id(&second["jobs"][0])));
    let empty = d.ok("tasks.chat_jobs", json!({"id":chat,"focus":"completed"})).await;
    assert_eq!(empty["active"], 14);
    assert_eq!(empty["jobs"], json!([]));
    d.ok("tasks.update", json!({"id":before,"event":"cancel"})).await;
    let page = d.ok("tasks.chat_jobs", json!({"id":chat,"focus":"attention"})).await;
    assert_eq!(page["attention"], 14);
    assert_eq!(
        d.ok("tasks.chat_activity", json!({"ids":[chat]})).await,
        json!([{"id":chat,"active":0,"attention":14,"completed":0,"recent":[]}])
    );
    d.ok("conversations.archive", json!({"id":chat})).await;
    assert_eq!(d.ok("tasks.chat_activity", json!({"ids":[chat]})).await, json!([]));
    assert_eq!(page["active"], 0);
    assert!(page["jobs"][0]["problem"].as_str().unwrap().contains("First"));
    assert!(d.brain.seen().is_empty());
}

#[tokio::test]
async fn never_cross_a_workspace_or_revoked_grant_or_any_other_chat() {
    let d = Desk::new(Scripted::echo()).await;
    let chat = d.chat().await;
    let other = id(&d.ok("workspaces.create", json!({"name":"Other","kind":"business"})).await);
    assert!(d.k.ctx(Actor::Owner, Some(&other)).call("tasks.chat_jobs", json!({"id":chat})).await.is_err());
    let home = chausar_kernel::testkit::temp_home();
    let clock = chausar_kernel::Clock::manual(chausar_kernel::testkit::START);
    let k = chausar_kernel::testkit::open(
        home,
        clock,
        vec![Box::new(chausar_server::ServerModule::default()), Box::new(chausar_agents::Agents)],
    );
    let owner = chausar_kernel::testkit::owner(&k);
    let target = id(&owner.call("conversations.create", json!({})).await.unwrap());
    for role in [Role::Viewer, Role::Member] {
        let revoked = owner.clone().with_actor(Actor::Person { device_id: "revoked".into(), role });
        assert!(revoked.call("tasks.chat_activity", json!({"ids":[target]})).await.is_err());
        assert!(revoked.call("tasks.chat_jobs", json!({"id":target})).await.is_err());
    }
    d.ok("conversations.archive", json!({"id":chat})).await;
    assert!(d.call("tasks.chat_jobs", json!({"id":chat})).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn list_stamps_only_cover_the_latest_completed_page_and_never_load_a_result() {
    let d = Desk::new(Scripted::replying(|_| vec![answer("Confidential result")])).await;
    let chat = d.chat().await;
    let agent = id(&d.lead().await);
    let outside = d.chat().await;
    for i in 0..15 {
        let job = d
            .ok(
                "tasks.create",
                json!({"title":format!("Sensitive task {i}"),"agent_id":agent,
            "about":{"type":"conversation","id":if i==0{&outside}else{&chat}}}),
            )
            .await;
        d.until(&text(&job, "run_id"), "done").await;
    }
    let inputs = json!({"ids":[chat]});
    let summary = d.ok("tasks.chat_activity", inputs.clone()).await;
    let page = list(&d, &chat).await;
    let stamps: Vec<_> = page["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|j| json!({"id":j["id"],"revision":j["revision"]}))
        .collect();
    assert_eq!(stamps.len(), 12);
    assert_eq!(summary, json!([{"id":chat,"active":0,"attention":0,"completed":14,"recent":stamps}]));
    assert!(!summary.to_string().contains("Sensitive task"));
    assert!(!summary.to_string().contains("Confidential result"));
    let other = id(&d.ok("workspaces.create", json!({"name":"Other","kind":"business"})).await);
    assert_eq!(
        d.k.ctx(Actor::Owner, Some(&other)).call("tasks.chat_activity", inputs.clone()).await.unwrap(),
        json!([])
    );
    let job = &page["jobs"][0];
    d.ok("tasks.update", json!({"id":job["id"],"event":"reopen"})).await;
    let after = d.ok("tasks.chat_activity", inputs).await;
    assert_eq!(after[0]["completed"], 13);
    assert!(!after.to_string().contains(job["revision"].as_str().unwrap()));
}
