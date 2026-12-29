//! Rebuild static SVG plots with numeric geometry. No resource references,
//! embedded documents, filters, CSS, animation or interactive elements.
use super::{Error, MAX_DEPTH, Result, complex, esc, style};
use scraper::{ElementRef, Node};

fn invalid() -> Error {
    Error::invalid("Use a static chart with a viewBox, simple shapes and text labels.")
        .recovery("Remove links, images, scripts and effects from the chart, or use a table instead.")
}

fn coordinate(v: &str) -> bool {
    v.len() <= 16 && v.parse::<f32>().is_ok_and(|n| n.abs() <= 100_000.)
}

fn values(s: &str) -> impl Iterator<Item = &str> + Clone {
    s.split(|c: char| c == ',' || c.is_ascii_whitespace()).filter(|v| !v.is_empty())
}

fn attribute(key: &str, value: &str) -> bool {
    match key {
        "viewBox" => {
            let mut parts = values(value);
            if parts.clone().count() != 4 || !parts.clone().all(coordinate) {
                return false;
            }
            let width = parts.nth(2).and_then(|n| n.parse::<f32>().ok()).unwrap_or_default();
            let height = parts.next().and_then(|n| n.parse::<f32>().ok()).unwrap_or_default();
            width >= 1. && height >= 1. && height <= width * 4.
        }
        "points" => {
            let count = values(value).count();
            (4..=1024).contains(&count) && count.is_multiple_of(2) && values(value).all(coordinate)
        }
        "fill" | "stroke" => value == "none" || style::colour(&value.to_ascii_lowercase()),
        "text-anchor" => matches!(value, "start" | "middle" | "end"),
        "stroke-linecap" => matches!(value, "round" | "square" | "butt"),
        "stroke-linejoin" => matches!(value, "round" | "bevel" | "miter"),
        "x" | "y" | "x1" | "x2" | "y1" | "y2" | "cx" | "cy" | "r" | "rx" | "ry" | "width" | "height"
        | "stroke-width" | "font-size" | "font-weight" => coordinate(value),
        _ => false,
    }
}

pub(super) fn write(node: ElementRef<'_>, out: &mut String, depth: usize, root: bool) -> Result<()> {
    if depth > MAX_DEPTH {
        return Err(complex());
    }
    let elem = node.value();
    let tag = elem.name();
    if &*elem.name.ns != "http://www.w3.org/2000/svg"
        || if root {
            tag != "svg" || elem.attr("viewBox").is_none()
        } else {
            !matches!(
                tag,
                "title"
                    | "desc"
                    | "text"
                    | "g"
                    | "rect"
                    | "line"
                    | "circle"
                    | "ellipse"
                    | "polyline"
                    | "polygon"
            )
        }
    {
        return Err(invalid());
    }
    out.push('<');
    out.push_str(tag);
    if root {
        out.push_str(r#" role="img" style="display:block;width:100%;height:auto""#);
    }
    for (key, value) in elem.attrs() {
        if root && matches!(key, "xmlns" | "width" | "height" | "role") {
            continue;
        }
        if !(attribute(key, value) || root && key == "aria-label") {
            return Err(invalid());
        }
        out.push_str(&format!(" {key}=\"{}\"", esc(value)));
    }
    out.push('>');
    for child in node.children() {
        if let Some(next) = ElementRef::wrap(child) {
            if !matches!(tag, "svg" | "g") {
                return Err(invalid());
            }
            write(next, out, depth + 1, false)?;
        } else if let Node::Text(text) = child.value()
            && !text.trim().is_empty()
        {
            if !matches!(tag, "title" | "desc" | "text") {
                return Err(invalid());
            }
            out.push_str(&esc(text));
        }
    }
    out.push_str(&format!("</{tag}>"));
    Ok(())
}
