mod common;

use chausar_kernel::{Actor, Code};
use chausar_providers::testkit::Scripted;
use common::{Desk, id};
use serde_json::json;

const CREATE: &str = "conversations.create";
const SETTINGS: &str = "conversations.channel";

#[tokio::test(flavor = "multi_thread")]
async fn optional_details_use_the_regular_channel_settings() {
    let d = Desk::new(Scripted::echo()).await;
    let lead = d.agent("Asha").await;
    let purpose = "क".repeat(280);
    let picture = "123456ff".repeat(96 * 96);
    for (details, expected) in [
        (json!({}), json!(["", null])),
        (json!({"purpose":purpose}), json!([purpose, null])),
        (json!({"picture":picture}), json!(["", picture])),
    ] {
        let mut input = json!({"title":"Paper workshop","kind":"group","agent_ids":[lead]});
        input.as_object_mut().unwrap().extend(details.as_object().unwrap().clone());
        let chat = d.ok(CREATE, input).await;
        let settings = d.ok(SETTINGS, json!({"id":id(&chat)})).await;
        assert_eq!(json!([settings["purpose"], settings["picture"]]), expected);
        assert_eq!(settings["folder"], "");
        assert_eq!(settings["quiet"], false);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn rejected_details_leave_no_conversation() {
    let d = Desk::new(Scripted::echo()).await;
    let lead = d.agent("Asha").await;
    let parent = id(&d.ok(CREATE, json!({"agent_ids":[lead]})).await);
    let before = d.ok("conversations.list", json!({})).await;
    for input in [
        json!({"kind":"group","agent_ids":[lead],"purpose":"A\nsecond line"}),
        json!({"kind":"group","agent_ids":[lead],"purpose":"क".repeat(281)}),
        json!({"kind":"group","agent_ids":[lead],"purpose":"Paper workshop","picture":"123456"}),
        json!({"kind":"group","agent_ids":[lead],"picture":"12345600".repeat(96 * 96)}),
        json!({"kind":"direct","agent_ids":[lead],"purpose":"Paper workshop"}),
        json!({"kind":"group","agent_ids":[lead],"parent_id":parent,"purpose":"Paper workshop"}),
        json!({"kind":"group","agent_ids":[lead],"origin":"history_import","purpose":"Paper workshop"}),
    ] {
        assert_eq!(d.call(CREATE, input).await.unwrap_err().code, Code::InvalidInput);
    }
    let system = d.owner().with_actor(Actor::system("test"));
    let group = json!({"kind":"group","agent_ids":[lead],"purpose":"Paper workshop"});
    assert_eq!(system.call(CREATE, group).await.unwrap_err().code, Code::NotFound);
    assert_eq!(d.ok("conversations.list", json!({})).await, before);
}
