use super::*;
use std::fs;
use tempfile::tempdir;

const PARTS: [&str; 4] = ["files", "test-workspace", "Agents", "प्रेस"];

#[test]
fn creates_private_rules_and_rejects_stale_text_or_directory_after_reopen() {
    let home = tempdir().unwrap();
    let root = home.path();
    let dir = root.join(PARTS.join("/"));
    let path = dir.join(NAMES[0]);
    let absent = read(root, PARTS).unwrap();
    assert!(!absent.exists);
    assert!(!path.exists());
    let first = save(root, PARTS, &absent.revision, "First.\r\n").unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), first.text);
    security::check(&File::open(&path).unwrap(), false).unwrap();
    assert_eq!(read(root, PARTS).unwrap().revision, first.revision);
    let second = save(root, PARTS, &first.revision, "Second.").unwrap();
    assert_ne!(first.revision, second.revision);
    assert_eq!(save(root, PARTS, &first.revision, "Stale.").unwrap_err().code, Code::Conflict);
    assert_eq!(fs::read_to_string(&path).unwrap(), "Second.");
    fs::write(&path, "External.").unwrap();
    assert_eq!(save(root, PARTS, &second.revision, "Stale.").unwrap_err().code, Code::Conflict);
    assert_eq!(fs::read_to_string(&path).unwrap(), "External.");
    fs::rename(&dir, dir.with_file_name("Retired")).unwrap();
    assert_eq!(save(root, PARTS, &absent.revision, "Stale.").unwrap_err().code, Code::Conflict);
    assert!(!path.exists());
}

#[test]
fn fallback_survives_interrupted_publication_and_loses_priority_to_agents_md() {
    let home = tempdir().unwrap();
    let root = home.path();
    let dir = root.join(PARTS.join("/"));
    let absent = read(root, PARTS).unwrap();
    let first = save(root, PARTS, &absent.revision, "Original.").unwrap();
    fs::rename(dir.join(NAMES[0]), dir.join(NAMES[1])).unwrap();
    let fallback = read(root, PARTS).unwrap();
    assert_eq!(fallback.name, NAMES[1]);
    assert_ne!(fallback.revision, first.revision);
    fs::rename(dir.join(NAMES[1]), dir.join(STAGE).join(NAMES[1])).unwrap();
    assert_eq!(read(root, PARTS).unwrap().revision, fallback.revision);
    let next = save(root, PARTS, &fallback.revision, "Reviewed.").unwrap();
    assert_eq!(fs::read_to_string(dir.join(NAMES[1])).unwrap(), "Reviewed.");
    let workspace = Workspace::open(root, PARTS, false).unwrap();
    drop(write_private(&workspace.dir, NAMES[0], "Preferred.").unwrap());
    drop(workspace);
    assert_eq!(read(root, PARTS).unwrap().name, NAMES[0]);
    assert_eq!(save(root, PARTS, &next.revision, "Stale.").unwrap_err().code, Code::Conflict);
}

#[test]
fn no_replace_and_exclusive_handles_protect_competing_edits() {
    let home = tempdir().unwrap();
    let root = home.path();
    let workspace = Workspace::open(root, PARTS, true).unwrap();
    let stage = workspace.stage.as_ref().unwrap();
    let draft = write_private(stage, NEW, "Draft.").unwrap();
    drop(write_private(&workspace.dir, NAMES[0], "Someone else.").unwrap());
    assert!(rename(&draft, &workspace.dir, NAMES[0]).is_err());
    assert_eq!(read(root, PARTS).unwrap_err().code, Code::Conflict);
    let dir = root.join(PARTS.join("/"));
    assert!(fs::rename(&dir, dir.with_file_name("Replacement")).is_err());
    assert_eq!(fs::read_to_string(dir.join(NAMES[0])).unwrap(), "Someone else.");
    drop(draft);
    drop(workspace);
    let seen = read(root, PARTS).unwrap();
    let held = File::open(dir.join(NAMES[0])).unwrap();
    assert_eq!(save(root, PARTS, &seen.revision, "Later.").unwrap_err().code, Code::Conflict);
    drop(held);
    assert_eq!(read(root, PARTS).unwrap().revision, seen.revision);
}

