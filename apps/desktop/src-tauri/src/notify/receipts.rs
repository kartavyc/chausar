//! The Notification Center identifier is random. The private local index maps
//! it to fingerprints only. Authorization and the route still come from fresh
//! engine reads. A lost index can only lose navigation.
use ring::{
    digest,
    rand::{SecureRandom, SystemRandom},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{fs, io::Write, path::Path, sync::Mutex};

const DAY: u64 = 86_400_000;
const CAPACITY: usize = 128;
static INDEX: Mutex<()> = Mutex::new(());

#[derive(Debug, Deserialize, Serialize, PartialEq)]
#[serde(tag = "source", rename_all = "snake_case", deny_unknown_fields)]
pub enum Target {
    Local { workspace: String, id: String, briefing: bool },
    Joined { origin: String, workspace: String, scope: String, id: String },
    Computer,
    Unavailable,
}

pub fn digest(value: &Value) -> String {
    hex::encode(digest::digest(&digest::SHA256, value.to_string().as_bytes()))
}

pub fn workspace(space: &Value) -> Option<String> {
    Some(digest(&json!(["notice-workspace", space["id"].as_str()?, space["created_at"].as_i64()?])))
}

impl Target {
    pub fn from_notice(space: &Value, n: &Value) -> Option<Self> {
        let things = n["things"].as_array()?;
        if things.is_empty() || !things.iter().all(|v| v.as_str().is_some_and(|s| !s.is_empty())) {
            return None;
        }
        let kind = n["kind"].as_str()?;
        Some(Self::Local {
            workspace: workspace(space)?,
            id: digest(&json!([
                "notice",
                kind,
                n["key"].as_str()?,
                n["at"].as_i64()?,
                things,
                n["path"].as_str()?
            ])),
            briefing: kind == "briefing",
        })
    }
}

#[derive(Deserialize, Serialize)]
struct Record {
    key: String,
    issued: u64,
    owner: String,
    target: Target,
}

fn read(path: &Path) -> Vec<Record> {
    fs::read(path).ok().and_then(|data| serde_json::from_slice(&data).ok()).unwrap_or_default()
}

fn write(path: &Path, records: &[Record]) -> Option<()> {
    let tmp = path.with_extension("new");
    fs::create_dir_all(path.parent()?).ok()?;
    let mut options = fs::OpenOptions::new();
    options.create(true).write(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&tmp).ok()?;
    file.write_all(&serde_json::to_vec(records).ok()?).ok()?;
    file.sync_all().ok()?;
    fs::rename(tmp, path).ok()
}

pub fn issue(path: &Path, owner: String, target: Target, now: u64) -> Option<String> {
    let mut bytes = [0; 16];
    SystemRandom::new().fill(&mut bytes).ok()?;
    let key = hex::encode(bytes);
    let _guard = INDEX.lock().ok()?;
    let mut records = read(path);
    records.retain(|r| now.checked_sub(r.issued).is_some_and(|age| age < DAY));
    records.drain(..records.len().saturating_sub(CAPACITY - 1));
    records.push(Record { key: key.clone(), issued: now, owner, target });
    write(path, &records)?;
    Some(key)
}

// A successful refresh can retire only the records it was authorized to
// check. A failed connection is not evidence that a request was settled.
pub fn retire(path: &Path, owner: &str, gone: impl Fn(&Target) -> bool) -> Vec<String> {
    let Ok(_guard) = INDEX.lock() else { return vec![] };
    let mut records = read(path);
    let mut retired = Vec::new();
    records.retain(|r| {
        if r.owner == owner && gone(&r.target) {
            retired.push(r.key.clone());
            return false;
        }
        true
    });
    if !retired.is_empty() {
        let _ = write(path, &records);
    }
    retired
}

pub fn clear(path: &Path) {
    if let Ok(_guard) = INDEX.lock() {
        let _ = fs::remove_file(path);
    }
}

pub fn consume(path: &Path, owner: &str, key: &str, now: u64, allowed: bool) -> Target {
    let Ok(_guard) = INDEX.lock() else { return Target::Unavailable };
    let mut records = read(path);
    let Some(index) = records.iter().position(|r| r.key == key) else { return Target::Unavailable };
    let record = records.remove(index);
    // Commit consumption before handing anything to the webview, even on
    // a lock, revoked login, expired alert or clock rollback.
    if write(path, &records).is_some()
        && allowed
        && record.owner == owner
        && now.checked_sub(record.issued).is_some_and(|age| age < DAY)
    {
        return record.target;
    }
    Target::Unavailable
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restart_recovers_only_the_exact_opaque_target_and_never_twice() {
        let path = std::env::temp_dir()
            .join(format!("notice-restart-{}-{}", std::process::id(), super::super::now()))
            .join("index");
        let w = json!({"id":"space_one","created_at":7});
        let n = json!({"kind":"agent_help","key":"agent_help","things":["private_1","private_2"],"at":3,
            "title":"private title","body":"outside","path":"/chat/private"});
        let target = || Target::from_notice(&w, &n).unwrap();
        // Same fixture as notice-open.test.tsx. Rust and WebKit must bind identical bytes.
        assert_eq!(
            target(),
            Target::Local {
                workspace: "15d9dcf3b774d838ca4feea2a48a43037fb692ae7724916e5e904e3f83d58c66".into(),
                id: "170ac3418c4139bcd2d8b74cb6313a6a467df1b9a5bd85146ff13667653506bc".into(),
                briefing: false,
            }
        );
        let key = issue(&path, "owner".into(), target(), 100).unwrap();
        let disk = fs::read_to_string(&path).unwrap();
        for forbidden in ["private", "space_one", "/chat", "outside", "agent_help"] {
            assert!(!disk.contains(forbidden));
        }
        let mut changed = n.clone();
        changed["things"][1] = json!("replacement");
        assert_ne!(Target::from_notice(&w, &changed).unwrap(), target());
        changed = n.clone();
        changed["path"] = json!("/chat/other");
        assert_ne!(Target::from_notice(&w, &changed).unwrap(), target());
        assert_eq!(consume(&path, "owner", &key, 100 + 600_000, true), target());
        assert_eq!(consume(&path, "owner", &key, 100 + 600_001, true), Target::Unavailable);
        clear(&path);
        fs::remove_dir(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn retiring_a_settled_request_preserves_another_readers_identical_id() {
        let path = std::env::temp_dir()
            .join(format!("notice-retire-{}-{}", std::process::id(), super::super::now()))
            .join("index");
        let target = |scope: &str| Target::Joined {
            origin: "a".repeat(64),
            workspace: "b".repeat(64),
            scope: scope.repeat(64),
            id: "1".repeat(64),
        };
        let gone = issue(&path, "owner".into(), target("c"), 100).unwrap();
        let other = issue(&path, "owner".into(), target("d"), 100).unwrap();
        assert_eq!(retire(&path, "owner", |t| *t == target("c")), vec![gone.clone()]);
        assert_eq!(consume(&path, "owner", &gone, 101, true), Target::Unavailable);
        assert_eq!(consume(&path, "owner", &other, 101, true), target("d"));
        clear(&path);
        fs::remove_dir(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn expired_locked_wrong_owner_and_clock_rollback_fail_closed() {
        let path = std::env::temp_dir()
            .join(format!("notice-denied-{}-{}", std::process::id(), super::super::now()))
            .join("index");
        for (owner, now, allowed) in
            [("owner", DAY + 100, true), ("owner", 100, false), ("new", 100, true), ("owner", 99, true)]
        {
            let key = issue(&path, "owner".into(), Target::Computer, 100).unwrap();
            assert_eq!(consume(&path, owner, &key, now, allowed), Target::Unavailable);
            assert_eq!(consume(&path, "owner", &key, 101, true), Target::Unavailable);
        }
        clear(&path);
        fs::remove_dir(path.parent().unwrap()).unwrap();
    }
}
