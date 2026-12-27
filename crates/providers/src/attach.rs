//! What the owner attached, made ready for a model.

use crate::runtime::{Input, Past};
use base64::Engine;
use chausar_kernel::Result;
use std::path::Path;

const BIGGEST_FILE: u64 = 20 * 1024 * 1024;

/// Input, read from disk and ready to send.
#[derive(Debug, Clone)]
pub enum Part {
    Text(String),
    Image { mime: String, data: String },
    Pdf { name: String, data: String },
}
/// Load attachments. What a model cannot read is named, so it can use a tool to open it.
pub async fn read(input: &[Input]) -> Result<Vec<Part>> {
    let mut out = vec![];
    for i in input {
        let part = match i {
            Input::Text { text } => Part::Text(text.clone()),
            Input::Image { path, mime } => Part::Image { mime: mime.clone(), data: encode(path).await? },
            Input::File { path, name, mime } if mime == "application/pdf" => {
                Part::Pdf { name: name.clone(), data: encode(path).await? }
            }
            Input::File { path, name, mime } if mime.starts_with("image/") => {
                out.push(Part::Text(format!("Attached image \"{name}\":")));
                Part::Image { mime: mime.clone(), data: encode(path).await? }
            }
            Input::File { path, name, mime } => {
                let small = tokio::fs::metadata(path).await.is_ok_and(|m| m.len() <= 200_000);
                let text = if small { tokio::fs::read_to_string(path).await.ok() } else { None };
                Part::Text(match text {
                    Some(t) => format!("Attached file \"{name}\" ({mime}):\n<file>\n{t}\n</file>"),
                    None => format!("Attached file \"{name}\" ({mime}) is at {}", path.display()),
                })
            }
        };
        out.push(part);
    }
    Ok(out)
}
pub async fn encode(path: &Path) -> Result<String> {
    let size = tokio::fs::metadata(path).await?.len();
    if size > BIGGEST_FILE {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        return Err(chausar_kernel::Error::invalid(format!("\"{name}\" is too large to send to the model."))
            .recovery("Attach a file under 20 MB."));
    }
    Ok(base64::engine::general_purpose::STANDARD.encode(tokio::fs::read(path).await?))
}

/// An earlier conversation as text, for runtimes that can only be told about it.
pub fn retell(history: &[Past]) -> Option<String> {
    if history.is_empty() {
        return None;
    }
    let said = history.iter().map(|p| {
        let who = if p.from_agent { "You" } else { "User" };
        format!("<{who}>\n{}\n</{who}>", p.text)
    });
    Some(format!(
        "This conversation continues an earlier one. What was said before, oldest first:\n\n{}\n\n\
         That was the past. The new message follows.",
        said.collect::<Vec<_>>().join("\n")
    ))
}
