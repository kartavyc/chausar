//! An extra folder is a grant to one existing directory, chosen by the owner.
use crate::common::{Desk, id};
use crate::{LEVELS, team::team};
use chausar_kernel::{Actor, Code, Role, testkit};
use chausar_providers::testkit::Scripted;
use serde_json::{Value, json};
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::symlink;

async fn saved(d: &Desk, agent: &str) -> Value {
    d.ok("agents.get", json!({"id": agent})).await["extra_dirs"].clone()
}

#[tokio::test]
async fn files_and_protected_paths_are_never_granted_even_in_a_mixed_list() {
    let d = Desk::new(Scripted::echo()).await;
    let outside = testkit::temp_home();
    let project = outside.dir("project").unwrap().canonicalize().unwrap();
    let file = project.join("notes");
    fs::write(&file, "local test").unwrap();
    let app = d.k.home().root().canonicalize().unwrap();
    let private = outside.dir("AppData/settings").unwrap();
    let agent = id(&d.ok("agents.create", json!({"name": "Mira", "extra_dirs": [project]})).await);
    let mut invalid = vec![
        file.clone(),
        project.join("missing"),
        "project".into(),
        project.join("../project"),
        project.ancestors().last().unwrap().to_path_buf(),
        app.clone(),
        app.parent().unwrap().to_path_buf(),
        d.k.home().dir("private").unwrap(),
        private.clone(),
    ];
    #[cfg(unix)]
    for (name, target) in [("file", file), ("home", app), ("settings", private)] {
        let link = outside.root().join(name);
        symlink(target, &link).unwrap();
        invalid.push(link);
    }
    for path in invalid {
        for (op, input) in [
            ("agents.create", json!({"name": "New", "skills": ["@none"], "extra_dirs": [project, path]})),
            ("agents.update", json!({"id": agent, "name": "Changed", "extra_dirs": [project, path]})),
        ] {
            let e = d.call(op, input).await.expect_err("the entire edit must fail");
            assert_eq!(e.code, Code::InvalidInput, "{op} {path:?}: {e:?}");
        }
    }
    let after = d.ok("agents.get", json!({"id": agent})).await;
    assert_eq!(after["name"], "Mira");
    assert_eq!(after["extra_dirs"], json!([project]));
    assert_eq!(d.ok("agents.list", json!({})).await.as_array().unwrap().len(), 2);
    fs::remove_dir_all(outside.root()).unwrap();
}

