//! A reviewed duplicate binds only the owner's chosen recurring prompts to a new agent.
//! There must be no window where a partial copy can be seen or a timer can fire.
use chausar_kernel::{Actor, Ctx, testkit};
use serde_json::{Value, json};

async fn get(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op} failed: {e:?}"))
}
async fn setup() -> (Ctx, Value) {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let c = k.ctx(Actor::Owner, Some(&testkit::first_workspace(&k)));
    let a = get(
        &c,
        "agents.create",
        json!({
           "name":"News", "skills":["@none"], "tools":["objects.query"],
           "instructions":"Read only", "plan_first":true, "browser_profile":"private-test"
        }),
    )
    .await;
    let source = get(&c, "agents.get", json!({"id":a["id"]})).await;
    (c, source)
}
async fn routine(c: &Ctx, action: Value, schedule: Value) -> Value {
    let r = get(
        c,
        "routines.save",
        json!({"title":"Watch","do":action, "schedule":schedule, "quiet":true, "catch_up":"skip"}),
    )
    .await;
    get(c, "routines.get", json!({"id":r["id"]})).await
}
fn request(a: &Value, rows: &[&Value]) -> Value {
    let mut input = json!({"id":a["id"],"expected":a["copy_revision"],"name":"Morning","check_ins":{}});
    for r in rows {
        input["check_ins"][r["id"].as_str().unwrap()] = r["revision"].clone();
    }
    input
}
async fn rejected(c: &Ctx, input: Value) {
    let before = get(c, "agents.list", json!({})).await;
    let routines = get(c, "routines.list", json!({})).await;
    assert!(c.call("agents.duplicate", input).await.is_err());
    assert_eq!(get(c, "agents.list", json!({})).await, before);
    assert_eq!(get(c, "routines.list", json!({})).await, routines);
}
#[tokio::test]
async fn copies_only_selected_prompts_paused_and_rejects_a_second_submission() {
    let (c, a) = setup().await;
    let first = routine(&c, json!({"agent_id":a["id"],"prompt":"Summarize"}), json!({"every":"1h"})).await;
    let _second =
        routine(&c, json!({"agent_id":a["id"],"prompt":"Something else"}), json!({"every":"2h"})).await;
    let input = request(&a, &[&first]);
    let (l, r) = tokio::join!(c.call("agents.duplicate", input.clone()), c.call("agents.duplicate", input));
    assert_ne!(l.is_ok(), r.is_ok(), "{l:?} {r:?}");
    let b = l.or(r).unwrap();
    assert_ne!(a["dir"], b["dir"]);
    assert_eq!(a["browser_profile"], "private-test");
    assert!(b["browser_profile"].is_null());
    let original = get(&c, "agents.get", json!({"id":a["id"]})).await;
    assert_eq!(original["browser_profile"], "private-test");
    for property in ["skills", "tools", "instructions", "plan_first"] {
        assert_eq!(a[property], b[property]);
    }
    let all = get(&c, "routines.list", json!({})).await;
    let rows = all.as_array().unwrap();
    assert_eq!(rows.len(), 3);
    let fresh = rows.iter().find(|r| r["do"]["agent_id"] == b["id"]).unwrap();
    assert_eq!(fresh["state"], "paused");
    assert_eq!(fresh["failures"], 0);
    for key in ["next_at", "last", "run_id"] {
        assert!(fresh[key].is_null());
    }
    for key in ["schedule", "quiet", "catch_up"] {
        assert_eq!(fresh[key], first[key]);
    }
    assert_eq!(fresh["do"]["prompt"], "Summarize");
    assert_eq!(get(&c, "routines.get", json!({"id":first["id"]})).await, first);
}
#[tokio::test]
async fn a_stale_prompt_access_or_archive_cancels_the_entire_copy() {
    let (c, a) = setup().await;
    let ok = routine(&c, json!({"agent_id":a["id"],"prompt":"Brief"}), json!({"every":"1h"})).await;
    let other = routine(&c, json!({"agent_id":a["id"],"prompt":"Digest"}), json!({"every":"4h"})).await;
    let input = request(&a, &[&ok, &other]);
    get(&c, "routines.pause", json!({"id":other["id"]})).await;
    rejected(&c, input.clone()).await;
    get(&c, "routines.remove", json!({"id":other["id"]})).await;
    rejected(&c, input).await;
    get(&c, "agents.update", json!({"id":a["id"],"tools":["files.list"]})).await;
    rejected(&c, request(&a, &[&ok])).await;
    get(&c, "agents.archive", json!({"id":a["id"]})).await;
    rejected(&c, json!({"id":a["id"]})).await;
    let archived = get(&c, "agents.get", json!({"id":a["id"]})).await;
    rejected(&c, request(&archived, &[])).await;
}
#[tokio::test]
async fn no_implicit_lead_or_single_run_or_chat_or_unguarded_selection() {
    let (c, a) = setup().await;
    let lead = routine(&c, json!({"prompt":"Report"}), json!({"every":"1h"})).await;
    let own = json!({"agent_id":a["id"],"prompt":"Check"});
    let once = routine(&c, own.clone(), json!({"at":"2026-01-06T15:00"})).await;
    let conversation =
        get(&c, "conversations.create", json!({"title":"Private notes","agent_ids":[a["id"]]})).await;
    let linked = routine(
        &c,
        json!({"agent_id":a["id"],"conversation_id":conversation["id"],"prompt":"Check"}),
        json!({"every":"1h"}),
    )
    .await;
    for source in [&lead, &once, &linked] {
        rejected(&c, request(&a, &[source])).await;
    }
    let recurring = routine(&c, own, json!({"every":"1h"})).await;
    let mut unreviewed = request(&a, &[&recurring]);
    unreviewed.as_object_mut().unwrap().remove("expected");
    rejected(&c, unreviewed).await;
    let b = get(&c, "agents.duplicate", json!({"id":a["id"]})).await;
    assert_eq!(b["name"], "News copy");
    assert_eq!(get(&c, "routines.list", json!({})).await.as_array().unwrap().len(), 4);
}

