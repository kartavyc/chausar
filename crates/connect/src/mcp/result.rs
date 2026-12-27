//! The bounded result shared by the caller, receipts, run history and agent tools.
//! An image's bytes go only into a versioned workspace file.

use super::output_schema::{self, Schema};
use super::{Ctx, Error, McpTool, Result, Value, json};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use chausar_files::store::{Store, WriteOpts};
use image::{
    DynamicImage, ImageDecoder, ImageFormat, Limits,
    codecs::{jpeg::JpegDecoder, png::PngDecoder, webp::WebPDecoder},
};
use rmcp::model::{CallToolResult, ContentBlock, ImageContent, ResourceContents};
use std::io::{self, Cursor, Write};

pub(super) const WIRE_LIMIT: usize = 8 * 1024 * 1024;
const TEXT_LIMIT: usize = 12 * 1024;
const PART_LIMIT: usize = 64;
const JSON_LIMIT: usize = 96 * 1024;
const IMAGE_LIMIT: usize = 768 * 1024;
const IMAGE_COUNT: usize = 4;

struct Budget(usize);

impl Write for Budget {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0 = self.0.checked_sub(bytes.len()).ok_or_else(|| io::Error::other("MCP result limit"))?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(super) fn fits_json(value: &Value, limit: usize) -> bool {
    serde_json::to_writer(Budget(limit), value).is_ok()
}

pub(super) fn schema(tool: &McpTool) -> Result<Option<Schema<'_>>> {
    tool.output_schema
        .as_ref()
        .map(|value| {
            Schema::new(value).ok_or_else(|| {
                Error::unavailable("This tool describes a result Chausar cannot check.")
                    .data(json!({ "sent": false }))
            })
        })
        .transpose()
}

pub(super) fn check(reply: &CallToolResult, schema: Option<&Schema<'_>>) -> Result<()> {
    if reply.is_error == Some(true) {
        return Ok(());
    }
    if let Some(schema) = schema {
        let value = reply.structured_content.as_ref().ok_or_else(|| {
            Error::unavailable("The tool did not return the structured result it promised.")
        })?;
        if !output_schema::fits(value) {
            return Err(Error::unavailable("The structured result is too large to check."));
        }
        if !schema.accepts(value) {
            return Err(Error::unavailable(
                "The tool returned a result that does not match its advertised format.",
            ));
        }
    }
    Ok(())
}

// Well-behaved peers use image blocks. Also omit recognizable inline encodings that
// peers sometimes repeat in their JSON or textual fallback. Check before cutting text.
fn inline_image(text: &str) -> bool {
    ["iVBORw0KGgo", "/9j/", "R0lGODdh", "R0lGODlh"].iter().any(|prefix| text.contains(prefix))
        || text.match_indices("UklGR").any(|(at, _)| text.as_bytes().get(at + 12..at + 16) == Some(b"RUJQ"))
        || text.as_bytes().windows(b"data:image/".len()).any(|s| s.eq_ignore_ascii_case(b"data:image/"))
}

fn binary(value: &Value) -> bool {
    match value {
        Value::String(s) => inline_image(s),
        Value::Array(items) => items.iter().any(binary),
        Value::Object(fields) => {
            (matches!(value["type"].as_str(), Some("image" | "audio"))
                || value["mimeType"].as_str().is_some_and(|mime| mime.starts_with("image/")))
                && (fields.contains_key("data") || fields.contains_key("blob"))
                || fields.iter().any(|(key, value)| inline_image(key) || binary(value))
        }
        _ => false,
    }
}

pub(super) fn safe_structured(value: &Value) -> bool {
    fits_json(value, JSON_LIMIT) && !binary(value)
}

fn take_text<'a>(text: &'a str, remaining: &mut usize) -> Option<&'a str> {
    if inline_image(text) || (*remaining == 0 && !text.is_empty()) {
        return None;
    }
    let end = text.floor_char_boundary(text.len().min(*remaining));
    *remaining -= end;
    Some(&text[..end])
}

pub(super) async fn receipt(ctx: &Ctx, server: &str, saved: Value) -> Result<Value> {
    if saved.is_null() || saved.get("attachments").is_some() {
        return Ok(saved);
    }
    // A confirmed receipt from an older version may still contain original image
    // blocks. Reading it must not replay the action, save images, or return those bytes.
    let Value::Object(mut saved) = saved else { return Ok(Value::Null) };
    let mut reply = CallToolResult::default();
    reply.content = saved.remove("content").and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
    reply.structured_content = saved.remove("structured");
    accept(ctx, server, reply, None, false).await
}

/// Error displays and text-only callers never see non-text blocks or annotations.
pub(super) fn text(reply: &CallToolResult) -> (String, bool) {
    let mut remaining = TEXT_LIMIT;
    let mut out = Vec::new();
    let mut truncated = reply.content.len() > PART_LIMIT;
    for part in reply.content.iter().take(PART_LIMIT).filter_map(ContentBlock::as_text) {
        match take_text(&part.text, &mut remaining) {
            Some(text) => {
                truncated |= text.len() != part.text.len();
                out.push(text);
            }
            None => truncated = true,
        }
    }
    (out.join("\n"), truncated)
}

