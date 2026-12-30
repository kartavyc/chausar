//! Native turns still ask through policy. No global program home or project is needed.
#![cfg(any(target_os = "linux", target_os = "macos"))]
mod common;
use chausar_kernel::{Actor, Code, testkit};
use chausar_providers::{
    ProviderHub,
    testkit::{Scripted, answer, call},
};
use common::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::PathBuf,
};

fn digest(s: &str) -> String {
    hex::encode(Sha256::digest(s))
}
fn dirs(d: &Desk, t: &Value, v: &Value) -> [PathBuf; 2] {
    let base = d
        .home
        .root()
        .join("agent-skills")
        .join(digest(d.owner().workspace().unwrap()))
        .join(digest(&text(t, "agent_id")));
    ["codex", "claude"].map(|p| base.join(p).join("skills").join(digest(&text(v, "receipt"))))
}

async fn target(d: &Desk) -> Value {
    let s = d.ok("skills.save",json!({
        "skill_md":"---\nname: recap\ndescription: Review notes\nallowed-tools: [Bash]\nhooks: unsafe\n---\n\nCheck dates.",
        "files":[{"path":"scripts/example.sh","text":"example source"}],
        "origin":"market:skill/recap"
    })).await;
    json!({"skill_id":s["id"],"agent_id":d.lead().await["id"]})
}

async fn review(d: &Desk, t: &Value) -> Value {
    d.ok("skills.folders", t.clone()).await
}
fn change(t: &Value, v: &Value, on: bool) -> Value {
    json!({"target":t,"review":v["review"],"install":on})
}
async fn install(d: &Desk, t: &Value) -> Value {
    let result = d.ok("skills.set_folders", change(t, &review(d, t).await, true)).await;
    assert_eq!(result["intact"], true);
    result
}

