//! Owner-selected models are local, bounded, and still checked against the catalogue.
use chausar_content::{ContentModule, tools};
use chausar_kernel::{Actor, Code, Role, testkit};
use serde_json::json;
use std::{fs, path::Path};

const ADD: &str = "content.tool_add_file";

#[tokio::test]
async fn only_the_owner_can_choose_a_local_tool_file() {
    let k = testkit::kernel(vec![Box::new(ContentModule)]).await;
    let ws = testkit::first_workspace(&k);
    // Even an invalid tool name must not get as far as a catalogue lookup.
    for actor in [
        Actor::Person { device_id: "member".into(), role: Role::Member },
        Actor::Person { device_id: "viewer".into(), role: Role::Viewer },
        testkit::agent(&k, "helper").actor,
    ] {
        let c = k.ctx(actor, Some(&ws));
        let e = c.call(ADD, json!({"name":"unknown","path":"unavailable"})).await.unwrap_err();
        assert_eq!(e.code, Code::Denied);
    }
}

#[tokio::test]
async fn refuses_non_files_wrong_sizes_and_unverified_copies_without_path_disclosure() {
    let k = testkit::kernel(vec![Box::new(ContentModule)]).await;
    let c = testkit::owner(&k);
    let dir = tempfile::tempdir().unwrap();
    let model = tools::catalogue().into_iter().find(|d| d.name == "model:u2netp").unwrap();
    let input = |p: &Path| json!({"name":model.name,"path":p});
    let path = dir.path().join("private-location.onnx");
    let size = model.size_bytes.unwrap();
    let file = fs::File::create(&path).unwrap();
    for n in [0, size - 1, size + 1, 1024 * 1024 * 1024] {
        file.set_len(n).unwrap();
        let e = c.call(ADD, input(&path)).await.unwrap_err();
        assert_eq!(e.code, Code::InvalidInput);
        assert!(!format!("{e:?}").contains("private-location"));
    }
    file.set_len(size).unwrap();
    drop(file);
    for p in [dir.path(), &dir.path().join("missing")] {
        assert_eq!(c.call(ADD, input(p)).await.unwrap_err().code, Code::InvalidInput);
    }
    #[cfg(unix)]
    {
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert_eq!(c.call(ADD, input(&link)).await.unwrap_err().code, Code::InvalidInput);
        let socket = dir.path().join("socket");
        let _listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        assert_eq!(c.call(ADD, input(&socket)).await.unwrap_err().code, Code::InvalidInput);
    }
    // A regular file of exactly the right size must still pass the pinned digest.
    let e = c.call(ADD, input(&path)).await.unwrap_err();
    assert_eq!(e.code, Code::Denied);
    assert!(e.message.contains("verified copy"));
    assert!(tools::installed(&k, &model.name).unwrap().is_none());
}

#[tokio::test]
async fn existing_verified_model_does_not_record_the_original_path() {
    let Some(model) = std::env::var_os("VOICE_LOCAL_MODEL") else {
        eprintln!("NOT RUN: set VOICE_LOCAL_MODEL to a verified local Whisper base model.");
        return;
    };
    let k = testkit::kernel(vec![Box::new(ContentModule)]).await;
    let c = testkit::owner(&k);
    let name = "model:whisper-base";
    let path = Path::new(&model);
    c.call(ADD, json!({"name":name,"path":path})).await.unwrap();
    let installed = tools::installed(&k, name).unwrap().unwrap();
    let licence = fs::read_to_string(installed.with_extension("LICENCE.txt")).unwrap();
    assert!(licence.contains("Source: File chosen by the owner"));
    assert!(!licence.contains(path.to_str().unwrap()));
    let source: String = k
        .db()
        .read(|db| Ok(db.query_row("SELECT source FROM content_tools WHERE name=?", [name], |r| r.get(0))?))
        .unwrap();
    assert_eq!(source, "File chosen by the owner");
}