pub(super) async fn accept(
    ctx: &Ctx,
    server: &str,
    reply: CallToolResult,
    schema: Option<&Schema<'_>>,
    images: bool,
) -> Result<Value> {
    if reply.is_error == Some(true) {
        let (text, truncated) = text(&reply);
        return Err(Error::unavailable(format!("{server} reported an error."))
            .data(json!({ "output": text, "sent": false, "untrusted": true, "truncated": truncated })));
    }
    check(&reply, schema)?;
    let (text, mut truncated) = text(&reply);
    let mut content = Vec::new();
    let mut images_found = 0;
    let mut pictures = Vec::new();
    let mut remaining = TEXT_LIMIT;
    let can_save = images && ctx.k.ops().get("files.preview").is_some();
    for part in reply.content.into_iter().take(PART_LIMIT) {
        match part {
            ContentBlock::Text(part) => {
                if let Some(preview) = take_text(&part.text, &mut remaining) {
                    truncated |= part.text.len() != preview.len();
                    content.push(json!({ "type": "text", "text": preview }));
                } else {
                    truncated = true;
                }
            }
            ContentBlock::Image(part) => {
                images_found += 1;
                if can_save && pictures.len() < IMAGE_COUNT {
                    pictures.push(part);
                }
            }
            ContentBlock::ResourceLink(link) => {
                if !link.uri.to_ascii_lowercase().starts_with("data:")
                    && let Some(uri) = take_text(&link.uri, &mut remaining)
                    && uri.len() == link.uri.len()
                    && let Some(name) = take_text(&link.name, &mut remaining)
                {
                    truncated |= name.len() != link.name.len();
                    content.push(json!({ "type": "resource_link", "name": name, "uri": uri }));
                } else {
                    truncated = true;
                }
            }
            ContentBlock::Resource(resource) => {
                if let ResourceContents::TextResourceContents { text, .. } = resource.resource
                    && let Some(preview) = take_text(&text, &mut remaining)
                {
                    truncated |= text.len() != preview.len();
                    content.push(json!({ "type": "resource", "resource": { "text": preview } }));
                } else {
                    truncated = true;
                }
            }
            _ => truncated = true,
        }
    }
    let structured = reply.structured_content.filter(|value| {
        let safe = safe_structured(value);
        truncated |= !safe;
        safe
    });
    let attachments = if pictures.is_empty() {
        Vec::new()
    } else {
        let store = Store::new(ctx.k.clone());
        let ws = ctx.workspace()?.to_owned();
        let actor = ctx.actor.to_string();
        tokio::task::spawn_blocking(move || {
            pictures.iter().filter_map(|image| save_image(&store, &ws, &actor, image)).collect::<Vec<_>>()
        })
        .await
        .unwrap_or_default()
    };
    let omitted_images = images_found - attachments.len();
    Ok(json!({
        "untrusted": true, "server": server, "content": content, "structured": structured,
        "text": text, "truncated": truncated, "attachments": attachments, "omitted_images": omitted_images,
    }))
}

fn save_image(store: &Store, ws: &str, actor: &str, part: &ImageContent) -> Option<Value> {
    if part.data.len() > IMAGE_LIMIT.div_ceil(3) * 4 {
        return None;
    }
    let bytes = STANDARD.decode(&part.data).ok()?;
    if bytes.len() > IMAGE_LIMIT {
        return None;
    }
    let image = decode(&bytes, &part.mime_type)?;
    // A fresh raster has no original metadata, appended payloads, or external references.
    let mut clean = Cursor::new(Vec::new());
    let (width, height) = (image.width().min(640), image.height().min(640));
    DynamicImage::ImageRgba8(image.thumbnail(width, height).to_rgba8())
        .write_to(&mut clean, ImageFormat::Png)
        .ok()?;
    let path = format!("Tool images/{}.png", chausar_kernel::new_id("image"));
    let opts = WriteOpts { expect_version: Some(0), ..Default::default() };
    let file = store.write(actor, ws, &path, &clean.into_inner(), opts).ok()?;
    Some(json!({ "file_id": file.id, "version": file.version, "mime": file.mime }))
}

fn decode(bytes: &[u8], mime: &str) -> Option<DynamicImage> {
    let mut limits = Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    limits.max_alloc = Some(32 * 1024 * 1024);
    let reader = Cursor::new(bytes);
    let mut decoder: Box<dyn ImageDecoder + '_> = match mime {
        "image/png" => {
            let png = PngDecoder::with_limits(reader, limits.clone()).ok()?;
            if png.is_apng().ok()? {
                return None;
            }
            Box::new(png)
        }
        "image/jpeg" => Box::new(JpegDecoder::new(reader).ok()?),
        "image/webp" => {
            let webp = WebPDecoder::new(reader).ok()?;
            if webp.has_animation() {
                return None;
            }
            Box::new(webp)
        }
        _ => return None,
    };
    decoder.set_limits(limits).ok()?;
    DynamicImage::from_decoder(decoder).ok()
}
