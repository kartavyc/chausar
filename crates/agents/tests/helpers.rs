//! A correction or stop for one helper must never address a sibling or new attempt.
mod common;
use chausar_kernel::{Actor, Code, Role};
use chausar_providers::testkit::{Scripted, Step, answer};
use common::*;
use serde_json::{Value, json};

async fn team() -> (Desk, String, String, Value, Value) {
    let d = Desk::new(Scripted::replying(|s| {
        let header = s.system.lines().next().unwrap_or_default();
        if header.contains("Asha") {
            return vec![Step::AwaitSteer, answer("Blue banner")];
        }
        if header.contains("Ravi") {
            return vec![Step::Hang];
        }
        if s.text().contains("Prepare for the launch") {
            return vec![
                Step::CallAll(vec![
                    ("tasks.delegate".into(), json!({"agent":"Asha","title":"Design a banner"})),
                    ("tasks.delegate".into(), json!({"agent":"Ravi","title":"Book a hall"})),
                ]),
                answer("Started."),
            ];
        }
        vec![answer("All done")]
    }))
    .await;
    let a = d.agent("Asha").await;
    let b = d.agent("Ravi").await;
    let c = d.chat().await;
    let root = text(&d.say(&c, "Prepare for the launch").await, "run_id");
    d.turns(3).await;
    let page = d.ok("runs.helpers", json!({"scope":"chat","id":c})).await;
    let group = page["groups"][0].as_array().unwrap();
    assert_eq!(group.len(), 3);
    assert_eq!(group[0]["id"], root);
    let find = |agent: &str| group.iter().find(|r| r["agent_id"] == agent).unwrap().clone();
    (d, root, c, find(&a), find(&b))
}

#[tokio::test(flavor = "multi_thread")]
async fn one_helper_hears_a_correction_and_the_other_stops_independently() {
    let (d, root, c, a, b) = team().await;
    let page = json!({"scope":"run","id":a["id"]});
    assert_eq!(d.ok("runs.helpers", page.clone()).await["groups"][0][0]["id"], root);
    assert_eq!(d.ok("runs.helpers", json!({"scope":"active","offset":0})).await["groups"][0][0]["id"], root);
    assert_eq!(a["can_guide"], true);
    let guide = json!({"id":a["id"],"expected_turn":a["turn"],"text":"Use blue."});
    let stale = json!({"id":a["id"],"expected_turn":99,"text":"Not for this attempt"});
    assert_eq!(d.call("runs.guide", stale).await.unwrap_err().code, Code::Conflict);
    d.ok("runs.stop", json!({"id":b["id"]})).await;
    assert_eq!(d.run(&id(&b)).await["state"], "stopped");
    assert_eq!(d.run(&id(&a)).await["state"], "working");
    let sent = d.ok("runs.guide", guide.clone()).await;
    assert_eq!(sent["run_id"], a["id"]);
    d.until(&id(&a), "done").await;
    let group = d.ok("runs.helpers", page).await;
    let row = group["groups"][0].as_array().unwrap().iter().find(|r| r["id"] == a["id"]).unwrap();
    assert_eq!(row["latest_message"], sent["message_id"]);
    assert_eq!(row["message_turn"], a["turn"]);
    assert_eq!(row["preview"], "Blue banner");
    assert_eq!(row["can_guide"], false);
    assert!(d.call("runs.guide", guide).await.is_err());
    assert_eq!(d.ok("messages.queue", json!({"conversation_id":a["conversation_id"]})).await, json!([]));
    let seen = d.brain.seen();
    let corrected: Vec<_> = seen.iter().filter(|s| !s.steered.is_empty()).collect();
    assert_eq!(corrected.len(), 1);
    assert_eq!(corrected[0].run_id, id(&a));
    assert_eq!(corrected[0].steered.len(), 1);
    assert!(format!("{:?}", corrected[0].steered).contains("Use blue"));
    assert!(!d.said(&c).await.join("").contains("Not for this attempt"));
}

#[tokio::test(flavor = "multi_thread")]
async fn no_guidance_from_readers_another_workspace_or_the_delegating_agent() {
    let (d, root, c, a, _) = team().await;
    let guide = json!({"id":a["id"],"expected_turn":a["turn"],"text":"Unwanted"});
    let ws = id(&d.ok("workspaces.create", json!({"name":"Separate shop","kind":"business"})).await);
    let other = d.k.ctx(Actor::Owner, Some(&ws));
    for scope in [json!({"scope":"run","id":a["id"]}), json!({"scope":"chat","id":c})] {
        assert!(other.call("runs.helpers", scope).await.is_err());
    }
    assert_eq!(
        other.call("runs.helpers", json!({"scope":"active","offset":0})).await.unwrap()["groups"],
        json!([])
    );
    assert!(other.call("runs.guide", guide.clone()).await.is_err());
    for role in [Role::Viewer, Role::Member] {
        let revoked = d.owner().with_actor(Actor::Person { device_id: "gone".into(), role });
        assert!(revoked.call("runs.guide", guide.clone()).await.is_err());
    }
    let lead = id(&d.lead().await);
    let actor = Actor::Agent { agent_id: lead.clone(), run_id: root.clone() };
    for autonomy in ["suggest", "prepare", "within_limits", "autonomous"] {
        d.ok("agents.update", json!({"id":lead,"autonomy":autonomy})).await;
        assert!(d.owner().with_actor(actor.clone()).call("runs.guide", guide.clone()).await.is_err());
    }
    assert_eq!(d.run(&id(&a)).await["state"], "working");
    d.ok("runs.stop", json!({"id":root})).await;
    assert!(d.call("runs.guide", guide).await.is_err());
    assert!(d.brain.seen().iter().all(|s| s.steered.is_empty()));
}
