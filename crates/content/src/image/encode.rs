//! Writing pictures out: PNG, JPEG, WebP (lossless) and single-page PDF.

use chausar_kernel::{Error, Result};
use image::{ExtendedColorType, ImageEncoder, RgbaImage};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ImageFormat {
    Png,
    Jpeg,
    Webp,
    Pdf,
}
impl ImageFormat {
    pub fn mime(self) -> &'static str {
        match self {
            ImageFormat::Png => "image/png",
            ImageFormat::Jpeg => "image/jpeg",
            ImageFormat::Webp => "image/webp",
            ImageFormat::Pdf => "application/pdf",
        }
    }
    pub fn ext(self) -> &'static str {
        match self {
            ImageFormat::Png => "png",
            ImageFormat::Jpeg => "jpg",
            ImageFormat::Webp => "webp",
            ImageFormat::Pdf => "pdf",
        }
    }
}

fn flatten(img: &RgbaImage) -> image::RgbImage {
    // JPEG and PDF have no transparency: put it on white.
    image::RgbImage::from_fn(img.width(), img.height(), |x, y| {
        let p = img.get_pixel(x, y);
        let a = p[3] as u16;
        let mix = |c: u8| ((c as u16 * a + 255 * (255 - a)) / 255) as u8;
        image::Rgb([mix(p[0]), mix(p[1]), mix(p[2])])
    })
}

pub fn jpeg(img: &RgbaImage, quality: u8) -> Result<Vec<u8>> {
    let rgb = flatten(img);
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality.clamp(30, 100))
        .write_image(rgb.as_raw(), rgb.width(), rgb.height(), ExtendedColorType::Rgb8)
        .map_err(Error::internal)?;
    Ok(out)
}

pub fn png(img: &RgbaImage) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    image::codecs::png::PngEncoder::new(&mut out)
        .write_image(img.as_raw(), img.width(), img.height(), ExtendedColorType::Rgba8)
        .map_err(Error::internal)?;
    Ok(out)
}

/// `dpi` sets the printed size; screens use 72.
pub fn encode(img: &RgbaImage, format: ImageFormat, quality: u8, dpi: u32) -> Result<Vec<u8>> {
    match format {
        ImageFormat::Png => png(img),
        ImageFormat::Jpeg => jpeg(img, quality),
        ImageFormat::Webp => {
            let mut out = Vec::new();
            image::codecs::webp::WebPEncoder::new_lossless(&mut out)
                .encode(img.as_raw(), img.width(), img.height(), ExtendedColorType::Rgba8)
                .map_err(Error::internal)?;
            Ok(out)
        }
        ImageFormat::Pdf => pdf(img, quality, dpi),
    }
}

fn pdf(img: &RgbaImage, quality: u8, dpi: u32) -> Result<Vec<u8>> {
    use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect, Ref};
    let data = jpeg(img, quality.max(85))?;
    let dpi = dpi.max(1) as f32;
    let (w, h) = (img.width() as f32 * 72.0 / dpi, img.height() as f32 * 72.0 / dpi);
    let (catalog, tree, page, image_id, content_id) =
        (Ref::new(1), Ref::new(2), Ref::new(3), Ref::new(4), Ref::new(5));
    let name = Name(b"Im1");
    let mut doc = Pdf::new();
    doc.catalog(catalog).pages(tree);
    doc.pages(tree).kids([page]).count(1);
    let mut p = doc.page(page);
    p.media_box(Rect::new(0.0, 0.0, w, h));
    p.parent(tree);
    p.contents(content_id);
    p.resources().x_objects().pair(name, image_id);
    p.finish();
    let mut x = doc.image_xobject(image_id, &data);
    x.filter(Filter::DctDecode);
    x.width(img.width() as i32);
    x.height(img.height() as i32);
    x.color_space().device_rgb();
    x.bits_per_component(8);
    x.finish();
    let mut c = Content::new();
    c.save_state();
    c.transform([w, 0.0, 0.0, h, 0.0, 0.0]);
    c.x_object(name);
    c.restore_state();
    doc.stream(content_id, &c.finish());
    Ok(doc.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_format_decodes_or_is_a_pdf() {
        let img = RgbaImage::from_pixel(20, 10, image::Rgba([200, 10, 10, 255]));
        for f in [ImageFormat::Png, ImageFormat::Jpeg, ImageFormat::Webp] {
            let b = encode(&img, f, 90, 72).unwrap();
            let back = image::load_from_memory(&b).unwrap();
            assert_eq!((back.width(), back.height()), (20, 10));
        }
        let pdf = encode(&img, ImageFormat::Pdf, 90, 300).unwrap();
        assert!(pdf.starts_with(b"%PDF-"));
    }
}
