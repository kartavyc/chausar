//! Files that go with a message: what each one is, whether it may go on this channel, and whether it
//! is still the file a person said yes to. One place for every caller, so the question, the yes and
//! the send all stand on the same file (rule 3 of `docs/design/what-a-yes-covers.md`).

use chausar_kernel::{Code, Ctx, Error, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The most one message carries on a channel that carries files at all, in bytes.
pub const MOST: u64 = 20 * 1024 * 1024;
/// The most files on one message.
pub const MOST_FILES: usize = 10;

/// A workspace file as it was when it was attached.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Attached {
    pub id: String,
    pub name: String,
    /// Where it is in the workspace's files.
    pub path: String,
    pub mime: String,
    pub size: u64,
    pub sha256: String,
}

/// What a file is, in a word a person knows.
pub fn kind(mime: &str, name: &str) -> &'static str {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
    match (mime, ext.as_str()) {
        ("application/pdf", _) | (_, "pdf") => "PDF",
        (m, _) if m.starts_with("image/") => "Image",
        (m, _) if m.starts_with("audio/") => "Audio",
        (m, _) if m.starts_with("video/") => "Video",
        (_, "xls" | "xlsx" | "csv" | "ods") => "Spreadsheet",
        (_, "doc" | "docx" | "odt" | "rtf") => "Document",
        (m, _) if m.starts_with("text/") => "Text file",
        _ => "File",
    }
}

/// Whether this channel can carry files at all: the connector's own send action takes
/// `attachments`. Without a connector hub (a stand-in inbox) the mail connectors do.
pub fn carries(ctx: &Ctx, connector: &str) -> bool {
    match ctx.k.ext::<crate::hub::Hub>().and_then(|h| h.connector(connector).ok()) {
        Some((_, m)) => m
            .verbs
            .iter()
            .find(|v| v.name == "send" || v.name == "post")
            .is_some_and(|v| v.input_schema.pointer("/properties/attachments").is_some()),
        None => ["gmail", "mail", "outlook", "email"].contains(&connector),
    }
}

fn gone(id: &str) -> Error {
    Error::new(
        Code::NotFound,
        format!("The file {id} is not in this workspace's files, so it cannot be attached."),
    )
    .recovery("Attach a file that is in Files, or leave it out.")
}

/// Every file named, as it is now, refused with the reason when it cannot go: not found, in the
/// trash, a draft that is still missing something, too many or too big, or a channel that cannot
/// carry files. The workspace is the caller's own; a file of another workspace is not found.
pub async fn resolve(ctx: &Ctx, connector: &str, ids: &[String]) -> Result<Vec<Attached>> {
    if ids.is_empty() {
        return Ok(vec![]);
    }
    if ids.len() > MOST_FILES {
        return Err(Error::invalid("A message carries at most 10 files."));
    }
    let mut seen = std::collections::HashSet::new();
    if ids.iter().any(|i| !seen.insert(i.as_str())) {
        return Err(Error::invalid("The same file is attached twice."));
    }
    if !carries(ctx, connector) {
        return Err(Error::new(
            Code::NotAllowedNow,
            "This channel cannot carry a file, so the message would reach them without it.",
        )
        .recovery("Send it by email, or leave the file out. Nothing was written."));
    }
    checked_files(ctx, ids).await
}

/// Prepare a single file to be opened by the person doing the posting.
/// This is not approval to send. Connected delivery must use resolve/fresh.
pub async fn for_manual_use(ctx: &Ctx, id: &str) -> Result<Attached> {
    checked_files(ctx, &[id.to_owned()]).await?.pop().ok_or_else(|| gone(id))
}

