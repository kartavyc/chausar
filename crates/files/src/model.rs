//! Records the files module keeps and shows.

use chausar_kernel::{Ms, machine};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

machine! {
    /// A file Chausar keeps versions of. Trash keeps every version until it is emptied.
    FileMachine: "file" on "files";
    states FileState {
        Live = "live" ("In its folder."),
        Trashed = "trashed" ("In the trash. It can be put back."),
        Purged = "purged" final ("Deleted for good."),
    }
    events FileEvent { Trash = "trash", Restore = "restore", Purge = "purge" }
    Live: Trash => Trashed;
    Trashed: Restore => Live, Purge => Purged;
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct File {
    pub id: String,
    pub workspace_id: String,
    /// Relative to the workspace's files, `/`-separated.
    pub path: String,
    pub name: String,
    pub mime: String,
    pub size: u64,
    pub sha256: String,
    pub version: u32,
    pub state: FileState,
    /// Who made the current version: `owner`, `agent:{id}`, `outside` (changed on disk) and so on.
    pub by: String,
    pub created_at: Ms,
    pub updated_at: Ms,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trashed_at: Option<Ms>,
    /// A draft that is not finished: not to be sent. `missing` says what it still lacks.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub draft: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<String>,
    /// Why this file is not to be sent, in a sentence, when it is withheld for another reason.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub withheld: Option<String>,
}
pub(crate) fn load_file(r: &rusqlite::Row) -> rusqlite::Result<File> {
    Ok(File {
        id: r.get("id")?,
        workspace_id: r.get("workspace_id")?,
        path: r.get("path")?,
        name: r.get("name")?,
        mime: r.get("mime")?,
        size: r.get::<_, i64>("size")? as u64,
        sha256: r.get("sha256")?,
        version: r.get("version")?,
        state: chausar_kernel::enum_col(r, "state")?,
        by: r.get("by")?,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
        trashed_at: r.get("trashed_at")?,
        // Columns of the fourth step: a home still on an earlier one has none, and nothing is marked.
        draft: r.get::<_, Option<bool>>("draft").ok().flatten().unwrap_or(false),
        missing: r
            .get::<_, Option<String>>("missing")
            .ok()
            .flatten()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default(),
        withheld: r.get::<_, Option<String>>("withheld").ok().flatten(),
    })
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Version {
    pub version: u32,
    pub sha256: String,
    pub size: u64,
    /// Where the file was when this version was made.
    pub path: String,
    pub by: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub at: Ms,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    File,
    Folder,
}

/// One line of a folder listing.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Entry {
    pub kind: EntryKind,
    pub path: String,
    pub name: String,
    pub size: u64,
    pub modified: Ms,
    /// Opaque directory identities from the workspace root down. A client can
    /// match these against a fresh listing without keeping names on the device.
    /// Absent for linked folders and disks without reliable directory identities.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_ids: Option<Vec<String>>,
    /// Present for files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<File>,
    /// A linked folder the owner added.
    #[serde(default)]
    pub linked: bool,
    /// The folder is a git repository.
    #[serde(default)]
    pub repository: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Snapshot {
    pub id: String,
    pub label: String,
    pub path: String,
    pub files: u32,
    pub bytes: u64,
    pub by: String,
    pub created_at: Ms,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SnapshotEntry {
    pub path: String,
    pub file_id: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Usage {
    /// Bytes of the files as they are now.
    pub live_bytes: u64,
    /// Bytes kept for every version and the trash, counting identical content once.
    pub stored_bytes: u64,
    pub quota_bytes: u64,
    pub files: u64,
    pub trashed: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct LinkedFolder {
    pub name: String,
    /// Shown as `Linked/<name>`.
    pub path: String,
    pub disk_path: String,
    pub created_at: Ms,
}