#[tokio::test]
async fn only_the_owner_can_copy_a_reviewed_check_and_only_inside_its_workspace() {
    use chausar_kernel::Role;
    let (c, a) = setup().await;
    let first = routine(&c, json!({"agent_id":a["id"],"prompt":"Summarize"}), json!({"every":"1h"})).await;
    let input = request(&a, &[&first]);
    let member =
        c.k.ctx(Actor::Person { device_id: "member".into(), role: Role::Member }, c.workspace().ok());
    assert!(member.call("agents.duplicate", input.clone()).await.is_err());
    let elsewhere = get(&c, "workspaces.create", json!({"name":"Elsewhere","kind":"business"})).await;
    let other = c.k.ctx(Actor::Owner, elsewhere["id"].as_str());
    rejected(&other, input).await;
    let lead = get(&other, "agents.lead", json!({})).await;
    let review = get(&other, "agents.get", json!({"id":lead["id"]})).await;
    rejected(&other, request(&review, &[&first])).await;
    let implicit = routine(&other, json!({"prompt":"Summarize"}), json!({"every":"1h"})).await;
    let copy = get(&other, "agents.duplicate", request(&review, &[&implicit])).await;
    assert_eq!(copy["lead"], false);
    let list = get(&other, "routines.list", json!({})).await;
    assert!(
        list.as_array().unwrap().iter().any(|r| r["state"] == "paused" && r["do"]["agent_id"] == copy["id"])
    );
}

async fn named_browser(c: &Ctx, a: &Value) -> Value {
    let profile = get(c, "browser.profile_create", json!({"name":"Desk"})).await;
    let id = &profile["id"];
    get(c, "browser.profile_agents", json!({"id":id,"agents":[a["id"]]})).await;
    get(c, "browser.profile_default_set", json!({"agent":a["id"],"choice":id,"expected":"shared"})).await;
    json!({"id":id,"name":"Desk"})
}