#[tokio::test(flavor = "multi_thread")]
async fn draft_acceptance_assignment_version_and_owner_are_independent() {
    let d = Desk::new(Scripted::echo()).await;
    let agent = d.agent("Reva").await;
    let draft = d
        .ok(
            "skills.save",
            json!({"name":"follow","description":"Review","body":"Check dates.",
        "origin":"playbook:market:skill/follow:fixture"}),
        )
        .await;
    let skill = id(&draft);
    let t = json!({"agent_id":agent,"skill_id":skill});
    assert!(d.call("skills.folders", t.clone()).await.is_err());
    d.ok("skills.accept", json!({"id":skill,"version":1})).await;
    assert!(d.call("skills.folders", t.clone()).await.is_err());
    d.ok("agents.update", json!({"id":agent,"skills":[skill]})).await;
    let v = review(&d, &t).await;
    assert!(!d.home.root().join("agent-skills").exists());
    let other = id(&d.ok("workspaces.create", json!({"name":"Other","kind":"business"})).await);
    assert!(d.k.ctx(Actor::Owner, Some(&other)).call("skills.folders", t.clone()).await.is_err());
    assert!(d.owner().with_paired(true).call("skills.set_folders", change(&t, &v, true)).await.is_err());
    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        d.ok("agents.update", json!({"id":agent,"autonomy":level})).await;
        let actor = testkit::agent(&d.k, &agent);
        assert!(actor.call("skills.folders", t.clone()).await.is_err());
        assert!(actor.call("skills.set_folders", change(&t, &v, true)).await.is_err());
    }
    assert!(!d.home.root().join("agent-skills").exists());
    d.ok("skills.save", json!({"id":skill,"name":"follow","description":"Changed","body":"Another."})).await;
    assert_eq!(d.call("skills.set_folders", change(&t, &v, true)).await.unwrap_err().code, Code::Conflict);
    let v = install(&d, &t).await;
    d.ok("skills.rollback", json!({"id":skill,"version":1})).await;
    assert!(dirs(&d, &t, &v).iter().all(|dir| !dir.exists()));
    let old = review(&d, &t).await;
    assert!(old["receipt"].is_null());
    assert!(text(&old, "text").contains("Check dates."));
    let v = install(&d, &t).await;
    d.ok("agents.update", json!({"id":agent,"skills":["@none"]})).await;
    assert!(dirs(&d, &t, &v).iter().all(|dir| !dir.exists()));
    assert!(d.call("skills.set_folders", change(&t, &v, true)).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn both_native_turns_use_verified_text_and_ignore_edits() {
    for provider in ["codex", "claude"] {
        let brain =
            Scripted::replying(|_| vec![call("skills.read", json!({"name":"recap"})), answer("Read.")]);
        brain.with_unattributed_tool_steps();
        let hub = ProviderHub::empty();
        hub.add(provider, "Local fixture", brain.clone());
        let d = Desk::on(hub, brain).await;
        let t = target(&d).await;
        let v = install(&d, &t).await;
        let expected = "---\nname: recap\ndescription: \"Review notes\"\n---\n\nCheck dates.\n";
        assert_eq!(v["text"], expected);
        assert_eq!(v["sha256"], digest(expected));
        let pair = dirs(&d, &t, &v);
        for dir in &pair {
            assert_eq!(fs::read_dir(dir).unwrap().count(), 2);
            let path = dir.join("SKILL.md");
            assert_eq!(fs::read_to_string(&path).unwrap(), expected);
            assert_eq!(fs::metadata(path).unwrap().permissions().mode() & 0o777, 0o600);
            let receipt: Value =
                serde_json::from_slice(&fs::read(dir.join("receipt.json")).unwrap()).unwrap();
            assert_eq!(receipt["receipt"]["sha256"], v["sha256"]);
            assert_eq!(receipt["receipt"]["agent_id"], t["agent_id"]);
        }
        for event in ["folder_read", "folder_skipped"] {
            let chat = d.chat().await;
            let sent = d.say(&chat, "Check the dates.").await;
            d.until(&text(&sent, "run_id"), "done").await;
            let seen = d.brain.last().unwrap();
            assert!(seen.extra_dirs.is_empty());
            assert_eq!(seen.results[0].as_ref().unwrap()["text"], "Check dates.");
            assert!(d.k.db().read(|db|Ok(db.prepare("SELECT 1 FROM events WHERE kind=? AND data->>'$.provider'=? AND data->>'$.receipt'=?")?
                .exists([event,provider,&text(&v,"receipt")])?)).unwrap());
            fs::write(pair[0].join("SKILL.md"), "Changed.").unwrap();
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn interrupted_publication_repairs_to_new_owned_files_and_never_follows_links() {
    let d = Desk::new(Scripted::echo()).await;
    let t = target(&d).await;
    let root = d
        .home
        .root()
        .join("agent-skills")
        .join(digest(d.owner().workspace().unwrap()))
        .join(digest(&text(&t, "agent_id")));
    let elsewhere = d.home.root().join("unrelated");
    fs::create_dir(&elsewhere).unwrap();
    let mut build = fs::DirBuilder::new();
    use std::os::unix::fs::DirBuilderExt;
    build.recursive(true).mode(0o700).create(&root).unwrap();
    symlink(&elsewhere, root.join("claude")).unwrap();
    let before = review(&d, &t).await;
    assert!(d.call("skills.set_folders", change(&t, &before, true)).await.is_err());
    assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
    let d = d.restart().await;
    let partial = review(&d, &t).await;
    assert_eq!(partial["intact"], false);
    let [partial_dir, _] = dirs(&d, &t, &partial);
    assert!(partial_dir.join("SKILL.md").exists());
    fs::remove_file(root.join("claude")).unwrap();
    let v = install(&d, &t).await;
    assert!(!partial_dir.exists());
    let [first, second] = dirs(&d, &t, &v);
    let edited = first.join("SKILL.md");
    fs::write(&edited, "Owner edit.").unwrap();
    assert!(d.call("skills.set_folders", change(&t, &v, false)).await.is_err());
    let fixed = install(&d, &t).await;
    assert!(!second.exists());
    assert_eq!(fs::read_to_string(&edited).unwrap(), "Owner edit.");
    let [first, second] = dirs(&d, &t, &fixed);
    let extra = first.join("my-notes");
    fs::write(&extra, "Keep.").unwrap();
    fs::remove_file(second.join("SKILL.md")).unwrap();
    symlink(&extra, second.join("SKILL.md")).unwrap();
    let checked = review(&d, &t).await;
    assert_eq!(checked["intact"], false);
    d.ok("skills.set_folders", change(&t, &checked, false)).await;
    assert!(second.join("SKILL.md").is_symlink());
    assert_eq!(fs::read_to_string(extra).unwrap(), "Keep.");
    assert!(!first.join("SKILL.md").exists());
    assert!(review(&d, &t).await["receipt"].is_null());
}

#[tokio::test(flavor = "multi_thread")]
async fn disabled_storage_reinstall_and_package_removal_are_isolated() {
    let d = Desk::new(Scripted::echo()).await;
    let t = target(&d).await;
    let other = json!({"agent_id":d.agent("Other").await,"skill_id":t["skill_id"]});
    let v = install(&d, &t).await;
    assert!(d.call("skills.set_folders", change(&other, &v, true)).await.is_err());
    let b = install(&d, &other).await;
    let a_dirs = dirs(&d, &t, &v);
    let b_dirs = dirs(&d, &other, &b);
    d.ok("skills.switch", json!({"id":t["skill_id"],"on":false})).await;
    let off = review(&d, &t).await;
    assert_eq!(off["enabled"], false);
    assert!(d.call("skills.set_folders", change(&t, &off, true)).await.is_err());
    assert!(
        testkit::agent(&d.k, &text(&t, "agent_id"))
            .call("skills.read", json!({"name":"recap"}))
            .await
            .is_err()
    );
    d.ok("skills.set_folders", change(&t, &off, false)).await;
    assert!(a_dirs.iter().all(|dir| !dir.exists()));
    assert!(b_dirs.iter().all(|dir| dir.exists()));
    d.ok("skills.switch", json!({"id":t["skill_id"],"on":true})).await;
    assert_eq!(review(&d, &other).await["intact"], true);
    let new = install(&d, &t).await;
    assert_ne!(new["receipt"], v["receipt"]);
    d.ok("skills.remove", json!({"id":t["skill_id"]})).await;
    assert!(dirs(&d, &t, &new).iter().chain(&b_dirs).all(|dir| !dir.exists()));
}

#[tokio::test(flavor = "multi_thread")]
async fn same_version_redaction_invalidates_review_and_cleanup_respects_file_identity() {
    let d = Desk::new(Scripted::echo()).await;
    let s = d
        .ok(
            "skills.save",
            json!({
                "name":"minutes", "description":"Check dates", "body":"Check with Tara Finch before filing."
            }),
        )
        .await;
    let agent = d.agent("Reva").await;
    let t = json!({"skill_id":s["id"], "agent_id":agent});
    let before = review(&d, &t).await;
    let v = install(&d, &t).await;
    d.k.forget(
        "owner",
        &chausar_kernel::Forget {
            workspace_id: text(&s, "workspace_id"),
            record_id: "person_tara".into(),
            names: vec!["Tara Finch".into()],
            ..Default::default()
        },
    )
    .unwrap();
    let redacted = review(&d, &t).await;
    assert_eq!(before["version_id"], redacted["version_id"]);
    assert_ne!(before["sha256"], redacted["sha256"]);
    assert!(dirs(&d, &t, &v).iter().all(|dir| !dir.exists()));
    assert!(d.call("skills.set_folders", change(&t, &before, true)).await.is_err());
    let v = install(&d, &t).await;
    let [one, two] = dirs(&d, &t, &v);
    let file = one.join("SKILL.md");
    let copy = one.join("keep");
    fs::hard_link(&file, &copy).unwrap();
    let proof = two.join("receipt.json");
    fs::rename(&proof, two.join("original")).unwrap();
    fs::copy(two.join("original"), &proof).unwrap();
    assert_eq!(review(&d, &t).await["intact"], false);
    d.ok("agents.remove", json!({"id":agent})).await;
    assert!(file.exists() && copy.exists() && proof.exists());
    assert_eq!(fs::read_to_string(two.join("SKILL.md")).unwrap(), text(&redacted, "text"));
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_an_agent_removes_its_own_copies_only() {
    let d = Desk::new(Scripted::echo()).await;
    let t = target(&d).await;
    let other = json!({"agent_id": d.agent("Meera").await,"skill_id":t["skill_id"]});
    let first = install(&d, &t).await;
    let second = install(&d, &other).await;
    let preview = d.ok("agents.remove_preview", json!({"id":other["agent_id"]})).await;
    d.ok("agents.remove", json!({"id":other["agent_id"],"reviewed":preview["revision"]})).await;
    assert!(dirs(&d, &other, &second).iter().all(|dir| !dir.exists()));
    assert_eq!(review(&d, &t).await["receipt"], first["receipt"]);
    assert_eq!(review(&d, &t).await["intact"], true);
}
