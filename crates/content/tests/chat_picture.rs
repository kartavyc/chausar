mod support;

use chausar_content::ContentModule;
use chausar_files::{FilesModule, Store};
use chausar_kernel::{Actor, Autonomy, Code, Reach, Role, testkit};
use serde_json::json;
use support::{call, photo};

const OP: &str = "content.picture_copy";

#[tokio::test]
async fn a_picture_is_the_reviewed_revision_without_new_rights_or_extra_copies() {
    let k = testkit::kernel(vec![Box::new(FilesModule::default()), Box::new(ContentModule)]).await;
    let c = testkit::owner(&k);
    let ws = c.workspace().unwrap();
    let files = Store::new(k.clone());
    let path = "Attachments/shop.jpg";
    let write = |seed| files.write("owner", ws, path, &photo(94, 56, seed), Default::default()).unwrap();
    let sent = write(1);
    let _later = write(2);
    let latest = write(3);
    let request = json!({"file_id":sent.id, "version":sent.version,"sha256":sent.sha256,"shared":false,"library_workspace_id":ws});
    for (field, value) in [
        ("sha256", json!(latest.sha256)),
        ("version", json!(2)),
        ("version", json!(44)),
        ("library_workspace_id", json!("wrong")),
        ("shared", json!(true)),
    ] {
        let mut changed = request.clone();
        changed[field] = value;
        assert!(c.call(OP, changed).await.is_err(), "{field}");
    }
    assert!(k.ctx(Actor::Owner, Some("wrong")).call(OP, request.clone()).await.is_err());
    for (draft, why) in [(true, None), (false, Some("Not for use"))] {
        files.mark(ws, &sent.id, draft, &[], why).unwrap();
        assert!(c.call(OP, request.clone()).await.is_err());
    }
    files.mark(ws, &sent.id, false, &[], None).unwrap();
    let asset = call(&c, OP, request.clone()).await;
    assert_eq!(asset["duplicate"], false);
    assert_eq!(asset["asset"]["sha256"], sent.sha256);
    assert!(asset["asset"]["rights"]["licence"].is_null());
    assert_eq!(asset["asset"]["width"], 94);
    assert_eq!(files.get(ws, &sent.id).unwrap().sha256, latest.sha256);
    let again = call(&c, OP, request.clone()).await;
    assert_eq!(again["duplicate"], true);
    assert_eq!(again["asset"]["id"], asset["asset"]["id"]);
    files.remove("owner", ws, path).unwrap();
    assert!(c.call(OP, request).await.is_err());
}

struct Shared;
#[async_trait::async_trait]
impl chausar_kernel::Module for Shared {
    fn name(&self) -> &'static str {
        "shared"
    }
    fn register(&self, s: &mut chausar_kernel::Setup) {
        s.provide(std::sync::Arc::new(chausar_kernel::kernel::SharedWorkspace(|_, _, _| Ok(true))));
    }
}

#[tokio::test]
async fn shared_workspace_requires_deliberate_owner_choice_even_at_full_autonomy() {
    let k =
        testkit::kernel(vec![Box::new(FilesModule::default()), Box::new(ContentModule), Box::new(Shared)])
            .await;
    let c = testkit::owner(&k);
    let ws = c.workspace().unwrap();
    let files = Store::new(k.clone());
    let sent = files.write("owner", ws, "photo.jpg", &photo(42, 40, 9), Default::default()).unwrap();
    let mut request = json!({"file_id":sent.id, "version":sent.version,"sha256":sent.sha256,"shared":false,"library_workspace_id":ws});
    assert_eq!(c.call(OP, request.clone()).await.unwrap_err().code, Code::Conflict);
    request["shared"] = json!(true);
    let member = Actor::Person { device_id: "test".into(), role: Role::Viewer };
    assert!(k.ctx(member, Some(ws)).call(OP, request.clone()).await.is_err());
    assert_eq!(testkit::agent(&k, "helper").call(OP, request.clone()).await.unwrap_err().code, Code::Denied);
    for autonomy in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let actor = Actor::Workflow {
            workflow_id: "w".into(),
            run_id: "r".into(),
            step: None,
            reach: Some(Reach { autonomy, agents: vec![], tools: None, author: None }),
        };
        assert_eq!(k.ctx(actor, Some(ws)).call(OP, request.clone()).await.unwrap_err().code, Code::Denied);
    }
    let got = call(&c, OP, request).await;
    assert_eq!(got["duplicate"], false);
    let bad = files.write("owner", ws, "bad.png", b"pretend", Default::default()).unwrap();
    assert!(c.call(OP,json!({"file_id":bad.id,"version":bad.version,"sha256":bad.sha256,"shared":true,"library_workspace_id":ws})).await.is_err());
}
