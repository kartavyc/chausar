#![cfg(any(target_os = "linux", target_os = "macos"))]

mod common;

use chausar_agents::agent::{agent_dir, get};
use chausar_kernel::{Actor, Code};
use chausar_providers::testkit::{Scripted, Step, answer};
use common::{Desk, id};
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt, symlink},
    path::{Path, PathBuf},
};

const READ: &str = "agents.workspace_rules";
const SAVE: &str = "agents.save_workspace_rules";
const APPLY: &str = "agents.apply_workspace_rules";

async fn desk() -> Desk {
    Desk::new(Scripted::replying(|_| vec![answer("Okay")])).await
}

fn folder(d: &Desk, id: &str) -> PathBuf {
    let a = d.k.db().read(|db| get(db, id)).unwrap();
    agent_dir(d.k.home(), &a).unwrap()
}

fn write(path: &Path, text: &str) {
    fs::write(path, text).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
}

fn edit(agent: &str, before: &Value, text: &str) -> Value {
    json!({"id":agent,"expected":before["revision"],"text":text})
}

fn approve(agent: &str, before: &Value, instructions: &str) -> Value {
    json!({"id":agent,"expected":before["revision"],"expected_instructions":instructions})
}

#[tokio::test]
async fn rules_stay_on_disk_until_the_owner_applies_a_reviewed_version() {
    let d = desk().await;
    let agent = id(&d.lead().await);
    let initial = d.ok("agents.get", json!({"id":agent})).await;
    let directory = d
        .home
        .root()
        .canonicalize()
        .unwrap()
        .join("files")
        .join(initial["workspace_id"].as_str().unwrap())
        .join(initial["dir"].as_str().unwrap());
    let path = directory.join("AGENTS.md");
    let outside = chausar_kernel::testkit::temp_home();
    let project = outside.dir("project").unwrap().canonicalize().unwrap();
    let external_text = "Use the separate exhibition schedule.";
    let external_file = project.join("AGENTS.md");
    write(&external_file, external_text);
    d.ok("agents.update", json!({"id":agent,"extra_dirs":[project],"tools":["fixture.find"]})).await;
    let base = d.ok(READ, json!({"id":agent})).await;
    assert_eq!(base["name"], "AGENTS.md");
    assert_eq!(base["exists"], false);
    assert!(!path.exists());

    let initial = initial["instructions"].as_str().unwrap();
    let text = "Use the checked classroom schedule.";
    let saved = d.ok(SAVE, edit(&agent, &base, text)).await;
    assert_eq!(saved["text"], text);
    assert_eq!(fs::read_to_string(&path).unwrap(), text);
    let metadata = fs::metadata(&path).unwrap();
    assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
    assert_eq!(metadata.uid(), fs::metadata(&directory).unwrap().uid());
    assert_eq!(metadata.nlink(), 1);

    let d = d.restart().await;
    let chat = d.chat().await;
    let first = d.say(&chat, "What is next?").await;
    d.until(first["run_id"].as_str().unwrap(), "done").await;
    let turn = d.brain.last().unwrap();
    assert!(!turn.system.contains(text));
    assert!(!turn.system.contains(external_text));
    assert_eq!(turn.cwd, directory);
    assert_eq!(turn.extra_dirs, std::slice::from_ref(&project));
    assert_eq!(d.ok("agents.get", json!({"id":agent})).await["instructions"], initial);

    let applied = d.ok(APPLY, approve(&agent, &saved, initial)).await;
    assert_eq!(applied["instructions"], text);
    assert_eq!(applied["extra_dirs"], json!([project]));
    assert_eq!(applied["tools"], json!(["fixture.find"]));
    let second = d.say(&chat, "What should we check?").await;
    d.until(second["run_id"].as_str().unwrap(), "done").await;
    let turn = d.brain.last().unwrap();
    assert!(turn.system.contains(text));
    assert!(!turn.system.contains(external_text));
    assert!(turn.session.is_none());
    assert_eq!(turn.cwd, directory);
    assert_eq!(turn.extra_dirs, std::slice::from_ref(&project));

    write(&path, "Use the unchecked schedule.");
    let third = d.say(&chat, "What should we use?").await;
    d.until(third["run_id"].as_str().unwrap(), "done").await;
    let system = d.brain.last().unwrap().system;
    assert!(system.contains(text));
    assert!(!system.contains("Use the unchecked schedule."));

    let other = outside.dir("another-project").unwrap();
    assert_eq!(fs::read_to_string(&external_file).unwrap(), external_text);
    fs::remove_file(external_file).unwrap();
    fs::remove_dir(&project).unwrap();
    symlink(other, &project).unwrap();
    let changed = d.ok(READ, json!({"id":agent})).await;
    assert_eq!(d.call(APPLY, approve(&agent, &changed, text)).await.unwrap_err().code, Code::Conflict);
    let fourth = d.say(&chat, "Check today's schedule.").await;
    d.until(fourth["run_id"].as_str().unwrap(), "done").await;
    let turn = d.brain.last().unwrap();
    assert!(turn.system.contains(text));
    assert_eq!(turn.cwd, directory);
    assert!(turn.extra_dirs.is_empty());
    fs::remove_dir_all(outside.root()).unwrap();
}

