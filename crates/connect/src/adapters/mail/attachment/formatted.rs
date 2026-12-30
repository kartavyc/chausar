//! Convert an original MIME body into passive text runs. The UI never receives the document,
//! sender-supplied attributes, links, or even the Content-IDs used to resolve pictures.
use super::*;
use image::{ImageFormat, ImageReader, Limits};
use mail_parser::decoders::charsets::Charset;
use scraper::{ElementRef, Html};
use std::io::Cursor;

const BODY_BYTES: usize = 256 * 1024;
const MAX_SPANS: usize = 4096;
const MAX_PICTURES: usize = 6;
const PICTURE_WIRE: usize = 4 * 1024 * 1024;
const PICTURE_OUTPUT: usize = 3 * 1024 * 1024;

#[derive(Default, Serialize, JsonSchema)]
pub(super) struct MailBlock {
    heading: bool,
    quote: bool,
    spans: Vec<MailSpan>,
}

#[derive(Default, Serialize, JsonSchema)]
struct MailSpan {
    text: String,
    strong: bool,
    emphasis: bool,
    #[serde(skip)]
    cid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    png: Option<String>,
}

pub(super) async fn read(ctx: &Ctx, request: AttachmentMessage) -> Result<Vec<MailBlock>> {
    let target = Target::for_message(ctx, &request, false)?;
    let (mut m, tree) = target.inspect().await?;
    let bodies = tree.texts(structure::Want::Html);
    // Avoid presenting a fragment of a multi-body message as the whole email.
    let [body] = bodies.as_slice() else { return Ok(vec![]) };
    if !body.is_html() || !matches!(part_limit(body), Some((1..=BODY_BYTES, _))) {
        return Ok(vec![]);
    }
    let bytes = section(&target, &mut m, &tree, body).await?;
    let charset = body.charset.as_deref().and_then(|s| Charset::from_label(s.as_bytes())).unwrap_or_default();
    let mut blocks = tokio::task::spawn_blocking(move || {
        let (text, broken) = charset.decode_checked(&bytes);
        if broken {
            return vec![];
        }
        layout(&text).unwrap_or_default()
    })
    .await
    .map_err(|_| stale())?;

    let files = tree.attachment_leaves();
    let mut wire = PICTURE_WIRE;
    let mut output = PICTURE_OUTPUT;
    let mut seen = Vec::new();
    for span in blocks.iter_mut().flat_map(|b| &mut b.spans) {
        let Some(cid) = span.cid.take() else { continue };
        if seen.len() == MAX_PICTURES || output == 0 {
            break;
        }
        if seen.contains(&cid) {
            continue;
        }
        let Some((part, format, size)) = picture(&files, &cid) else { continue };
        if size > wire {
            continue;
        }
        seen.push(cid);
        wire -= size;
        let bytes = section(&target, &mut m, &tree, part).await?;
        let png = tokio::task::spawn_blocking(move || raster(bytes, format)).await.map_err(|_| stale())?;
        if let Some(png) = png.filter(|p| p.len() <= output) {
            output -= png.len();
            span.png = Some(STANDARD.encode(png));
        }
    }
    target.recheck()?;
    blocks.retain(|b| b.spans.iter().any(|s| s.png.is_some() || !s.text.trim().is_empty()));
    Ok(blocks)
}

async fn section(target: &Target<'_>, m: &mut Imap, tree: &Part, part: &Leaf) -> Result<Vec<u8>> {
    target.recheck()?;
    let bytes = fetch_part(m, target.source.uid, part, Some((&target.source, tree))).await?;
    target.recheck()?;
    Ok(bytes)
}

// A cid URL can escape bytes of the MIME Content-ID. Decode once, preserving
// literal '+' signs, and apply the same restrictions to escaped and raw bytes.
fn content_id(src: &str) -> Option<String> {
    let (scheme, encoded) = src.trim().split_once(':')?;
    if !scheme.eq_ignore_ascii_case("cid") || encoded.is_empty() || encoded.len() > 3 * 255 {
        return None;
    }
    let mut bytes = encoded.bytes();
    let mut id = String::new();
    while let Some(mut byte) = bytes.next() {
        if byte == b'%' {
            let hex = |b: u8| char::from(b).to_digit(16);
            byte = (hex(bytes.next()?)? * 16 + hex(bytes.next()?)?) as u8;
        }
        if id.len() == 255 || !byte.is_ascii_graphic() || b"<>/\\:".contains(&byte) {
            return None;
        }
        id.push(char::from(byte));
    }
    Some(id)
}

fn picture<'a>(files: &[&'a Leaf], cid: &str) -> Option<(&'a Leaf, ImageFormat, usize)> {
    let wrapped = format!("<{cid}>");
    let mut matches = files
        .iter()
        .copied()
        .filter(|p| p.content_id.as_deref().is_some_and(|id| id == wrapped || id == cid));
    let part = matches.next()?;
    if matches.next().is_some() || part.attached {
        return None;
    }
    let format = match part.mime.as_str() {
        "image/png" => ImageFormat::Png,
        "image/jpeg" | "image/jpg" | "image/pjpeg" => ImageFormat::Jpeg,
        "image/webp" => ImageFormat::WebP,
        _ => return None,
    };
    let (size, _) = part_limit(part)?;
    (size > 0 && size <= PICTURE_WIRE).then_some((part, format, size))
}

