//! An additional work directory can become part of Claude's prompt before the transcript.
//! Give it a random path only for files it actually needs, never for text or inline images.

use crate::{attach, private::Private, runtime::Input};
use chausar_kernel::Result;
use serde_json::{Value, json};
use std::path::Path;

const BIGGEST_PICTURE: u64 = 4 * 1024 * 1024;

pub(super) enum Attachments {
    Preparing,
    Folder(Private),
    Closed,
}

impl Attachments {
    pub(super) async fn prepare(parts: &[Input]) -> Result<(Vec<Value>, Self)> {
        let mut files = Self::Preparing;
        let blocks = files.content(parts).await?.expect("can always add a directory before launch");
        if matches!(files, Self::Preparing) {
            files = Self::Closed;
        }
        Ok((blocks, files))
    }

    pub(super) fn path(&self) -> Option<&Path> {
        match self {
            Self::Folder(dir) => Some(dir.path()),
            _ => None,
        }
    }

    /// Steering cannot expand the launched process's access. Return an entire batch
    /// for the next turn if it would need an additional directory.
    pub(super) async fn content(&mut self, parts: &[Input]) -> Result<Option<Vec<Value>>> {
        let mut out = Vec::with_capacity(parts.len());
        for part in parts {
            let (path, name, mime) = match part {
                Input::Text { text } => {
                    out.push(json!({ "type": "text", "text": text }));
                    continue;
                }
                Input::Image { path, mime } => {
                    if tokio::fs::metadata(path).await?.len() <= BIGGEST_PICTURE {
                        out.push(json!({ "type": "image", "source": {
                            "type": "base64", "media_type": mime, "data": attach::encode(path).await?
                        } }));
                        continue;
                    }
                    (path, path.file_name().unwrap_or_default().to_string_lossy(), mime)
                }
                Input::File { path, name, mime } => (path, name.as_str().into(), mime),
            };
            if matches!(self, Self::Preparing) {
                *self = Self::Folder(Private::new()?);
            }
            let Self::Folder(dir) = self else { return Ok(None) };
            let copy = dir.copy(&name, path).await?;
            let text = format!("Attached file \"{name}\" ({mime}) is at {}", copy.display());
            out.push(json!({ "type": "text", "text": text }));
        }
        Ok(Some(out))
    }
}