#[tokio::test]
async fn the_editor_and_provider_turn_refuse_a_group_writable_workspace_component() {
    let d = desk().await;
    let agent = d.agent("Studio").await;
    let chat = id(&d.ok("conversations.create", json!({"agent_ids":[agent]})).await);
    let before = d.ok(READ, json!({"id":agent})).await;
    let dir = folder(&d, &agent);
    let parent = dir.parent().unwrap();
    let permissions = fs::metadata(parent).unwrap().permissions();
    fs::set_permissions(parent, fs::Permissions::from_mode(0o770)).unwrap();

    assert_eq!(d.call(READ, json!({"id":agent})).await.unwrap_err().code, Code::Denied);
    assert_eq!(
        d.call(SAVE, edit(&agent, &before, "Use the checked roster.")).await.unwrap_err().code,
        Code::Denied
    );
    let msg = d.say(&chat, "Check the roster.").await;
    let failed = d.until(msg["run_id"].as_str().unwrap(), "failed").await;
    assert_eq!(failed["error"]["code"], "denied");
    assert!(d.brain.seen().is_empty());
    assert!(!dir.join("AGENTS.md").exists());

    fs::set_permissions(parent, permissions).unwrap();
    assert_eq!(d.ok(READ, json!({"id":agent})).await, before);
    let msg = d.say(&chat, "Try the roster again.").await;
    d.until(msg["run_id"].as_str().unwrap(), "done").await;
    assert_eq!(d.brain.last().unwrap().cwd, dir);
}

#[tokio::test]
async fn applying_claude_md_replaces_the_provider_session_after_restart() {
    let d = desk().await;
    let agent = id(&d.lead().await);
    let chat = d.chat().await;
    let librarian = d.agent("Library").await;
    let library_chat = id(&d.ok("conversations.create", json!({"agent_ids":[librarian]})).await);
    let path = folder(&d, &agent).join("CLAUDE.md");
    let first = "Use the amber reading list.";
    let second = "Use the indigo reading list.";
    write(&path, first);
    let review = d.ok(READ, json!({"id":agent})).await;
    assert_eq!(review["name"], "CLAUDE.md");
    d.ok(APPLY, approve(&agent, &review, "")).await;

    let msg = d.say(&library_chat, "Find the library timetable.").await;
    d.until(msg["run_id"].as_str().unwrap(), "done").await;
    let msg = d.say(&chat, "Find the classroom timetable.").await;
    d.until(msg["run_id"].as_str().unwrap(), "done").await;

    let saved = d.ok(SAVE, edit(&agent, &review, second)).await;
    let d = d.restart().await;
    let msg = d.say(&chat, "Check tomorrow's classes.").await;
    d.until(msg["run_id"].as_str().unwrap(), "done").await;
    let turn = d.brain.last().unwrap();
    let previous = turn.session.expect("saving a draft keeps the provider session");
    assert!(turn.system.contains(first));
    assert!(!turn.system.contains(second));

    d.ok(APPLY, approve(&agent, &saved, first)).await;
    fs::write(path, [0xff]).unwrap();
    let d = d.restart().await;
    let msg = d.say(&chat, "Check Friday's classes.").await;
    d.until(msg["run_id"].as_str().unwrap(), "done").await;
    let turn = d.brain.last().unwrap();
    assert!(turn.session.is_none());
    assert_eq!(turn.system.matches(second).count(), 1);
    assert!(!turn.system.contains(first));
    assert!(turn.history.iter().any(|p| p.text.contains("Find the classroom timetable.")));
    assert!(!turn.history.iter().any(|p| p.text.contains("Find the library timetable.")));

    let d = d.restart().await;
    let msg = d.say(&chat, "Check next week's classes.").await;
    d.until(msg["run_id"].as_str().unwrap(), "done").await;
    let turn = d.brain.last().unwrap();
    assert_ne!(turn.session.expect("the replacement session survives restart"), previous);
    assert!(turn.system.contains(second));

    let msg = d.say(&library_chat, "Check the library hours.").await;
    d.until(msg["run_id"].as_str().unwrap(), "done").await;
    let turn = d.brain.last().unwrap();
    assert!(turn.session.is_some());
    assert!(!turn.system.contains(second));
}