// Flatten animations, discard metadata and never pass a sender's original file to the webview.
fn raster(bytes: Vec<u8>, format: ImageFormat) -> Option<Vec<u8>> {
    if image::guess_format(&bytes).ok()? != format {
        return None;
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(48 * 1024 * 1024);
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(limits);
    let image = reader.decode().ok()?;
    let image = if image.width().max(image.height()) > 1024 { image.thumbnail(1024, 1024) } else { image };
    let mut out = Cursor::new(Vec::new());
    image.to_rgba8().write_to(&mut out, ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

#[derive(Clone, Copy, Default)]
struct Style {
    strong: bool,
    emphasis: bool,
    heading: bool,
    quote: bool,
}

#[derive(Default)]
struct Layout {
    blocks: Vec<MailBlock>,
    start: bool,
    count: usize,
}

fn layout(text: &str) -> Option<Vec<MailBlock>> {
    if text.len() > BODY_BYTES || text.matches('<').count() > MAX_SPANS {
        return None;
    }
    let doc = Html::parse_document(text);
    let mut layout = Layout::default();
    layout.visit(doc.root_element(), Style::default(), 0)?;
    Some(layout.blocks)
}

impl Layout {
    fn push(&mut self, text: &str, style: Style, cid: Option<String>) -> Option<()> {
        if (self.start || self.blocks.is_empty()) && cid.is_none() && text.trim().is_empty() {
            return Some(());
        }
        self.count += 1;
        if self.count > MAX_SPANS {
            return None;
        }
        if self.start || self.blocks.is_empty() {
            self.blocks.push(MailBlock { heading: style.heading, quote: style.quote, spans: vec![] });
            self.start = false;
        }
        self.blocks.last_mut()?.spans.push(MailSpan {
            text: text.into(),
            strong: style.strong,
            emphasis: style.emphasis,
            cid,
            png: None,
        });
        Some(())
    }

    fn visit(&mut self, element: ElementRef<'_>, mut style: Style, depth: usize) -> Option<()> {
        if depth > 40 {
            return None;
        }
        let tag = element.value().name();
        if element.attr("hidden").is_some()
            || matches!(
                tag,
                "head"
                    | "script"
                    | "style"
                    | "title"
                    | "noscript"
                    | "template"
                    | "iframe"
                    | "object"
                    | "embed"
                    | "svg"
                    | "math"
                    | "form"
                    | "input"
                    | "button"
                    | "select"
                    | "textarea"
                    | "audio"
                    | "video"
                    | "canvas"
                    | "frame"
                    | "frameset"
            )
        {
            return Some(());
        }
        if tag == "img" {
            let Some(id) = element.attr("src").and_then(content_id) else { return Some(()) };
            let alt: String = element.attr("alt").unwrap_or_default().chars().take(160).collect();
            return self.push(&alt, style, Some(id));
        }
        let heading = matches!(tag, "h1" | "h2" | "h3" | "h4" | "h5" | "h6");
        let block = heading
            || matches!(
                tag,
                "p" | "div"
                    | "section"
                    | "article"
                    | "blockquote"
                    | "li"
                    | "ul"
                    | "ol"
                    | "pre"
                    | "tr"
                    | "hr"
                    | "br"
            );
        self.start |= block;
        style.heading |= heading;
        style.strong |= matches!(tag, "strong" | "b" | "th");
        style.emphasis |= matches!(tag, "em" | "i");
        style.quote |= tag == "blockquote";
        if tag == "li" {
            self.push("• ", style, None)?
        }
        if matches!(tag, "td" | "th") && !self.start {
            self.push(" · ", style, None)?;
        }
        for child in element.children() {
            if let Some(text) = child.value().as_text() {
                self.push(text, style, None)?;
            } else if let Some(el) = ElementRef::wrap(child) {
                self.visit(el, style, depth + 1)?;
            }
        }
        self.start |= block;
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cid_urls_decode_once_before_matching_inline_parts() {
        assert_eq!(content_id("CiD:a+b%40shop.test").as_deref(), Some("a+b@shop.test"));
        assert_eq!(content_id("cid:%2540").as_deref(), Some("%40"));
        for src in [
            "cid:",
            "cid:%",
            "cid:%4",
            "cid:%gg",
            "cid:%00",
            "cid:%3Cname%3e",
            "cid:https%3a%2f%2ftracker.test",
            "https://tracker.test",
            "cid:%FF",
        ] {
            assert_eq!(content_id(src), None);
        }
        assert!(content_id(&format!("cid:{}", "%41".repeat(256))).is_none());
    }

    #[test]
    fn oversized_or_deep_mail_and_ambiguous_or_mislabeled_pictures_are_not_previewed() {
        assert!(layout(&"x".repeat(BODY_BYTES + 1)).is_none());
        assert!(layout(&"<div>".repeat(50)).is_none());
        assert!(layout(&"<br>".repeat(MAX_SPANS + 1)).is_none());
        let row = br#"* 1 FETCH (BODYSTRUCTURE ("image" "png" NIL "<logo>" NIL "base64" 30))"#;
        let structure::Answer::Row(row) = structure::answer(row) else { panic!() };
        let Part::One(mut part) = Part::read(row.exact("BODYSTRUCTURE").unwrap()) else { panic!() };
        assert!(picture(&[&part], "logo").is_some());
        assert!(picture(&[&part, &part], "logo").is_none());
        part.size = Some(PICTURE_WIRE as u64 + 1);
        assert!(picture(&[&part], "logo").is_none());
        assert!(raster(b"<svg></svg>".to_vec(), ImageFormat::Png).is_none());
        let mut bytes = Cursor::new(Vec::new());
        image::RgbImage::new(4097, 1).write_to(&mut bytes, ImageFormat::Png).unwrap();
        assert!(raster(bytes.get_ref().clone(), ImageFormat::Jpeg).is_none());
        assert!(raster(bytes.into_inner(), ImageFormat::Png).is_none());
    }
}
