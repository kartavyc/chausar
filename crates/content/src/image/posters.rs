//! Illustrated layouts that need no imports. Keep every element editable, including the artwork.
//! Sizes are fractions of the final artboard. Round elements account for its aspect ratio.
use serde_json::{Value, json};

fn oval(x: f64, y: f64, w: f64, h: f64, fill: &str) -> Value {
    json!({"op":"shape","shape":"ellipse","rect":{"x":x,"y":y,"w":w,"h":h},"fill":fill})
}

pub fn poster(id: &str, aspect: f64) -> Option<Value> {
    let wide = aspect > 1.;
    let story = aspect < 0.65;
    let mut steps = Vec::new();
    let (ink, align, x, y, w, h, size) = match id {
        "horizon" => {
            steps.push(json!({"op":"gradient","from":"#FFF4D4","to":"#FFAA75","angle":90}));
            let sun = if wide { 0.26 } else { 0.36 };
            let centre = if wide { 0.76 } else { 0.50 };
            steps.push(oval(centre - sun / 2., 0.66 - sun * aspect, sun, sun * aspect, "#FF5428"));
            steps.extend([
                oval(0.44, 0.53, 1.36, 0.79, "#EB7847"),
                oval(-0.75, 0.56, 1.52, 0.78, "#C84A37"),
                oval(0.16, 0.66, 1.52, 0.67, "#713A51"),
                oval(-0.64, 0.72, 1.39, 0.62, "#393350"),
                oval(0.33, 0.85, 1.1, 0.43, "#212641"),
            ]);
            if wide {
                ("#422338", "left", 0.055, 0.12, 0.49, 0.30, 103)
            } else {
                (
                    "#422338",
                    "centre",
                    0.064,
                    if story { 0.14 } else { 0.068 },
                    0.872,
                    if story { 0.17 } else { 0.14 },
                    148,
                )
            }
        }
        "orbit" => {
            steps.push(json!({"op":"gradient","from":"#28165D","to":"#120D22","angle":125}));
            for i in 0..8 {
                let n = f64::from(i);
                let diam = if wide { 0.51 } else { 0.84 };
                let w = diam * (1.0 - n * 0.07);
                let cx = (if wide { 0.747 } else { 0.50 }) + n * 0.018;
                let cy = if wide { 0.52 } else { 0.738 };
                steps.push(oval(
                    cx - w / 2.,
                    cy - w * aspect / 2.,
                    w,
                    w * aspect,
                    if i % 2 == 0 { "#C1AAFF" } else { "#211546" },
                ));
            }
            let dot = if wide { 0.1 } else { 0.16 };
            steps.push(oval(
                if wide { 0.82 } else { 0.55 },
                (if wide { 0.52 } else { 0.738 }) - dot * aspect / 2.,
                dot,
                dot * aspect,
                "#D6FF56",
            ));
            if wide {
                ("#F8F2FF", "left", 0.055, 0.23, 0.405, 0.33, 96)
            } else {
                ("#F8F2FF", "left", 0.062, if story { 0.14 } else { 0.042 }, 0.876, 0.17, 166)
            }
        }
        "bloom" => {
            steps.push(json!({"op":"gradient","from":"#E0F1ED","to":"#95D8D5","angle":60}));
            let diam = if wide { 0.36 } else { 0.44 };
            let cx = if wide { 0.26 } else { 0.5 };
            let cy = if wide { 0.5 } else { 0.32 };
            for i in 0..8 {
                let theta = f64::from(i) * std::f64::consts::FRAC_PI_4;
                let a = diam * 0.46;
                steps.push(oval(
                    cx + diam * 0.4 * theta.cos() - a / 2.,
                    cy + aspect * (diam * 0.4 * theta.sin() - a / 2.),
                    a,
                    a * aspect,
                    "#F84721",
                ));
            }
            steps.push(oval(
                cx - diam * 0.28,
                cy - diam * aspect * 0.28,
                diam * 0.56,
                diam * aspect * 0.56,
                "#FFE384",
            ));
            if wide {
                ("#112D2C", "left", 0.54, 0.26, 0.41, 0.32, 92)
            } else {
                ("#112D2C", "centre", 0.065, if story { 0.51 } else { 0.615 }, 0.87, 0.19, 138)
            }
        }
        _ => return None,
    };
    let logo_x = if align == "centre" { 0.39 } else { x };
    let logo_y = if id == "bloom" {
        0.06
    } else if wide {
        0.82
    } else {
        0.90
    };
    steps.extend([
        json!({"op":"image","logo":"primary","rect":{"x":logo_x,"y":logo_y,"w":0.22,"h":0.065},"fit":"contain"}),
        json!({"op":"text","text":"{{headline}}","rect":{"x":x,"y":y,"w":w,"h":h},
            "style":{"font":"brand.heading","size":size,"weight":800,"colour":ink,"align":align,"valign":"bottom","line_height":1.03}}),
        json!({"op":"text","text":"{{subline}}","rect":{"x":x,"y":y+h+0.018,"w":w,"h":if wide {0.11} else {0.074}},
            "style":{"font":"brand.body","size":if wide {34} else {48},"weight":500,"colour":ink,"align":align,"valign":"top","line_height":1.1}}),
    ]);
    Some(Value::Array(steps))
}