#[test]
fn inherited_permissions_hard_links_and_invalid_components_fail_closed() {
    let home = tempdir().unwrap();
    let root = home.path();
    for bad in ["", ".", "..", "A:B", "D:", "a/b", "a\\b", "A.", "A ", "CON", "Lpt1.md", "SHORT~1"] {
        assert_eq!(read(root, ["files", "workspace", "Agents", bad]).unwrap_err().code, Code::Denied);
    }
    let dir = root.join(PARTS.join("/"));
    let path = dir.join(NAMES[0]);
    let absent = read(root, PARTS).unwrap();
    fs::write(&path, "Inherited.").unwrap();
    assert_eq!(read(root, PARTS).unwrap_err().code, Code::Denied);
    assert_eq!(save(root, PARTS, &absent.revision, "Overwrite.").unwrap_err().code, Code::Denied);
    assert_eq!(fs::read_to_string(&path).unwrap(), "Inherited.");
    fs::remove_file(&path).unwrap();
    let saved = save(root, PARTS, &absent.revision, "Keep.").unwrap();
    let alias = root.join("other.md");
    fs::hard_link(&path, &alias).unwrap();
    assert_eq!(read(root, PARTS).unwrap_err().code, Code::Denied);
    assert_eq!(save(root, PARTS, &saved.revision, "Overwrite.").unwrap_err().code, Code::Denied);
    assert_eq!(fs::read_to_string(alias).unwrap(), "Keep.");
}

#[test]
fn reparse_points_at_the_file_stage_or_parent_never_redirect_the_editor() {
    use std::os::windows::fs::{symlink_dir, symlink_file};
    let home = tempdir().unwrap();
    let root = home.path();
    let dir = root.join(PARTS.join("/"));
    let external = tempdir().unwrap();
    let other = external.path().join(NAMES[0]);
    fs::write(&other, "Untouched.").unwrap();
    let absent = read(root, PARTS).unwrap();
    let refused = || {
        assert_eq!(read(root, PARTS).unwrap_err().code, Code::Denied);
        assert_eq!(save(root, PARTS, &absent.revision, "Overwrite.").unwrap_err().code, Code::Denied);
        assert_eq!(fs::read_to_string(&other).unwrap(), "Untouched.");
        assert!(!external.path().join(STAGE).exists());
    };
    let path = dir.join(NAMES[0]);
    if let Err(error) = symlink_file(&other, &path) {
        // Creating links requires Developer Mode or SeCreateSymbolicLinkPrivilege.
        if error.raw_os_error() == Some(1314) {
            return;
        }
        panic!("{error}");
    }
    refused();
    fs::remove_file(&path).unwrap();
    // The rejected save created its private lock before trying to open the link.
    fs::remove_file(dir.join(STAGE).join(LOCK)).unwrap();
    fs::remove_dir(dir.join(STAGE)).unwrap();
    symlink_dir(external.path(), dir.join(STAGE)).unwrap();
    refused();
    fs::remove_dir(dir.join(STAGE)).unwrap();
    fs::remove_dir(&dir).unwrap();
    symlink_dir(external.path(), &dir).unwrap();
    refused();
}

#[test]
fn matching_bytes_in_a_replacement_file_do_not_reuse_the_review() {
    let home = tempdir().unwrap();
    let root = home.path();
    let empty = read(root, PARTS).unwrap();
    let saved = save(root, PARTS, &empty.revision, "Same.").unwrap();
    let path = root.join(PARTS.join("/")).join(saved.name);
    fs::rename(&path, root.join("retired.md")).unwrap();
    let dir = Workspace::open(root, PARTS, false).unwrap();
    drop(write_private(&dir.dir, saved.name, &saved.text).unwrap());
    drop(dir);
    assert_eq!(save(root, PARTS, &saved.revision, "Stale.").unwrap_err().code, Code::Conflict);
    assert_eq!(fs::read_to_string(&path).unwrap(), saved.text);
}

#[test]
fn an_unrelated_parked_copy_survives_a_recovery_conflict() {
    let home = tempdir().unwrap();
    let root = home.path();
    let empty = read(root, PARTS).unwrap();
    let saved = save(root, PARTS, &empty.revision, "Active.").unwrap();
    let dir = root.join(PARTS.join("/"));
    let workspace = Workspace::open(root, PARTS, true).unwrap();
    let stage = workspace.stage.as_ref().unwrap();
    drop(write_private(stage, saved.name, "Other.").unwrap());
    drop(write_private(stage, PUBLISH, &format!("wrong:{}", saved.revision)).unwrap());
    drop(workspace);
    assert_eq!(save(root, PARTS, &saved.revision, "New.").unwrap_err().code, Code::Conflict);
    assert_eq!(fs::read_to_string(dir.join(STAGE).join(saved.name)).unwrap(), "Other.");
    assert_eq!(fs::read_to_string(dir.join(saved.name)).unwrap(), "Active.");
}
