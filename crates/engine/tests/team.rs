//! What the people who work with the owner may do, on the whole engine: their everyday work, and
//! nothing that decides what Chausar may do, what is charged or where things run. An operation that
//! is kept away from agents is the owner's alone until it says `for_team`.

use chausar_kernel::{Actor, Code, Effect, Role, testkit};
use serde_json::json;

#[tokio::test(flavor = "multi_thread")]
async fn a_member_does_everyday_work_and_the_owner_keeps_the_rest() {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let ws = testkit::first_workspace(&k);
    // Paired for this workspace, as the owner's screen does (`chausar_server::teammates`).
    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces) VALUES('dev_1','Phone','member','h',0,?)",
                [serde_json::to_string(&[&ws]).unwrap()],
            )?;
            Ok(())
        })
        .unwrap();
    let member = k.ctx(Actor::Person { device_id: "dev_1".into(), role: Role::Member }, Some(&ws));

    let team =
        ["messages.edit", "messages.queue_cancel", "outreach.approve", "inbox.mark_read", "workflows.answer"];
    for op in team {
        assert!(!k.ops().get(op).unwrap().owners_only(), "{op} is everyday work");
    }
    let kept: Vec<_> = k.ops().iter().filter(|o| o.owners_only()).map(|o| o.spec.name.clone()).collect();
    for op in [
        "settings.set",
        "careers.terms_set",
        "careers.cutover_start",
        "careers.cutover_enable",
        // Whoever holds the link answers as the candidate.
        "careers.page_link",
        "skills.switch",
        "browser.take",
    ] {
        assert!(kept.iter().any(|x| x == op), "{op} is for the owner");
    }
    // Refused at the door, whatever the input would have been, also behind the generic one.
    for op in &kept {
        for (door, input) in [(op.as_str(), json!({})), ("tools.call", json!({ "name": op, "input": {} }))] {
            let Err(e) = member.call(door, input).await else {
                panic!("a member may use {op} through {door}")
            };
            assert!(matches!(e.code, Code::Denied | Code::InvalidInput), "{op} through {door}: {e:?}");
        }
    }
    // Nothing that only the owner decides hides among the rest under a small effect.
    let open = k.ops().iter().filter(|o| o.spec.effect < Effect::Admin && !o.owners_only());
    for o in open.filter(|o| o.spec.effect > Effect::Fetch) {
        let name = &o.spec.name;
        let verb = name.split('.').next_back().unwrap_or_default();
        assert!(
            !["settings_save", "limits_save", "terms_set", "allowance_set", "pair_start", "revoke"]
                .contains(&verb),
            "{name} is open to a member"
        );
    }
}

#[tokio::test]
async fn every_new_room_has_its_own_lead_before_subscribers_even_start() {
    let k = testkit::open(testkit::temp_home(), chausar_kernel::Clock::System, chausar_engine::modules());
    let c = testkit::owner(&k);
    let single = c.call("workspaces.create", json!({"name":"Lessons","kind":"business"})).await.unwrap();
    let team=c.call("devices.team_create",json!({
        "id":"morning-1234","shared":{"name":"Shared room"},"first_name":"Asha","first":{"name":"Asha notes"},
        "second_name":"Mira","second":{"name":"Mira notes"}
    })).await.unwrap();
    let mut ids = std::collections::BTreeSet::new();
    for id in [&single["id"], &team["first_id"], &team["second_id"], &team["shared_id"]] {
        let ctx = k.ctx(Actor::Owner, Some(id.as_str().unwrap()));
        let agents = ctx.call("agents.list", json!({})).await.unwrap();
        assert_eq!(agents.as_array().unwrap().len(), 1);
        assert_eq!(agents[0]["lead"], true);
        assert_eq!(agents[0]["workspace_id"], *id);
        assert!(ids.insert(agents[0]["id"].as_str().unwrap().to_owned()));
        assert_eq!(ctx.call("agents.lead", json!({})).await.unwrap()["id"], agents[0]["id"]);
    }
    k.shutdown().await;
}