#[tokio::test]
async fn an_in_flight_turn_cannot_mark_its_session_with_a_newly_applied_revision() {
    let d = desk().await;
    let agent = id(&d.lead().await);
    let chat = d.chat().await;
    let draft = "Use the checked workshop roster.";
    let absent = d.ok(READ, json!({"id":agent})).await;
    let review = d.ok(SAVE, edit(&agent, &absent, draft)).await;
    d.brain.then([Step::AwaitSteer, answer("Roster found.")]);
    let work = d.say(&chat, "Find the workshop roster.").await;
    let run = work["run_id"].as_str().unwrap();
    d.turns(1).await;
    assert!(!d.brain.last().unwrap().system.contains(draft));

    d.ok(APPLY, approve(&agent, &review, "")).await;
    let sent = d
        .ok("messages.send", json!({"conversation_id":chat,"text":"Check the spelling too.","mode":"steer"}))
        .await;
    assert_eq!(sent["run_id"], run);
    assert_eq!(sent["delivery"], "steered");
    d.until(run, "done").await;

    let msg = d.say(&chat, "Who is coming today?").await;
    d.until(msg["run_id"].as_str().unwrap(), "done").await;
    let turn = d.brain.last().unwrap();
    assert!(turn.session.is_none());
    assert!(turn.system.contains(draft));
    assert!(turn.history.iter().any(|p| p.text.contains("Roster found.")));
}

#[tokio::test]
async fn external_edits_survive_restart_and_stale_save_and_apply_conflict() {
    let d = desk().await;
    let agent = d.agent("Studio").await;
    let dir = folder(&d, &agent);
    let path = dir.join("CLAUDE.md");
    write(&path, "First.");
    let first = d.ok(READ, json!({"id":agent})).await;
    assert_eq!(first["name"], "CLAUDE.md");
    write(&path, "Changed elsewhere.");

    let d = d.restart().await;
    assert_eq!(d.call(SAVE, edit(&agent, &first, "My draft.")).await.unwrap_err().code, Code::Conflict);
    assert_eq!(d.call(APPLY, approve(&agent, &first, "")).await.unwrap_err().code, Code::Conflict);
    assert_eq!(fs::read_to_string(&path).unwrap(), "Changed elsewhere.");

    let current = d.ok(READ, json!({"id":agent})).await;
    let d = d.restart().await;
    assert_eq!(d.ok(READ, json!({"id":agent})).await, current);
    let saved = d.ok(SAVE, edit(&agent, &current, "Reviewed.")).await;
    assert_eq!(fs::read_to_string(&path).unwrap(), "Reviewed.");
    assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    assert!(!dir.join("AGENTS.md").exists());

    d.ok("agents.update", json!({"id":agent,"instructions":"A newer profile."})).await;
    assert_eq!(d.call(APPLY, approve(&agent, &saved, "")).await.unwrap_err().code, Code::Conflict);
    assert_eq!(d.ok("agents.get", json!({"id":agent})).await["instructions"], "A newer profile.");
}

