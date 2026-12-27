//! Built-in design templates. Positions are fractions and colours, fonts and logos are brand
//! tokens, so one template fits every preset and every brand. `{{slot}}` placeholders are filled
//! from the design's `slots`, so a variation only changes slots.

use super::Doc;
use chausar_kernel::{Error, Result};
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::{Value, json};

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Template {
    pub id: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    /// Slots it uses. `photo` is a picture asset; the rest are text.
    pub slots: Vec<&'static str>,
    /// Slots that must be filled.
    pub required: Vec<&'static str>,
}

pub fn list() -> Vec<Template> {
    vec![
        Template {
            id: "photo_headline",
            title: "Photo with headline",
            description: "A full-bleed photo, a dark fade at the bottom, headline, short line and a call to action.",
            slots: vec!["photo", "headline", "subline", "cta"],
            required: vec!["photo", "headline"],
        },
        Template {
            id: "split_offer",
            title: "Offer on brand colour",
            description: "The photo above (or beside) a brand colour panel holding the logo, offer and call to action.",
            slots: vec!["photo", "headline", "subline", "cta"],
            required: vec!["photo", "headline"],
        },
        Template {
            id: "poster",
            title: "Big type poster",
            description: "A very large headline on the brand background, the photo in a rounded frame and a call to action.",
            slots: vec!["photo", "headline", "subline", "cta"],
            required: vec!["photo", "headline"],
        },
        Template {
            id: "quote_card",
            title: "Quote or testimonial",
            description: "Large quote on the brand colour with the speaker's name.",
            slots: vec!["quote", "name"],
            required: vec!["quote"],
        },
        Template {
            id: "listing_card",
            title: "Property listing",
            description: "Property photo with price badge, location and features, logo and a disclaimer line.",
            slots: vec!["photo", "price", "headline", "features", "disclaimer"],
            required: vec!["photo", "headline"],
        },
        Template {
            id: "thumbnail_bold",
            title: "Bold thumbnail",
            description: "Photo with very large outlined words readable at feed size, for YouTube and reels covers.",
            slots: vec!["photo", "headline"],
            required: vec!["photo", "headline"],
        },
        Template {
            id: "announcement",
            title: "Announcement",
            description: "A headline centred on the brand colour with the logo underneath.",
            slots: vec!["headline", "subline"],
            required: vec!["headline"],
        },
        Template {
            id: "horizon",
            title: "Horizon",
            description: "A warm sunset over rolling hills with a headline and a short line.",
            slots: vec!["headline", "subline"],
            required: vec!["headline"],
        },
        Template {
            id: "orbit",
            title: "Orbit",
            description: "A bold headline with violet rings on a dark background.",
            slots: vec!["headline", "subline"],
            required: vec!["headline"],
        },
        Template {
            id: "bloom",
            title: "Bloom",
            description: "A poppy on soft green with space for a headline and a short line.",
            slots: vec!["headline", "subline"],
            required: vec!["headline"],
        },
    ]
}

/// The grid every template keeps to: an outer margin of 7.4% of the width (80 pixels on a
/// 1080-pixel canvas), text sized for a phone held in a feed (headlines at least 96 and lines at
/// least 44 pixels on that canvas), and the logo at the leading edge of the text it belongs with.
/// Text colours are `auto`, and logos are checked against what is under them when drawn.
const M: f64 = 0.074;