#[tokio::test]
async fn a_reviewed_copy_grants_only_the_named_default_and_keeps_other_grants_intact() {
    let (c, a) = setup().await;
    let profile = named_browser(&c, &a).await;
    let id = &profile["id"];
    let other = get(&c, "browser.profile_create", json!({"name":"Desk"})).await;
    get(&c, "browser.profile_agents", json!({"id":other["id"],"agents":[a["id"]]})).await;
    get(&c, "agents.update", json!({"id":a["id"],"hidden":true,"tools":["browser.*"]})).await;
    let a = get(&c, "agents.get", json!({"id":a["id"]})).await;
    assert_eq!(a["hidden"], true);
    let plain = get(&c, "agents.duplicate", json!({"id":a["id"]})).await;
    for p in get(&c, "browser.profiles", json!({})).await.as_array().unwrap() {
        assert_eq!(p["agents"], json!([a["id"]]));
    }
    assert_eq!(plain["hidden"], false);
    assert_eq!(get(&c, "browser.profile_default", json!({"agent":plain["id"]})).await["choice"], "shared");
    let mut input = request(&a, &[]);
    input["grant_browser_profile"] = profile.clone();
    // A grant made in another window during review must survive the copy.
    get(&c, "browser.profile_agents", json!({"id":id,"agents":[a["id"],plain["id"]]})).await;
    let copy = get(&c, "agents.duplicate", input).await;
    assert_eq!(copy["hidden"], false);
    assert!(copy["browser_profile"].is_null());
    let who = json!({"agent":copy["id"]});
    assert_eq!(get(&c, "browser.profile_default", who.clone()).await, json!({"choice":id,"available":true}));
    let list = get(&c, "browser.profiles", json!({})).await;
    let profiles = list.as_array().unwrap();
    assert_eq!(profiles.len(), 2);
    for p in profiles {
        assert_ne!(p["running"], true);
        let grants = p["agents"].as_array().unwrap();
        if &p["id"] == id {
            assert_eq!(grants.len(), 3);
            for agent in [&a, &plain, &copy] {
                assert!(grants.contains(&agent["id"]));
            }
        } else {
            assert_eq!(p["agents"], json!([a["id"]]));
        }
    }
    assert_eq!(get(&c, "browser.tabs", json!({})).await, json!([]));
    get(&c, "browser.profile_agents", json!({"id":id,"agents":[a["id"],plain["id"]]})).await;
    assert_eq!(get(&c, "browser.profile_default", who).await, json!({"choice":id,"available":false}));
}

#[tokio::test]
async fn stale_or_unauthorized_browser_choices_roll_back_the_agent_and_check_ins() {
    let (c, a) = setup().await;
    let profile = named_browser(&c, &a).await;
    let id = &profile["id"];
    let mut restricted = request(&a, &[]);
    restricted["grant_browser_profile"] = profile.clone();
    rejected(&c, restricted).await;
    get(&c, "agents.update", json!({"id":a["id"],"tools":["browser.open"]})).await;
    let a = get(&c, "agents.get", json!({"id":a["id"]})).await;
    let check = routine(&c, json!({"agent_id":a["id"],"prompt":"Brief"}), json!({"every":"1h"})).await;
    let mut input = request(&a, &[&check]);
    input["grant_browser_profile"] = profile.clone();
    rejected(&c, json!({"id":a["id"],"grant_browser_profile":profile})).await;
    let member = c.k.ctx(
        Actor::Person { device_id: "member".into(), role: chausar_kernel::Role::Member },
        c.workspace().ok(),
    );
    assert!(member.call("agents.duplicate", input.clone()).await.is_err());
    let caller = get(&c, "agents.create", json!({"name":"Requester"})).await;
    let agent = testkit::agent(&c.k, caller["id"].as_str().unwrap());
    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        get(&c, "agents.update", json!({"id":caller["id"],"autonomy":level})).await;
        assert_eq!(
            agent.call("agents.duplicate", input.clone()).await.unwrap_err().code,
            chausar_kernel::Code::Denied
        );
    }
    let set = |expected: &Value, choice: &Value| json!({"agent":a["id"],"expected":expected,"choice":choice});
    get(&c, "browser.profile_default_set", set(id, &json!("own"))).await;
    rejected(&c, input.clone()).await;
    let mut own = input.clone();
    own["grant_browser_profile"]["id"] = json!("own");
    rejected(&c, own).await;
    get(&c, "browser.profile_default_set", set(&json!("own"), id)).await;
    get(&c, "browser.profile_update", json!({"id":id,"name":"Other"})).await;
    rejected(&c, input.clone()).await;
    get(&c, "browser.profile_update", json!({"id":id,"name":"Desk"})).await;
    get(&c, "browser.profile_agents", json!({"id":id,"agents":[]})).await;
    rejected(&c, input.clone()).await;
    get(&c, "browser.profile_forget", json!({"id":id})).await;
    rejected(&c, input).await;
    assert_eq!(get(&c, "browser.profiles", json!({})).await, json!([]));
}