#[tokio::test]
async fn the_preferred_filename_and_agent_are_part_of_each_review() {
    let d = desk().await;
    let agent = d.agent("Studio").await;
    let other = d.agent("Library").await;
    let dir = folder(&d, &agent);
    let fallback = dir.join("CLAUDE.md");
    let preferred = dir.join("AGENTS.md");
    let text = "Keep a list of verified orders.";
    write(&fallback, text);
    write(&folder(&d, &other).join("AGENTS.md"), text);
    let first = d.ok(READ, json!({"id":agent})).await;
    write(&preferred, text);
    let current = d.ok(READ, json!({"id":agent})).await;
    assert_eq!(current["name"], "AGENTS.md");
    for (target, review) in [(&agent, &first), (&other, &current)] {
        assert_eq!(d.call(SAVE, edit(target, review, "An edit.")).await.unwrap_err().code, Code::Conflict);
        assert_eq!(d.call(APPLY, approve(target, review, "")).await.unwrap_err().code, Code::Conflict);
    }
    let saved = d.ok(SAVE, edit(&agent, &current, "  \u{3000}Keep the original order.\n")).await;
    assert_eq!(saved["text"], "  \u{3000}Keep the original order.\n");
    assert_eq!(d.ok(APPLY, approve(&agent, &saved, "")).await["instructions"], "Keep the original order.");
    assert_eq!(fs::read_to_string(fallback).unwrap(), text);
    assert_eq!(d.ok("agents.get", json!({"id":other})).await["instructions"], "");
}

#[tokio::test]
async fn the_file_limit_is_in_utf8_bytes_and_invalid_text_does_not_replace_a_reviewed_file() {
    let d = desk().await;
    let agent = d.agent("Press").await;
    let path = folder(&d, &agent).join("AGENTS.md");
    let base = d.ok(READ, json!({"id":agent})).await;
    let limit = "é".repeat(32 * 1024);
    let saved = d.ok(SAVE, edit(&agent, &base, &limit)).await;
    for invalid in [format!("{limit}a"), "One\u{202e}two".into(), "One\0two".into()] {
        assert_eq!(d.call(SAVE, edit(&agent, &saved, &invalid)).await.unwrap_err().code, Code::InvalidInput);
        assert_eq!(d.ok(READ, json!({"id":agent})).await, saved);
    }
    fs::write(&path, [0xff]).unwrap();
    assert_eq!(d.call(READ, json!({"id":agent})).await.unwrap_err().code, Code::InvalidInput);
    assert_eq!(d.call(APPLY, approve(&agent, &saved, "")).await.unwrap_err().code, Code::InvalidInput);
    assert_eq!(d.ok("agents.get", json!({"id":agent})).await["instructions"], "");
}

#[tokio::test]
async fn wrong_scope_and_every_non_owner_autonomy_cannot_read_write_or_apply() {
    let d = desk().await;
    let agent = d.agent("Print room").await;
    let path = folder(&d, &agent).join("AGENTS.md");
    write(&path, "Read the page.");
    let seen = d.ok(READ, json!({"id":agent})).await;
    let ws = d.owner().workspace().unwrap().to_owned();
    let unrelated = id(&d.ok("workspaces.create", json!({"name":"Other room","kind":"business"})).await);
    for (op, input) in [
        (READ, json!({"id":agent})),
        (SAVE, edit(&agent, &seen, "Different words.")),
        (APPLY, approve(&agent, &seen, "")),
    ] {
        assert!(d.k.ctx(Actor::Owner, Some(&unrelated)).call(op, input.clone()).await.is_err());
        assert!(d.k.ctx(Actor::system("scheduler"), Some(&ws)).call(op, input.clone()).await.is_err());
        for autonomy in ["suggest", "prepare", "within_limits", "autonomous"] {
            d.ok("agents.update", json!({"id":agent,"autonomy":autonomy})).await;
            let actor = Actor::Agent { agent_id: agent.clone(), run_id: "run_fixture".into() };
            assert!(d.k.ctx(actor, Some(&ws)).call(op, input.clone()).await.is_err());
        }
    }
    assert_eq!(fs::read_to_string(&path).unwrap(), "Read the page.");
    assert_eq!(d.ok("agents.get", json!({"id":agent})).await["instructions"], "");
}

