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

/// A one-turn attachment. Never serialize or log it with a request, file or chat record.
pub struct VoiceAttachment {
    pub(crate) model: String,
    pub(crate) data: String,
}

impl VoiceAttachment {
    // A routing alias can delegate to a different model for every request, even
    // when the catalogue advertises audio for the route as a whole.
    pub(crate) fn named_model(id: &str) -> bool {
        let name = id.split([':', '#']).next().unwrap_or_default().to_ascii_lowercase();
        id.trim() == id
            && !matches!(
                name.as_str(),
                "" | "auto" | "default" | "usual" | "openrouter/auto" | "openrouter/free"
            )
    }

    /// Accept only Voice mode's canonical 16 kHz mono PCM envelope. No metadata or extra chunks.
    pub fn wav(model: String, data: String) -> Option<Self> {
        let codec = base64::engine::general_purpose::STANDARD;
        if !Self::named_model(&model) || data.len() > 5_120_060 {
            return None;
        }
        let bytes = codec.decode(&data).ok()?;
        let samples = bytes.len().checked_sub(44)?;
        if !(6_400..=3_840_000).contains(&samples)
            || !samples.is_multiple_of(2)
            || &bytes[..4] != b"RIFF"
            || bytes[4..8] != ((samples + 36) as u32).to_le_bytes()
            || &bytes[8..40] != b"WAVEfmt \x10\0\0\0\x01\0\x01\0\x80\x3e\0\0\0\x7d\0\0\x02\0\x10\0data"
            || bytes[40..44] != (samples as u32).to_le_bytes()
        {
            return None;
        }
        Some(Self { model, data })
    }
}
