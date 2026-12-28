//! Read project folders through the current chat turn's channel grant.

use chausar_kernel::{Code, Ctx, Error, Op, Result, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod supported;

pub(crate) const DISCOVER: &str = "conversations.project_folders";
pub(crate) const LIST: &str = "conversations.list_project_folder";
pub(crate) const READ: &str = "conversations.read_project_file";

pub(crate) fn is_tool(name: &str) -> bool {
    matches!(name, DISCOVER | LIST | READ)
}

pub(crate) fn available(c: &Ctx) -> bool {
    available_for(c, None)
}

fn available_for(c: &Ctx, tool: Option<&str>) -> bool {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    return supported::available(c, tool);
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = (c, tool);
        false
    }
}

pub(crate) fn delivery_check(
    c: &Ctx,
    tool: &str,
) -> Result<impl FnOnce() -> Result<()> + Send + 'static + use<>> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    return supported::delivery_check(c, tool);
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = (c, tool);
        Err::<fn() -> Result<()>, _>(unavailable())
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Discover {}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct List {
    folder_id: String,
    #[serde(default)]
    path: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Read {
    folder_id: String,
    path: String,
}

#[derive(Serialize, JsonSchema)]
struct Folder {
    id: String,
    name: String,
}

#[derive(Serialize, JsonSchema)]
struct Folders {
    folders: Vec<Folder>,
    untrusted: bool,
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Directory,
    File,
}

#[derive(Serialize, JsonSchema)]
struct Entry {
    name: String,
    kind: Kind,
}

#[derive(Serialize, JsonSchema)]
struct Listing {
    entries: Vec<Entry>,
    truncated: bool,
    untrusted: bool,
}

#[derive(Serialize, JsonSchema)]
struct FileText {
    text: String,
    untrusted: bool,
}

fn unavailable() -> Error {
    Error::new(Code::NotAllowedNow, "This project folder or file is unavailable in this chat.")
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        read_op(DISCOVER, "Find project folders for this chat", |c| available_for(c, Some(DISCOVER)))
            .describe("Get the project folder IDs available to the current team chat."),
        |c: Ctx, _: Discover| async move { discover(c).await },
    );
    s.ops.add(
        read_op(LIST, "List a project folder for this chat", |c| available_for(c, Some(LIST))).describe(
            "Use a folder ID from conversations.project_folders and an optional relative directory path.",
        ),
        |c: Ctx, i: List| async move { list(c, i).await },
    );
    s.ops.add(
        read_op(READ, "Read a project file for this chat", |c| available_for(c, Some(READ))).describe(
            "Use a folder ID from conversations.project_folders and a relative path to a small UTF-8 file.",
        ),
        |c: Ctx, i: Read| async move { read(c, i).await },
    );
}

fn read_op(name: &str, title: &str, discover: fn(&Ctx) -> bool) -> Op {
    // Ask rules still refuse the operation. The path and folder ID never become a saved approval.
    Op::read(name, title).discover_when(discover).shows_or(|_, _| async { Err(unavailable()) })
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
use supported::{discover, list, read};

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
async fn discover(_: Ctx) -> Result<Folders> {
    Err(unavailable())
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
async fn list(_: Ctx, List { folder_id, path }: List) -> Result<Listing> {
    let _ = (folder_id, path, Kind::Directory, Kind::File);
    Err(unavailable())
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
async fn read(_: Ctx, Read { folder_id, path }: Read) -> Result<FileText> {
    let _ = (folder_id, path);
    Err(unavailable())
}