fn steps(id: &str, tall: bool) -> Option<Value> {
    let w = 1.0 - 2.0 * M;
    Some(match (id, tall) {
        ("photo_headline", true) => json!([
            {"op": "image", "asset_id": "{{photo}}", "rect": {"x": 0, "y": 0, "w": 1, "h": 1}},
            {"op": "gradient", "rect": {"x": 0, "y": 0.38, "w": 1, "h": 0.62}, "from": "#00000000", "to": "#000000D8", "angle": 90},
            {"op": "image", "logo": "primary", "rect": {"x": M, "y": 0.045, "w": 0.3, "h": 0.065}, "fit": "contain"},
            {"op": "text", "text": "{{headline}}", "rect": {"x": M, "y": 0.52, "w": w, "h": 0.27},
             "style": {"font": "brand.heading", "size": 128, "weight": 800, "colour": "#FFFFFF", "align": "left", "valign": "bottom", "line_height": 1.08}},
            {"op": "text", "text": "{{subline}}", "rect": {"x": M, "y": 0.80, "w": w, "h": 0.075},
             "style": {"font": "brand.body", "size": 48, "colour": "#FFFFFFEE", "align": "left", "valign": "top"}},
            {"op": "text", "text": "{{cta}}", "rect": {"x": M, "y": 0.885, "w": w, "h": 0.075},
             "style": {"font": "brand.body", "size": 44, "weight": 700, "colour": "auto", "background": "brand.primary", "align": "left", "valign": "top", "padding": 22, "radius": 60}}
        ]),
        ("photo_headline", false) => json!([
            {"op": "image", "asset_id": "{{photo}}", "rect": {"x": 0, "y": 0, "w": 1, "h": 1}},
            {"op": "gradient", "rect": {"x": 0, "y": 0, "w": 0.72, "h": 1}, "from": "#000000D0", "to": "#00000000", "angle": 0},
            {"op": "image", "logo": "primary", "rect": {"x": 0.06, "y": 0.08, "w": 0.2, "h": 0.1}, "fit": "contain"},
            {"op": "text", "text": "{{headline}}", "rect": {"x": 0.06, "y": 0.24, "w": 0.55, "h": 0.42},
             "style": {"font": "brand.heading", "size": 150, "weight": 800, "colour": "#FFFFFF", "align": "left", "valign": "bottom", "line_height": 1.08}},
            {"op": "text", "text": "{{subline}}", "rect": {"x": 0.06, "y": 0.68, "w": 0.55, "h": 0.1},
             "style": {"font": "brand.body", "size": 56, "colour": "#FFFFFFEE", "align": "left", "valign": "top"}},
            {"op": "text", "text": "{{cta}}", "rect": {"x": 0.06, "y": 0.8, "w": 0.55, "h": 0.12},
             "style": {"font": "brand.body", "size": 52, "weight": 700, "colour": "auto", "background": "brand.primary", "align": "left", "valign": "top", "padding": 24, "radius": 60}}
        ]),
        ("split_offer", true) => json!([
            {"op": "image", "asset_id": "{{photo}}", "rect": {"x": 0, "y": 0, "w": 1, "h": 0.55}},
            {"op": "shape", "rect": {"x": 0, "y": 0.55, "w": 1, "h": 0.45}, "fill": "brand.primary"},
            {"op": "image", "logo": "primary", "rect": {"x": M, "y": 0.585, "w": 0.3, "h": 0.06}, "fit": "contain"},
            {"op": "text", "text": "{{headline}}", "rect": {"x": M, "y": 0.665, "w": w, "h": 0.165},
             "style": {"font": "brand.heading", "size": 118, "weight": 800, "colour": "auto", "align": "left", "valign": "top", "line_height": 1.05}},
            {"op": "text", "text": "{{subline}}", "rect": {"x": M, "y": 0.835, "w": w, "h": 0.055},
             "style": {"font": "brand.body", "size": 46, "colour": "auto", "align": "left", "valign": "top"}},
            {"op": "text", "text": "{{cta}}", "rect": {"x": M, "y": 0.9, "w": w, "h": 0.07},
             "style": {"font": "brand.body", "size": 42, "weight": 700, "colour": "auto", "background": "brand.background", "align": "left", "valign": "top", "padding": 20, "radius": 60}}
        ]),
        ("split_offer", false) => json!([
            {"op": "image", "asset_id": "{{photo}}", "rect": {"x": 0.5, "y": 0, "w": 0.5, "h": 1}},
            {"op": "shape", "rect": {"x": 0, "y": 0, "w": 0.5, "h": 1}, "fill": "brand.primary"},
            {"op": "image", "logo": "primary", "rect": {"x": 0.05, "y": 0.08, "w": 0.2, "h": 0.1}, "fit": "contain"},
            {"op": "text", "text": "{{headline}}", "rect": {"x": 0.05, "y": 0.25, "w": 0.4, "h": 0.4},
             "style": {"font": "brand.heading", "size": 140, "weight": 800, "colour": "auto", "align": "left", "valign": "top", "line_height": 1.05}},
            {"op": "text", "text": "{{subline}}", "rect": {"x": 0.05, "y": 0.66, "w": 0.4, "h": 0.12},
             "style": {"font": "brand.body", "size": 54, "colour": "auto", "align": "left", "valign": "top"}},
            {"op": "text", "text": "{{cta}}", "rect": {"x": 0.05, "y": 0.8, "w": 0.4, "h": 0.12},
             "style": {"font": "brand.body", "size": 50, "weight": 700, "colour": "auto", "background": "brand.background", "align": "left", "valign": "top", "padding": 22, "radius": 60}}
        ]),
        ("poster", true) => json!([
            {"op": "image", "logo": "primary", "rect": {"x": M, "y": 0.045, "w": 0.3, "h": 0.06}, "fit": "contain"},
            {"op": "text", "text": "{{headline}}", "rect": {"x": M, "y": 0.13, "w": w, "h": 0.25},
             "style": {"font": "brand.heading", "size": 150, "weight": 900, "colour": "auto", "align": "left", "valign": "bottom", "line_height": 1.0}},
            {"op": "image", "asset_id": "{{photo}}", "rect": {"x": M, "y": 0.41, "w": w, "h": 0.4}, "radius": 36},
            {"op": "text", "text": "{{subline}}", "rect": {"x": M, "y": 0.83, "w": w, "h": 0.06},
             "style": {"font": "brand.body", "size": 46, "colour": "auto", "align": "left", "valign": "top"}},
            {"op": "text", "text": "{{cta}}", "rect": {"x": M, "y": 0.9, "w": w, "h": 0.07},
             "style": {"font": "brand.body", "size": 42, "weight": 700, "colour": "auto", "background": "brand.primary", "align": "left", "valign": "top", "padding": 20, "radius": 60}}
        ]),
        ("poster", false) => json!([
            {"op": "image", "logo": "primary", "rect": {"x": 0.05, "y": 0.08, "w": 0.2, "h": 0.1}, "fit": "contain"},
            {"op": "text", "text": "{{headline}}", "rect": {"x": 0.05, "y": 0.22, "w": 0.45, "h": 0.46},
             "style": {"font": "brand.heading", "size": 160, "weight": 900, "colour": "auto", "align": "left", "valign": "top", "line_height": 1.0}},
            {"op": "text", "text": "{{subline}}", "rect": {"x": 0.05, "y": 0.69, "w": 0.45, "h": 0.1},
             "style": {"font": "brand.body", "size": 54, "colour": "auto", "align": "left", "valign": "top"}},
            {"op": "text", "text": "{{cta}}", "rect": {"x": 0.05, "y": 0.8, "w": 0.45, "h": 0.12},
             "style": {"font": "brand.body", "size": 50, "weight": 700, "colour": "auto", "background": "brand.primary", "align": "left", "valign": "top", "padding": 22, "radius": 60}},
            {"op": "image", "asset_id": "{{photo}}", "rect": {"x": 0.54, "y": 0.08, "w": 0.41, "h": 0.84}, "radius": 36}
        ]),
        ("quote_card", _) => json!([
            {"op": "shape", "rect": {"x": 0, "y": 0, "w": 1, "h": 1}, "fill": "brand.primary"},
            {"op": "text", "text": "“", "rect": {"x": M, "y": 0.06, "w": 0.3, "h": 0.16}, "style": {"size": 260, "colour": "auto", "align": "left", "shrink_to_fit": false}},
            {"op": "text", "text": "{{quote}}", "rect": {"x": M, "y": 0.22, "w": w, "h": 0.5},
             "style": {"font": "brand.heading", "size": 88, "weight": 700, "colour": "auto", "align": "left", "valign": "top", "line_height": 1.15}},
            {"op": "text", "text": "{{name}}", "rect": {"x": M, "y": 0.75, "w": w, "h": 0.07},
             "style": {"font": "brand.body", "size": 46, "weight": 600, "colour": "auto", "align": "left"}},
            {"op": "image", "logo": "primary", "rect": {"x": M, "y": 0.86, "w": 0.28, "h": 0.07}, "fit": "contain"}
        ]),
        ("listing_card", _) => json!([
            {"op": "image", "asset_id": "{{photo}}", "rect": {"x": 0, "y": 0, "w": 1, "h": 0.64}},
            {"op": "text", "text": "{{price}}", "rect": {"x": M, "y": 0.035, "w": w, "h": 0.08},
             "style": {"font": "brand.heading", "size": 60, "weight": 800, "colour": "auto", "background": "brand.primary", "align": "left", "valign": "top", "padding": 20, "radius": 16}},
            {"op": "image", "logo": "primary", "rect": {"x": M, "y": 0.675, "w": 0.28, "h": 0.06}, "fit": "contain"},
            {"op": "text", "text": "{{headline}}", "rect": {"x": M, "y": 0.75, "w": w, "h": 0.1},
             "style": {"font": "brand.heading", "size": 72, "weight": 800, "colour": "auto", "align": "left", "valign": "top", "line_height": 1.08}},
            {"op": "text", "text": "{{features}}", "rect": {"x": M, "y": 0.855, "w": w, "h": 0.07},
             "style": {"font": "brand.body", "size": 44, "colour": "auto", "align": "left", "valign": "top"}},
            {"op": "text", "text": "{{disclaimer}}", "rect": {"x": M, "y": 0.935, "w": w, "h": 0.045},
             "style": {"font": "brand.body", "size": 28, "colour": "auto", "align": "left"}}
        ]),
        ("thumbnail_bold", false) => json!([
            {"op": "image", "asset_id": "{{photo}}", "rect": {"x": 0, "y": 0, "w": 1, "h": 1}},
            {"op": "adjust", "contrast": 12, "saturation": 15},
            {"op": "gradient", "rect": {"x": 0, "y": 0, "w": 1, "h": 1}, "from": "#000000E6", "to": "#00000038", "angle": 0},
            {"op": "image", "logo": "primary", "rect": {"x": 0.05, "y": 0.07, "w": 0.2, "h": 0.12}, "fit": "contain"},
            {"op": "text", "text": "{{headline}}", "rect": {"x": 0.05, "y": 0.24, "w": 0.66, "h": 0.6},
             "style": {"font": "brand.heading", "size": 250, "weight": 900, "colour": "#FFFFFF", "align": "left", "valign": "middle", "uppercase": true, "stroke": "#000000", "stroke_width": 16, "line_height": 0.98}},
            {"op": "shape", "rect": {"x": 0.05, "y": 0.86, "w": 0.14, "h": 0.03}, "fill": "brand.primary", "radius": 8}
        ]),
        ("thumbnail_bold", true) => json!([
            {"op": "image", "asset_id": "{{photo}}", "rect": {"x": 0, "y": 0, "w": 1, "h": 1}},
            {"op": "adjust", "contrast": 12, "saturation": 15},
            {"op": "gradient", "rect": {"x": 0, "y": 0.3, "w": 1, "h": 0.7}, "from": "#00000030", "to": "#000000E6", "angle": 90},
            {"op": "image", "logo": "primary", "rect": {"x": M, "y": 0.05, "w": 0.3, "h": 0.06}, "fit": "contain"},
            {"op": "text", "text": "{{headline}}", "rect": {"x": M, "y": 0.5, "w": w, "h": 0.38},
             "style": {"font": "brand.heading", "size": 190, "weight": 900, "colour": "#FFFFFF", "align": "left", "valign": "bottom", "uppercase": true, "stroke": "#000000", "stroke_width": 10, "line_height": 0.98}},
            {"op": "shape", "rect": {"x": M, "y": 0.91, "w": 0.2, "h": 0.015}, "fill": "brand.primary", "radius": 8}
        ]),
        ("announcement", _) => json!([
            {"op": "shape", "rect": {"x": 0, "y": 0, "w": 1, "h": 1}, "fill": "brand.primary"},
            {"op": "image", "logo": "primary", "rect": {"x": M, "y": 0.08, "w": 0.3, "h": 0.07}, "fit": "contain"},
            {"op": "text", "text": "{{headline}}", "rect": {"x": M, "y": 0.25, "w": w, "h": 0.38},
             "style": {"font": "brand.heading", "size": 130, "weight": 800, "colour": "auto", "align": "left", "valign": "bottom", "line_height": 1.05}},
            {"op": "text", "text": "{{subline}}", "rect": {"x": M, "y": 0.66, "w": w, "h": 0.14},
             "style": {"font": "brand.body", "size": 52, "colour": "auto", "align": "left", "valign": "top"}}
        ]),
        _ => return None,
    })
}

