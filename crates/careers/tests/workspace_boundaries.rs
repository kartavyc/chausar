//! Careers records belong to the desk that created them.
mod common;

use chausar_kernel::{Actor, Autonomy, Code, Ctx, Role};
use common::{World, moves::desk, steady::start, world};
use serde_json::{Value, json};

async fn other_owner(w: &World) -> Ctx {
    let other = w.ok("workspaces.create", json!({"name":"Other desk", "kind":"business"})).await;
    w.k.ctx(Actor::Owner, Some(other["id"].as_str().unwrap()))
}

async fn absent(other: &Ctx, op: &str, input: &Value) {
    assert_eq!(other.call(op, input.clone()).await.unwrap_err().code, Code::NotFound, "{op}");
}

#[tokio::test(flavor = "multi_thread")]
async fn finishing_a_todo_checks_its_desk_and_the_agents_policy() {
    let w = world().await;
    let other = other_owner(&w).await;
    let id = w.person("Mira Roy", "+447700900161").await;
    w.opt_in(&id).await;
    w.calm().await;
    let tasks = w.todos("profile").await;
    let finish = json!({"id": tasks[0]["id"], "note":"Checked the profile."});
    absent(&other, "careers.todo_finish", &finish).await;
    w.ok("careers.access_save", json!({"agent_id":"agt_helper","everyone":true})).await;
    w.ok("careers.policy_save", json!({"text":"Answer within the day."})).await;
    let agent = w.at("run_unread", Autonomy::Autonomous);
    assert_eq!(
        agent.call("careers.todo_finish", finish.clone()).await.unwrap_err().code,
        Code::NotAllowedNow
    );
    assert_eq!(w.todos("profile").await, tasks);
    w.ok("careers.todo_finish", finish).await;
    assert!(w.todos("profile").await.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_todo_without_a_candidate_still_belongs_to_one_desk() {
    let w = world().await;
    let other = other_owner(&w).await;
    let id = w.person("Dev Shah", "+447700900162").await;
    w.opt_in(&id).await;
    w.calm().await;
    let todo = w.todos("profile").await.remove(0);
    // Use an open task to model work assigned to the workspace as a whole.
    w.c.write(|tx| {
        assert_eq!(
            tx.execute(
                "UPDATE careers_todos SET candidate_id=NULL WHERE id=?",
                [todo["id"].as_str().unwrap()]
            )?,
            1
        );
        Ok(())
    })
    .unwrap();
    let finish = json!({"id":todo["id"],"note":"Checked the desk."});
    absent(&other, "careers.todo_finish", &finish).await;
    assert_eq!(
        w.one::<i64>("SELECT count(*) FROM careers_todos WHERE candidate_id IS NULL AND state='open'"),
        1
    );
    w.ok("careers.todo_finish", finish).await;
    assert_eq!(
        w.one::<i64>("SELECT count(*) FROM careers_todos WHERE candidate_id IS NULL AND state='open'"),
        0
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn both_the_stranger_and_the_candidate_must_belong_to_the_desk() {
    let w = world().await;
    let other = other_owner(&w).await;
    let local = w.person("Neel Kapoor", "+447700900163").await;
    let away = other
        .call("careers.candidate_create", json!({"name":"Asha Sen","phone":"+447700900164"}))
        .await
        .unwrap();
    let erased = w.person("Ravi Roy", "+447700900165").await;
    w.ok("careers.candidate_erase", json!({"id":erased,"why":"He asked us to."})).await;
    w.calm().await;
    const NEW: &str = "+447700900166";
    w.hears(NEW, "Hello, Neel here. Is this still on?").await;
    let strangers = w.ok("careers.strangers", json!({})).await;
    let link = |candidate: &Value| json!({"id":strangers[0]["id"],"candidate_id":candidate});
    let op = "careers.stranger_is";
    absent(&other, op, &link(&away["id"])).await;
    absent(&w.c, op, &link(&away["id"])).await;
    w.no(op, link(&json!(erased))).await;
    assert_eq!(w.ok("careers.strangers", json!({})).await, strangers);
    assert_eq!(w.one::<i64>("SELECT count(*) FROM careers_candidates WHERE phone='+447700900164'"), 1);
    assert_eq!(w.one::<i64>("SELECT count(*) FROM careers_candidates WHERE phone='+447700900166'"), 0);
    assert!(!w.holding("447700900165").contains(&"careers_candidates".to_string()));
    w.ok(op, link(&json!(local))).await;
    assert_eq!(w.one::<String>("SELECT phone FROM careers_candidates WHERE name='Neel Kapoor'"), NEW);
    assert_eq!(w.ok("careers.strangers", json!({})).await, json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_companys_owner_can_lift_the_exclusion_and_roles_stay_local() {
    let w = world().await;
    let other = other_owner(&w).await;
    let p = w.ready("Ila Dutt", "+447700900167").await;
    let id = w.role("Product Manager", "Orbit Labs", "Bengaluru", 2).await;
    let role = json!({"id":id});
    absent(&other, "careers.role", &role).await;
    let detail = w.ok("careers.role", role).await;
    assert!(detail["text"].as_str().unwrap().contains("billing"));
    assert!(!detail["sightings"].as_array().unwrap().is_empty());

    let signal = w
        .ok(
            "careers.signal_add",
            json!({
                "company":"Orbit Labs", "company_domain":"orbitlabs.example", "kind":"layoffs",
                "summary":"Orbit Labs cut 80 jobs.", "on":"2025-12-06"
            }),
        )
        .await;
    assert_eq!(signal["avoided"], true);
    let allow = json!({"company_id":signal["company_id"], "why":"The hiring team was unaffected."});
    let op = "careers.company_allow";
    absent(&other, op, &allow).await;
    let member =
        w.k.ctx(Actor::Person { device_id: "desk".into(), role: Role::Member }, w.c.workspace().ok());
    assert!(member.call(op, allow.clone()).await.is_err());
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        assert_eq!(w.at("run", level).call(op, allow.clone()).await.unwrap_err().code, Code::Denied);
    }
    w.grades("strong", &p.led);
    let candidate = json!({"candidate_id":p.id});
    assert_eq!(w.ok("careers.match", candidate.clone()).await["found"], 0);
    w.ok(op, allow).await;
    assert_eq!(w.ok("careers.match", candidate).await["found"], 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_original_desk_can_read_or_stop_its_shadow_run() {
    let (w, _) = desk().await;
    let other = other_owner(&w).await;
    let (_copy, id) = start(&w).await;
    let show = json!({"id":id});
    let stop = json!({"id":id,"why":"Finished comparing."});
    let running = w.ok("careers.shadow", show.clone()).await;
    assert_eq!(running["state"], "running");
    absent(&other, "careers.shadow", &show).await;
    absent(&other, "careers.shadow_stop", &stop).await;
    assert_eq!(w.ok("careers.shadow", show.clone()).await, running);
    w.ok("careers.shadow_stop", stop).await;
    assert_eq!(w.ok("careers.shadow", show).await["state"], "stopped");
}

#[tokio::test(flavor = "multi_thread")]
async fn changing_or_reading_a_board_requires_its_original_workspace() {
    let w = world().await;
    let other = other_owner(&w).await;
    let source = w
        .ok(
            "careers.sources_add",
            json!({
                "company": "Orbit Labs", "company_domain": "orbitlabs.example",
                "url": "https://job-boards.greenhouse.io/orbitlabs"
            }),
        )
        .await;
    let id = json!({"id":source["id"]});
    absent(&other, "careers.sources_sweep", &id).await;
    absent(&other, "careers.sources_off", &id).await;
    assert_eq!(w.ok("careers.sources", json!({})).await, json!([source]));
    assert_eq!(w.one::<i64>("SELECT count(*) FROM careers_sweeps"), 0);
    let off = w.ok("careers.sources_off", id.clone()).await;
    absent(&other, "careers.sources_on", &id).await;
    assert_eq!(w.ok("careers.sources", json!({})).await, json!([off]));
    assert_eq!(w.ok("careers.sources_on", id).await["state"], "active");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_checked_folder_can_only_be_opened_and_applied_by_the_original_desk() {
    let (w, _) = desk().await;
    let other = other_owner(&w).await;
    let copies = common::hermes::Hermes::empty();
    let checked = common::moves::check(&w, &copies).await;
    let id = json!({"id":checked["id"]});
    absent(&other, "careers.import", &id).await;
    absent(&other, "careers.import_apply", &id).await;
    assert_eq!(w.ok("careers.import", id.clone()).await, checked);
    assert_eq!(w.one::<i64>("SELECT count(*) FROM jobs WHERE kind='careers.import'"), 0);
    w.ok("careers.import_apply", id.clone()).await;
    w.calm().await;
    assert_eq!(w.ok("careers.import", id).await["state"], "done");
    assert_eq!(other.call("careers.imports", json!({})).await.unwrap(), json!([]));
}
