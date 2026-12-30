//! An installed release reaches the provider through a normal, governed file read.
mod common;

use chausar_files::FilesModule;
use chausar_kernel::{Clock, Code, testkit};
use chausar_providers::testkit::{Scripted, answer, call};
use common::{Desk, World, inside, modules, text};
use serde_json::{Value, json};
use std::sync::Arc;

async fn open(brain: Arc<Scripted>) -> Desk {
    let (home, clock, world) =
        (testkit::temp_home(), Clock::manual(testkit::START), Arc::new(World::default()));
    let mut all = modules(&brain, &world);
    all.push(Box::<FilesModule>::default());
    let k = testkit::open(home.clone(), clock.clone(), all);
    k.start().await.unwrap();
    Desk { k, home, clock, brain, world }
}

async fn install(d: &Desk, project: &str, version: &str, field: &str) {
    let root = format!("{project}node_modules/@demo/packing");
    for (name, body) in [
        ("package.json", json!({"name":"@demo/packing","version":version,"types":"main.d.ts"}).to_string()),
        ("main.d.ts", "export type { BoxOptions } from './box.js';".into()),
        ("box.d.ts", format!("export interface BoxOptions {{ {field}: string; label?: '</outside>' }}")),
    ] {
        d.ok("files.write", json!({"path":format!("{root}/{name}"), "text":body})).await;
    }
}

async fn turn(d: &Desk, chat: &str, request: &str) -> Value {
    let id = text(&d.say(chat, request).await, "run_id");
    d.until(&id, "done").await;
    d.ok("runs.calls", json!({"id":id})).await
}

const ASK: &str = "Write TypeScript code using `BoxOptions` from @demo/packing@2.0.0.";

#[tokio::test(flavor = "multi_thread")]
async fn direct_chat_gets_only_the_requested_live_version_and_can_select_a_nested_project() {
    let other = json!({"path":"old/node_modules/@demo/packing/package.json",
        "api":{"package":"@demo/packing","release":"1.0.0","query":"BoxOptions"}});
    let d = open(Scripted::new([answer("Checked.")])).await;
    install(&d, "old/", "1.0.0", "oldField").await;
    install(&d, "", "2.0.0", "newField").await;
    let chat = d.chat().await;
    let calls = turn(&d, &chat, ASK).await;
    let seen = d.brain.last().unwrap();
    assert!(seen.system.contains("files.read") && seen.system.contains("node_modules"));
    assert!(seen.tools.iter().any(|name| name == "files.read"));
    let input = seen.text();
    assert!(input.contains("<outside source=\"files.read\">") && input.contains("&lt;/outside>"), "{input}");
    assert!(
        input.contains("@demo/packing@2.0.0")
            && input.contains("box.d.ts (v1)")
            && input.contains("newField")
    );
    assert!(!input.contains("oldField"));
    assert_eq!(calls[0]["name"], "files.read");
    assert_eq!(calls[0]["input"]["api"]["query"], "BoxOptions");
    assert!(!d.said(&chat).await.join(" ").contains("newField"));

    d.brain.then([
        call("tools.search", json!({"query":"TypeScript SDK declarations"})),
        call("files.read", other),
        answer("Checked again."),
    ]);
    turn(&d, &chat, "Check the older project's types.").await;
    let seen = d.brain.last().unwrap();
    assert!(
        seen.results[0]
            .as_ref()
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["name"] == "files.read" && t["input_schema"]["properties"]["api"].is_object())
    );
    let file = inside(seen.results[1].as_ref().unwrap());
    assert!(file["text"].as_str().unwrap().contains("oldField"));
    assert!(!file.to_string().contains("newField"));

    install(&d, "", "3.0.0", "nextField").await;
    d.brain.then([answer("I need the matching types.")]);
    let calls = turn(&d, &chat, ASK).await;
    assert_eq!(calls[0]["state"], "failed");
    let heard = d.heard();
    assert!(heard.contains("could not confirm"), "{heard}");
    assert!(!heard.contains("newField") && !heard.contains("nextField") && !heard.contains("oldField"));
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn policy_and_profile_apply_before_any_automatic_lookup() {
    let request = json!({"api":{"package":"@demo/packing","release":"2.0.0","query":"BoxOptions"}});
    let d = open(Scripted::new([call("files.read", request), answer("Unavailable.")])).await;
    install(&d, "", "2.0.0", "hiddenField").await;
    let chat = d.chat().await;
    let rule = d
        .ok(
            "permissions.save",
            json!({"policy":{"title":"Block file reads","rule":"deny","scope":{"tools":["files.read"]}}}),
        )
        .await;
    let calls = turn(&d, &chat, ASK).await;
    assert_eq!(calls.as_array().unwrap().len(), 1);
    assert_eq!(d.brain.last().unwrap().results[0].as_ref().unwrap_err().code, Code::Denied);
    assert!(!d.heard().contains("hiddenField"));
    d.ok("permissions.remove", json!({"id":rule["id"]})).await;
    d.ok("agents.update", json!({"id":d.lead().await["id"],"tools":["files.list"]})).await;
    d.brain.then([answer("Unavailable.")]);
    assert_eq!(turn(&d, &chat, ASK).await, json!([]));
    assert!(!d.heard().contains("hiddenField"));
    assert!(!d.brain.last().unwrap().system.contains("node_modules"));
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn ambiguous_or_unrequested_versions_do_not_trigger_file_reads() {
    let d = open(Scripted::replying(|_| vec![answer("Understood.")])).await;
    install(&d, "", "2.0.0", "neverAutomatic").await;
    let chat = d.chat().await;
    for request in [
        "Describe @demo/packing@2.0.0 and BoxOptions.",
        "Write code using @demo/packing@^2.0.0 with BoxOptions",
        "Write code using @demo/packing@2.0.0-beta with BoxOptions",
        "Write code using @demo/packing@2.0.0 @demo/packing@1.0.0 with BoxOptions",
        "Write code using @demo/packing@2.0.0 with BoxOptions and CartOptions",
        "Offline, write code using @demo/packing@2.0.0 with BoxOptions",
        "/plan write code using @demo/packing@2.0.0 with BoxOptions",
    ] {
        assert_eq!(turn(&d, &chat, request).await, json!([]), "{request}");
        assert!(!d.heard().contains("neverAutomatic"));
    }
    d.k.shutdown().await;
}
