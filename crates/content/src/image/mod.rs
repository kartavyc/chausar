//! Non-destructive images and designs: a canvas and a list of steps, rendered by one renderer for
//! preview and export. Positions are fractions of the canvas so one design fits many formats, and
//! colours, fonts and logos may be `brand.*` tokens resolved from a brand kit at render time.

pub mod adjust;
pub mod contrast;
pub mod encode;
pub mod markup;
pub mod matte;
mod posters;
pub mod render;
pub mod smart;
pub mod templates;
pub mod text;

use chausar_kernel::{Error, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A rectangle as fractions of the canvas: `{x: 0.1, y: 0.8, w: 0.8, h: 0.1}`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
impl Rect {
    pub const FULL: Rect = Rect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 };
    pub fn px(&self, cw: u32, ch: u32) -> (f32, f32, f32, f32) {
        (self.x * cw as f32, self.y * ch as f32, self.w * cw as f32, self.h * ch as f32)
    }
}
fn full() -> Rect {
    Rect::FULL
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Fit {
    /// Fill the box, cropping what spills over.
    #[default]
    Cover,
    /// Show all of it inside the box.
    Contain,
    /// Stretch to the box.
    Fill,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FitMode {
    /// Keep the busiest, most detailed part in frame.
    #[default]
    Smart,
    Centre,
    /// Show everything, with a blurred copy behind to fill the frame.
    ContainBlur,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    Left,
    #[default]
    Centre,
    Right,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VAlign {
    Top,
    #[default]
    Middle,
    Bottom,
}

/// Light and colour, each from -100 to 100 (0 changes nothing).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Adjust {
    pub brightness: f32,
    pub contrast: f32,
    pub saturation: f32,
    pub exposure: f32,
    /// Positive is warmer (more yellow), negative cooler.
    pub warmth: f32,
    pub highlights: f32,
    pub shadows: f32,
    pub vibrance: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FilterKind {
    Blur,
    Sharpen,
    Grayscale,
    Sepia,
    Vignette,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct TextStyle {
    /// A family installed here, or `brand.heading` / `brand.body`.
    pub font: Option<String>,
    /// Size in pixels on a 1080-pixel canvas; scaled for other sizes.
    pub size: Option<f32>,
    /// 100 to 900.
    pub weight: Option<u16>,
    /// `#RRGGBB[AA]`, a brand token such as `brand.primary`, or `auto`: the brand colour (or white or
    /// near black) that stands out most from the box behind the text, or from the picture under it.
    pub colour: Option<String>,
    pub align: Align,
    pub valign: VAlign,
    /// Multiple of the size. Default 1.25.
    pub line_height: Option<f32>,
    pub uppercase: bool,
    /// A box behind the text.
    pub background: Option<String>,
    /// Padding of that box, in pixels on a 1080-pixel canvas.
    pub padding: Option<f32>,
    pub radius: Option<f32>,
    pub shadow: bool,
    pub stroke: Option<String>,
    pub stroke_width: Option<f32>,
    /// Shrink the text until it fits the box. Default true.
    pub shrink_to_fit: Option<bool>,
}

/// One edit. Steps run in order on the canvas.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case")]
#[schemars(rename = "PictureStep")]
pub enum Step {
    /// Review marks in reading order. Covers replace pixels only in the exported image.
    Markup {
        marks: Vec<markup::PictureMark>,
    },
    /// Keep part of the canvas.
    Crop {
        rect: Rect,
    },
    /// Change the canvas size in pixels, keeping proportions if only width is given.
    Resize {
        width: u32,
        height: Option<u32>,
        #[serde(default)]
        fit: Fit,
    },
    /// Reframe for a format: an export preset (`instagram_story`) or an exact size.
    Format {
        preset: Option<String>,
        width: Option<u32>,
        height: Option<u32>,
        #[serde(default)]
        mode: FitMode,
        /// Point to keep in frame, as fractions, overriding the smart choice.
        focus: Option<(f32, f32)>,
    },
    Rotate {
        quarter_turns: i32,
    },
    Flip {
        #[serde(default)]
        horizontal: bool,
        #[serde(default)]
        vertical: bool,
    },
    Adjust(Adjust),
    Filter {
        kind: FilterKind,
        /// 0 to 100.
        #[serde(default = "fifty")]
        amount: f32,
    },
    /// Place a picture, logo or brand logo.
    Image {
        /// Library asset.
        asset_id: Option<String>,
        /// Brand logo by name (`primary`, `mark`), from the project's brand kit.
        logo: Option<String>,
        #[serde(default = "full")]
        rect: Rect,
        #[serde(default)]
        fit: Fit,
        #[serde(default = "one")]
        opacity: f32,
        /// Corner radius in pixels on a 1080-pixel canvas.
        #[serde(default)]
        radius: f32,
        #[serde(default)]
        remove_background: bool,
        adjust: Option<Adjust>,
    },
    Text {
        text: String,
        #[serde(default = "full")]
        rect: Rect,
        #[serde(default)]
        style: TextStyle,
    },
    Shape {
        #[serde(default)]
        shape: Shape,
        #[serde(default = "full")]
        rect: Rect,
        fill: Option<String>,
        stroke: Option<String>,
        #[serde(default)]
        stroke_width: f32,
        #[serde(default)]
        radius: f32,
        #[serde(default = "one")]
        opacity: f32,
    },
    /// A colour fade, for legible text over photos.
    Gradient {
        #[serde(default = "full")]
        rect: Rect,
        from: String,
        to: String,
        /// Degrees: 0 fades left to right, 90 top to bottom.
        #[serde(default = "ninety")]
        angle: f32,
    },
    /// Cut the subject out of the canvas with the local model, leaving the background clear.
    RemoveBackground {},
    /// Enlarge 2, 3 or 4 times with careful resampling and sharpening (not AI detail).
    Upscale {
        factor: u32,
    },
}
fn fifty() -> f32 {
    50.0
}
fn one() -> f32 {
    1.0
}
fn ninety() -> f32 {
    90.0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    #[default]
    Rect,
    Ellipse,
    Line,
}

/// An image edit or a design.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Doc {
    /// The photo being edited. Without it the canvas starts as the background.
    pub source: Option<String>,
    /// Canvas size. Defaults to the source's size, or the preset's.
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// Export preset that sets the canvas size, such as `instagram_portrait`.
    pub preset: Option<String>,
    /// Canvas colour or brand token. Default white.
    pub background: Option<String>,
    pub steps: Vec<Step>,
    /// Template this design came from.
    pub template: Option<String>,
    /// Values filled into `{{slot}}` placeholders in text steps.
    pub slots: std::collections::BTreeMap<String, String>,
}
impl Doc {
    pub fn parse(v: &Value) -> Result<Doc> {
        let d: Doc = serde_json::from_value(v.clone()).map_err(|e| {
            Error::invalid(e.to_string())
                .recovery("Check the steps against content.image_edit's description.")
        })?;
        if d.width.is_some_and(|w| w == 0 || w > 12_000) || d.height.is_some_and(|h| h == 0 || h > 12_000) {
            return Err(Error::invalid("Canvas sides must be between 1 and 12,000 pixels."));
        }
        let mut count = 0;
        for s in &d.steps {
            if let Step::Markup { marks } = s {
                markup::validate(marks)?;
                count += marks.len();
                if count > 32 {
                    return Err(Error::invalid("Use between 1 and 32 marks on a picture."));
                }
            }
            if let Step::Upscale { factor } = s
                && !(2..=4).contains(factor)
            {
                return Err(Error::invalid("Upscale by 2, 3 or 4."));
            }
        }
        Ok(d)
    }
}
