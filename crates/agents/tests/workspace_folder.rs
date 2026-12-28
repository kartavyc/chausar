mod common;

use chausar_agents::agent::{agent_dir, get};
use chausar_kernel::Code;
use chausar_providers::testkit::{Scripted, answer};
use common::Desk;

#[tokio::test]
async fn the_managed_agent_folder_uses_the_saved_profile_path() {
    let d = Desk::new(Scripted::replying(|_| vec![answer("Okay")])).await;
    let id = d.agent("Classroom").await;
    let mut agent = d.k.db().read(|db| get(db, &id)).unwrap();
    let dir = agent_dir(d.k.home(), &agent).unwrap();
    assert!(dir.is_dir());
    assert!(dir.ends_with("Agents/Classroom"));
    assert_eq!(dir, agent_dir(d.k.home(), &agent).unwrap());
    for invalid in
        ["Agents/..", "Agents/", "Agents/nested/child", "Agents/../child", "/tmp", "Agents/back\\slash"]
    {
        agent.profile.dir = invalid.into();
        assert_eq!(agent_dir(d.k.home(), &agent).unwrap_err().code, Code::Denied);
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_replaced_folder_cannot_redirect_the_next_turn() {
    let d = Desk::new(Scripted::replying(|_| vec![answer("Okay")])).await;
    let id = d.agent("Studio").await;
    let agent = d.k.db().read(|db| get(db, &id)).unwrap();
    let dir = agent_dir(d.k.home(), &agent).unwrap();
    let other = d.k.home().dir("alternate").unwrap();
    std::fs::remove_dir(&dir).unwrap();
    std::os::unix::fs::symlink(&other, &dir).unwrap();
    assert_eq!(agent_dir(d.k.home(), &agent).unwrap_err().code, Code::Denied);
    std::fs::remove_file(&dir).unwrap();
    let parent = dir.parent().unwrap();
    std::fs::remove_dir(parent).unwrap();
    std::os::unix::fs::symlink(&other, parent).unwrap();
    assert_eq!(agent_dir(d.k.home(), &agent).unwrap_err().code, Code::Denied);
    assert!(!other.join("Studio").exists());
}