async fn checked_files(ctx: &Ctx, ids: &[String]) -> Result<Vec<Attached>> {
    let mut out = Vec::new();
    for id in ids {
        let v = ctx.call("files.get", json!({ "id": id })).await.map_err(|e| match e.code {
            Code::NotFound | Code::InvalidInput => gone(id),
            _ => e,
        })?;
        let f = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
        if v.get("state").and_then(Value::as_str).is_some_and(|s| s != "live") {
            return Err(Error::new(
                Code::NotAllowedNow,
                format!("The file {} is in the trash, so it cannot be attached.", f("name")),
            )
            .recovery("Put it back, or attach another."));
        }
        if let Some(why) = v.get("withheld").and_then(Value::as_str) {
            return Err(Error::new(
                Code::NotAllowedNow,
                format!("The file {} is not to be sent: {why}", f("name")),
            )
            .recovery("Attach another file, or leave it out."));
        }
        let lacks: Vec<&str> = v
            .get("missing")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        if v.get("draft").and_then(Value::as_bool) != Some(true) && !lacks.is_empty() {
            // Finished, but with what it must have left out: and a file never changes, so it never goes.
            return Err(Error::new(
                Code::NotAllowedNow,
                format!(
                    "The file {} does not have everything it needs: still missing {}.",
                    f("name"),
                    lacks.join(", ")
                ),
            )
            .recovery("Make the document again with those details, then attach that file."));
        }
        if v.get("draft").and_then(Value::as_bool) == Some(true) {
            let missing = lacks;
            return Err(Error::new(
                Code::NotAllowedNow,
                format!(
                    "The file {} is a draft that is not finished: {}. A draft is not sent.",
                    f("name"),
                    if missing.is_empty() {
                        "something is still missing".to_string()
                    } else {
                        format!("still missing {}", missing.join(", "))
                    }
                ),
            )
            .recovery("Finish the document, then attach the file again."));
        }
        out.push(Attached {
            id: id.clone(),
            name: f("name"),
            path: f("path"),
            mime: f("mime"),
            size: v.get("size").and_then(Value::as_u64).unwrap_or(0),
            sha256: f("sha256"),
        });
    }
    let total: u64 = out.iter().map(|a| a.size).sum();
    if total > MOST {
        return Err(Error::new(
            Code::InvalidInput,
            format!(
                "These files are {} together. A message carries at most 20.0 MB.",
                chausar_kernel::shown::size(total)
            ),
        )
        .recovery("Attach fewer or smaller files, or send a link instead."));
    }
    Ok(out)
}

/// Whether the files are still the ones that were said yes to. The refusal names the file and what
/// changed, and the yes is gone with it.
pub fn same(then: &[Attached], now: &[Attached]) -> Result<()> {
    let again = "Read it again, then approve it again.";
    for a in then {
        let Some(b) = now.iter().find(|b| b.id == a.id) else {
            return Err(Error::new(
                Code::Conflict,
                format!("The file {} was taken off, so what was approved is not what would go.", a.name),
            )
            .recovery(again));
        };
        if b.name != a.name {
            return Err(Error::new(Code::Conflict, format!("The file {} was renamed {}.", a.name, b.name))
                .recovery(again));
        }
        if b.path != a.path {
            return Err(Error::new(Code::Conflict, format!("The file {} was moved to {}.", a.name, b.path))
                .recovery(again));
        }
        if b.sha256 != a.sha256 {
            return Err(
                Error::new(Code::Conflict, format!("The file {} was changed.", a.name)).recovery(again)
            );
        }
    }
    if let Some(b) = now.iter().find(|b| then.iter().all(|a| a.id != b.id)) {
        return Err(Error::new(Code::Conflict, format!("The file {} was added.", b.name)).recovery(again));
    }
    Ok(())
}

/// The files that were attached, read again as they are now and compared with how they were: the
/// refusal names the file and what changed. Callers about to send use it right before they do.
pub async fn fresh(ctx: &Ctx, connector: &str, then: &[Attached]) -> Result<Vec<Attached>> {
    let mut now = Vec::new();
    for a in then {
        match resolve(ctx, connector, std::slice::from_ref(&a.id)).await {
            Ok(mut one) => now.append(&mut one),
            Err(e) if e.code == Code::NotFound => {
                return Err(Error::new(
                    Code::Conflict,
                    format!("The file {} was deleted, so what was approved is not what would go.", a.name),
                )
                .recovery("Read it again, then approve it again."));
            }
            Err(e) => return Err(e),
        }
    }
    same(then, &now)?;
    Ok(now)
}
