//! The options this adapter actually puts on the wire. Do not imply that every
//! third-party model supports every option of the provider's generic endpoint.
use super::{GenKind, GenerateInput, Provider};
use chausar_kernel::{Error, Result};
use schemars::JsonSchema;
use serde::Serialize;

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct GenerationOptions {
    pub kind: GenKind,
    pub max_count: u32,
    pub seconds: Vec<u32>,
    pub aspects: Vec<&'static str>,
    pub single_reference: bool,
    pub needs_model: bool,
    pub needs_voice: bool,
    pub needs_photo: bool,
}

impl Provider {
    pub fn options(&self, kind: GenKind) -> GenerationOptions {
        let openai = self.id == "openai_images";
        GenerationOptions {
            kind,
            max_count: if openai && kind == GenKind::Image { 4 } else { 1 },
            seconds: if kind == GenKind::Video { vec![5, 10] } else { vec![] },
            aspects: match kind {
                GenKind::Image if openai => vec!["1:1", "2:3", "3:2"],
                GenKind::Image | GenKind::Video => vec!["1:1", "4:5", "9:16", "16:9"],
                _ => vec![],
            },
            single_reference: matches!(self.id, "higgsfield" | "fal" | "replicate"),
            needs_model: kind == GenKind::ThreeD || (self.id == "replicate" && kind != GenKind::Image),
            needs_voice: self.id == "elevenlabs",
            needs_photo: kind == GenKind::Video && matches!(self.id, "fal" | "higgsfield"),
        }
    }

    pub(super) fn check(&self, i: &GenerateInput) -> Result<()> {
        let options = self.options(i.kind);
        let count = i.count.unwrap_or(1);
        if !self.kinds.contains(&i.kind) {
            return Err(Error::invalid("Choose a provider that can make this kind of media."));
        }
        if count == 0 || count > options.max_count {
            return Err(Error::invalid(if options.max_count == 1 {
                "This provider takes one request at a time. Set the quantity to one."
            } else {
                "Choose between one and four pictures."
            }));
        }
        if let Some(seconds) = i.seconds
            && !options.seconds.contains(&seconds)
        {
            return Err(Error::invalid(
                "Use 5 or 10 seconds for video. Leave the duration empty for other media.",
            ));
        }
        if options.needs_model && i.model.is_none() {
            return Err(Error::invalid("Enter the model name for this provider and media type."));
        }
        if let Some(model) = &i.model
            && (model.len() > 256
                || model.split('/').any(|part| {
                    part.is_empty()
                        || matches!(part, "." | "..")
                        || !part.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.:".contains(&b))
                }))
        {
            return Err(Error::invalid("Enter a model name, not a web address."));
        }
        // Shared provider endpoints accept a model path. A known model must never
        // get another category's price, approval rule or output cap.
        if let Some(model) = &i.model
            && let Some((_, unit)) = super::list_price(self.id, model)
            && !matches!(
                (unit, i.kind),
                ("picture", GenKind::Image) | ("second", GenKind::Video) | ("character", GenKind::Voice)
            )
        {
            return Err(Error::invalid("Choose a model that makes this type of media."));
        }
        if options.needs_voice
            && i.voice.as_ref().is_none_or(|v| {
                v.is_empty() || !v.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
            })
        {
            return Err(Error::invalid("Choose a voice for ElevenLabs.")
                .recovery("Pass voice as an ElevenLabs voice id."));
        }
        if i.voice.is_some() && !options.needs_voice && self.id != "system_speech" {
            return Err(Error::invalid("This provider cannot use a voice selection."));
        }
        if options.single_reference && i.refs.len() > 1 {
            return Err(Error::invalid("Choose just one reference picture for this provider."));
        }
        if i.kind == GenKind::Voice && !i.refs.is_empty() {
            return Err(Error::invalid("Remove the pictures before making a voiceover."));
        }
        if options.needs_photo
            && i.refs.is_empty()
            && i.model.as_deref().is_none_or(|m| m.ends_with("/image-to-video"))
        {
            return Err(Error::invalid("Choose a starting picture for this video."));
        }
        if let Some(shape) = i.aspect.as_deref() {
            if self.id == "openai_images" && !options.aspects.contains(&shape) {
                return Err(Error::invalid(
                    "Choose a square, 2:3 portrait or 3:2 landscape for OpenAI images.",
                ));
            }
            if options.aspects.is_empty() {
                return Err(Error::invalid("Choose a shape only for a picture or video."));
            }
        }
        Ok(())
    }
}