#[tokio::test]
async fn exactly_32_folders_are_allowed_and_the_33rd_rolls_back() {
    let d = Desk::new(Scripted::echo()).await;
    let outside = testkit::temp_home();
    let dirs: Vec<_> =
        (0..33).map(|n| outside.dir(&format!("project-{n}")).unwrap().canonicalize().unwrap()).collect();
    let first = &dirs[..32];
    let last = &dirs[1..];
    let new = d.ok("agents.create", json!({"name": "Mira", "extra_dirs": first})).await;
    assert_eq!(new["extra_dirs"], json!(first));
    let agent = id(&new);
    d.ok("agents.update", json!({"id": agent, "skills": ["@none"], "extra_dirs": last})).await;
    for (op, input) in [
        ("agents.create", json!({"name": "New", "extra_dirs": dirs})),
        ("agents.update", json!({"id": agent, "extra_dirs": dirs})),
    ] {
        assert_eq!(d.call(op, input).await.unwrap_err().code, Code::InvalidInput);
    }
    assert_eq!(saved(&d, &agent).await, json!(last));
    d.ok("agents.update", json!({"id": agent, "extra_dirs": []})).await;
    assert_eq!(saved(&d, &agent).await, json!([]));
    fs::remove_dir_all(outside.root()).unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn create_and_update_keep_the_chosen_directory_after_a_link_moves() {
    let d = Desk::new(Scripted::echo()).await;
    let outside = testkit::temp_home();
    let original = outside.dir("original").unwrap().canonicalize().unwrap();
    let other = outside.dir("other").unwrap().canonicalize().unwrap();
    let alias = outside.root().join("alias");
    symlink(&original, &alias).unwrap();
    let new = d.ok("agents.create", json!({"name": "Mira", "extra_dirs": [alias]})).await;
    let second = d.agent("Ravi").await;
    let edited = d.ok("agents.update", json!({"id": second, "extra_dirs": [alias]})).await;
    fs::remove_file(&alias).unwrap();
    symlink(&other, &alias).unwrap();
    let d = d.restart().await;
    for a in [new, edited] {
        assert_eq!(a["extra_dirs"], json!([original]));
        assert_eq!(saved(&d, &id(&a)).await, json!([original]));
        let copy = d.ok("agents.duplicate", json!({"id": a["id"]})).await;
        assert_eq!(copy["extra_dirs"], json!([original]));
    }
    // Even replacing the saved path itself must not silently grant its new target.
    fs::remove_dir(&original).unwrap();
    symlink(&other, &original).unwrap();
    for (op, input) in [
        ("agents.update", json!({"id": second, "pinned": true})),
        ("agents.duplicate", json!({"id": second})),
    ] {
        assert_eq!(d.call(op, input).await.unwrap_err().code, Code::Conflict);
    }
    assert_eq!(saved(&d, &second).await, json!([original]));
    d.ok("agents.update", json!({"id": second, "extra_dirs": []})).await;
    assert_eq!(saved(&d, &second).await, json!([]));
    fs::remove_dir_all(outside.root()).unwrap();
}

#[tokio::test]
async fn every_level_needs_owner_approval_for_a_real_folder() {
    let outside = testkit::temp_home();
    let project = outside.dir("project").unwrap().canonicalize().unwrap();
    for level in LEVELS {
        let t = team(level).await;
        let actor = crate::common::management::caller(&t.d, &t.bad).await;
        for (op, input) in [
            ("agents.update", json!({"id": t.bad, "extra_dirs": [project]})),
            ("agents.create", json!({"name": "New", "extra_dirs": [project]})),
        ] {
            for (via, args) in [(op, input.clone()), ("tools.call", json!({"name": op, "input": input}))] {
                let e = actor.call(via, args).await.expect_err("only a request");
                assert_eq!(e.code, Code::ApprovalRequired, "{level} {op} via {via}: {e:?}");
            }
            for role in [Role::Member, Role::Viewer] {
                let person = Actor::Person { device_id: "dev_1".into(), role };
                let ctx = t.d.k.ctx(person, Some(&testkit::first_workspace(&t.d.k)));
                assert_eq!(ctx.call(op, input.clone()).await.unwrap_err().code, Code::Denied);
            }
        }
        assert_eq!(saved(&t.d, &t.bad).await, json!([]), "{level}");
        assert_eq!(t.d.ok("agents.list", json!({})).await.as_array().unwrap().len(), 3);
        let pending = t.waiting().await;
        for op in ["agents.create", "agents.update"] {
            assert!(
                pending.iter().any(|a| a["tool"] == op && a["effect"] == "admin"),
                "{level}: {pending:?}"
            );
        }
    }
    fs::remove_dir_all(outside.root()).unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn approval_covers_the_real_target_and_a_changed_link_requires_review() {
    let t = team("autonomous").await;
    let outside = testkit::temp_home();
    let first = outside.dir("first").unwrap().canonicalize().unwrap();
    let next = outside.dir("next").unwrap().canonicalize().unwrap();
    let alias = outside.root().join("alias");
    symlink(&first, &alias).unwrap();
    let actor = crate::common::management::caller(&t.d, &t.bad).await;
    for (op, input) in [
        ("agents.create", json!({"name": "New", "extra_dirs": [alias]})),
        ("agents.update", json!({"id": t.bad, "extra_dirs": [alias]})),
    ] {
        assert_eq!(actor.call(op, input).await.unwrap_err().code, Code::ApprovalRequired);
    }
    let pending = t.waiting().await;
    assert_eq!(pending.len(), 2);
    fs::remove_file(&alias).unwrap();
    symlink(&next, &alias).unwrap();
    for a in &pending {
        let line = a["facts"]["shown"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["label"] == "Folders on this computer")
            .unwrap();
        assert!(line["text"].as_str().unwrap().ends_with(first.to_str().unwrap()));
        let yes = json!({"id": a["id"], "seen": a["facts"]["bound"], "approve": true});
        assert_eq!(t.d.call("approvals.answer", yes).await.unwrap_err().code, Code::Conflict);
    }
    assert_eq!(saved(&t.d, &t.bad).await, json!([]));
    assert_eq!(t.d.ok("agents.list", json!({})).await.as_array().unwrap().len(), 3);
    // The owner can still agree after seeing the new target.
    let reviewed = t.waiting().await;
    assert_eq!(reviewed.len(), 2);
    for a in reviewed {
        t.agree(&a).await;
        let done = t.d.ok("approvals.get", json!({"id": a["id"]})).await;
        assert_eq!(done["state"], "done", "{done}");
        assert_eq!(done["result"]["extra_dirs"], json!([next]));
    }
    assert_eq!(saved(&t.d, &t.bad).await, json!([next]));
    fs::remove_dir_all(outside.root()).unwrap();
}