#[tokio::test]
async fn symlinks_hard_links_and_non_private_entries_never_open_or_replace() {
    let d = desk().await;
    let agent = d.agent("Dispatch").await;
    let dir = folder(&d, &agent);
    let path = dir.join("AGENTS.md");
    let outside = chausar_kernel::testkit::temp_home();
    fs::create_dir(outside.root()).unwrap();
    let other = outside.root().join("other.md");
    write(&other, "Keep this intact.");
    let initial = d.ok(READ, json!({"id":agent})).await;

    for symbolic in [true, false] {
        if symbolic {
            symlink(&other, &path).unwrap();
        } else {
            fs::hard_link(&other, &path).unwrap();
        }
        assert_eq!(d.call(READ, json!({"id":agent})).await.unwrap_err().code, Code::Denied);
        assert_eq!(d.call(SAVE, edit(&agent, &initial, "Overwrite.")).await.unwrap_err().code, Code::Denied);
        fs::remove_file(&path).unwrap();
        assert_eq!(fs::read_to_string(&other).unwrap(), "Keep this intact.");
    }

    write(&path, "Public by mistake.");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(d.call(READ, json!({"id":agent})).await.unwrap_err().code, Code::Denied);
    assert_eq!(d.call(SAVE, edit(&agent, &initial, "Overwrite.")).await.unwrap_err().code, Code::Denied);
    assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o644);
    fs::remove_file(&path).unwrap();

    fs::remove_dir_all(&dir).unwrap();
    symlink(outside.root(), &dir).unwrap();
    assert_eq!(d.call(READ, json!({"id":agent})).await.unwrap_err().code, Code::Denied);
    assert_eq!(d.call(SAVE, edit(&agent, &initial, "Redirect.")).await.unwrap_err().code, Code::Denied);
    assert!(!outside.root().join("AGENTS.md").exists());
    fs::remove_dir_all(outside.root()).unwrap();
}

#[tokio::test]
async fn missing_file_reviews_are_invalidated_by_creation_and_interrupted_saves_recover() {
    let d = desk().await;
    let agent = d.agent("Library").await;
    let dir = folder(&d, &agent);
    let absent = d.ok(READ, json!({"id":agent})).await;
    let path = dir.join("AGENTS.md");
    write(&path, "");
    assert_eq!(d.call(SAVE, edit(&agent, &absent, "My words.")).await.unwrap_err().code, Code::Conflict);
    assert_eq!(fs::read_to_string(&path).unwrap(), "");

    write(&path, "Before.");
    let old = d.ok(READ, json!({"id":agent})).await;
    let stage = dir.join(".chausar-rules");
    write(&stage.join("draft"), "An interrupted save.");
    fs::rename(&path, stage.join("AGENTS.md")).unwrap();

    let d = d.restart().await;
    assert_eq!(d.ok(READ, json!({"id":agent})).await, old);
    d.ok(SAVE, edit(&agent, &old, "Recovered.")).await;
    assert_eq!(fs::read_to_string(&path).unwrap(), "Recovered.");
    assert!(!stage.join("AGENTS.md").exists());
}

#[tokio::test]
async fn a_new_agent_never_inherits_retained_files_or_an_old_rules_draft() {
    let d = desk().await;
    let original = d.agent("Mira").await;
    let managed = folder(&d, &original);
    let draft = managed.join("AGENTS.md");
    write(&draft, "Use the private notes from the previous project.");
    let older = managed.parent().unwrap().join("MIRA 2");
    fs::create_dir(&older).unwrap();
    let link = managed.parent().unwrap().join("Mira 3");
    symlink(managed.join("missing"), &link).unwrap();
    d.ok("agents.update", json!({"id":original,"name":"Retiring Mira"})).await;
    d.ok("agents.remove", json!({"id":original})).await;
    let d = d.restart().await;
    let next = d.agent("Mira").await;
    assert_eq!(folder(&d, &next).file_name().unwrap(), "Mira 4");
    let blank = d.ok(READ, json!({"id":next})).await;
    assert_eq!(blank["exists"], false);
    d.ok(SAVE, edit(&next, &blank, "Use the new calendar.")).await;
    assert_eq!(fs::read_to_string(&draft).unwrap(), "Use the private notes from the previous project.");
    assert!(link.is_symlink());
    assert!(older.is_dir());
    d.k.shutdown().await;
}

#[tokio::test]
async fn an_agent_folder_parent_cannot_redirect_allocation() {
    let d = desk().await;
    let ws = d.owner().workspace().unwrap().to_string();
    let files = d.home.dir(&format!("files/{ws}")).unwrap();
    let outside = chausar_kernel::testkit::temp_home();
    symlink(outside.root(), files.join("Agents")).unwrap();
    assert_eq!(d.call("agents.create", json!({"name":"Mira"})).await.unwrap_err().code, Code::Denied);
    assert!(!outside.root().join("Mira").exists());
    d.k.shutdown().await;
}