/// A design document from a template, a preset and slot values.
pub fn instantiate(
    id: &str,
    preset: &str,
    slots: &std::collections::BTreeMap<String, String>,
) -> Result<Doc> {
    let t = list().into_iter().find(|t| t.id == id).ok_or_else(|| {
        Error::invalid(format!("There is no template called \"{id}\"."))
            .recovery("Use content.templates to see them.")
    })?;
    let Some(p) = crate::presets::find(preset) else {
        return Err(Error::invalid(format!("There is no preset called \"{preset}\"."))
            .recovery("Use content.presets to see them."));
    };
    let tall = p.height >= p.width;
    if let Some(missing) = t.required.iter().find(|s| slots.get(**s).is_none_or(|v| v.trim().is_empty())) {
        return Err(Error::invalid(format!("The {} template needs a {missing}.", t.title.to_lowercase())));
    }
    let steps: Vec<super::Step> = serde_json::from_value(
        steps(id, tall)
            .or_else(|| super::posters::poster(id, f64::from(p.width) / f64::from(p.height)))
            .expect("template steps"),
    )
    .map_err(|e| Error::internal(format!("template {id}: {e}")))?;
    // Keep optional layers. The renderer skips blank text and later edits or variations
    // can fill the slot without rebuilding the design or losing custom layer positions.
    let mut values = slots.clone();
    for slot in t.slots {
        values.entry(slot.to_owned()).or_default();
    }
    Ok(Doc {
        preset: Some(preset.into()),
        background: Some("brand.background".into()),
        steps,
        template: Some(id.into()),
        slots: values,
        ..Default::default()
    })
}
