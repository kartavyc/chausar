//! A small presentation language for the isolated frame. Build rules from
//! recognised selectors and values. No URL syntax, escapes, generated content,
//! positioning, hiding, animation or arbitrary functions reach the browser.
use super::{Error, Result, complex};

fn invalid() -> Error {
    Error::invalid("This report uses a style we cannot show.")
        .recovery("Use simple headings or classes with colours, spacing, borders, grid or flex. Remove imports, links and effects.")
}

pub(super) fn name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn selector(s: &str) -> Result<String> {
    let mut out = String::new();
    if s.is_empty() || s.len() > 160 || s.split_ascii_whitespace().count() > 10 {
        return Err(invalid());
    }
    for part in s.split_ascii_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        if matches!(part, ":root" | "*" | ">") {
            out.push_str(part);
            continue;
        }
        let (target, pseudo) = part.split_once(':').unwrap_or((part, ""));
        if target.is_empty()
            || !matches!(pseudo, "" | "first-child" | "last-child" | "nth-child(even)" | "nth-child(odd)")
        {
            return Err(invalid());
        }
        for token in target.split_inclusive(['.', '#']) {
            let atom = token.trim_end_matches(['.', '#']);
            if !atom.is_empty() && !name(atom) {
                return Err(invalid());
            }
            out.push_str(atom);
            if token.ends_with('.') {
                out.push_str(".r-");
            } else if token.ends_with('#') {
                // Never create an author-controlled DOM ID.
                out.push_str(".i-");
            }
        }
        if !pseudo.is_empty() {
            out.push(':');
            out.push_str(pseudo);
        }
    }
    Ok(out)
}

fn number(value: &str, low: f32, high: f32) -> bool {
    value.bytes().all(|b| b.is_ascii_digit() || b == b'.' || b == b'-')
        && value.parse::<f32>().is_ok_and(|v| (low..=high).contains(&v))
}

fn length(s: &str) -> bool {
    s == "0"
        || [("px", 2048.), ("rem", 128.), ("em", 100.), ("%", 100.), ("vw", 100.)]
            .iter()
            .any(|(unit, max)| s.strip_suffix(unit).is_some_and(|n| number(n, 0., *max)))
}

fn list(s: &str, max: usize, item: impl Fn(&str) -> bool) -> bool {
    let mut parts = s.split_ascii_whitespace();
    (1..=max).contains(&parts.clone().count()) && parts.all(item)
}

pub(super) fn colour(s: &str) -> bool {
    if let Some(hex) = s.strip_prefix('#') {
        return matches!(hex.len(), 3 | 6) && hex.bytes().all(|b| b.is_ascii_hexdigit());
    }
    if let Some(rgb) = s.strip_prefix("rgb(").and_then(|s| s.strip_suffix(')')) {
        return rgb.split(',').count() == 3 && rgb.split(',').all(|v| v.trim().parse::<u8>().is_ok());
    }
    matches!(
        s,
        "black"
            | "white"
            | "gray"
            | "grey"
            | "silver"
            | "red"
            | "green"
            | "blue"
            | "navy"
            | "teal"
            | "maroon"
            | "orange"
            | "purple"
            | "yellow"
            | "currentcolor"
            | "inherit"
    )
}

fn paint(s: &str) -> bool {
    colour(s) || s.strip_prefix("var(--").and_then(|s| s.strip_suffix(')')).is_some_and(name)
}

fn track(s: &str) -> bool {
    if let Some(pair) = s.strip_prefix("minmax(").and_then(|v| v.strip_suffix(')')) {
        return pair.split_once(',').is_some_and(|(a, b)| length(a.trim()) && fraction(b.trim()));
    }
    length(s) || fraction(s) || s == "auto"
}

fn fraction(s: &str) -> bool {
    s.strip_suffix("fr").is_some_and(|n| number(n, 0.1, 12.))
}

fn grid(s: &str) -> bool {
    if let Some(repeat) = s.strip_prefix("repeat(").and_then(|v| v.strip_suffix(')')) {
        return repeat.split_once(',').is_some_and(|(count, size)| {
            (matches!(count.trim(), "auto-fit" | "auto-fill")
                || count.trim().parse::<u8>().is_ok_and(|n| (1..=12).contains(&n)))
                && track(size.trim())
        });
    }
    list(s, 12, track)
}

fn allowed(key: &str, s: &str) -> bool {
    match key {
        "color" | "background" | "background-color" | "border-color" => paint(s),
        _ if key.strip_prefix("--").is_some_and(name) => colour(s),
        "display" => matches!(s, "block" | "inline" | "inline-block" | "grid" | "flex" | "inline-flex"),
        "flex-direction" => matches!(s, "row" | "column"),
        "flex-wrap" => matches!(s, "wrap" | "nowrap"),
        "flex" => list(s, 3, |v| number(v, 0., 12.) || length(v) || v == "auto"),
        "grid-template-columns" => grid(s),
        "align-items" | "justify-content" | "place-items" => matches!(
            s,
            "center"
                | "start"
                | "end"
                | "flex-start"
                | "flex-end"
                | "stretch"
                | "baseline"
                | "space-between"
                | "space-evenly"
                | "space-around"
        ),
        "box-sizing" => s == "border-box",
        "gap" | "row-gap" | "column-gap" | "padding" | "padding-inline" | "padding-block" | "padding-top"
        | "padding-right" | "padding-bottom" | "padding-left" | "border-radius" | "border-spacing" => {
            list(s, 4, length)
        }
        "margin" | "margin-top" | "margin-bottom" | "margin-left" | "margin-right" | "margin-inline"
        | "margin-block" => list(s, 4, |v| length(v) || v == "auto"),
        "width" | "max-width" | "min-width" | "height" | "min-height" => length(s) || s == "auto",
        "border" | "border-top" | "border-bottom" | "border-left" | "border-right" => {
            list(s, 3, |v| length(v) || paint(v) || matches!(v, "solid" | "dashed" | "dotted" | "none"))
        }
        "border-collapse" => matches!(s, "collapse" | "separate"),
        "text-align" => matches!(s, "left" | "right" | "center" | "start" | "end" | "justify"),
        "vertical-align" => matches!(s, "middle" | "top" | "bottom" | "baseline"),
        "text-transform" => matches!(s, "uppercase" | "lowercase" | "capitalize" | "none"),
        "font-size" => {
            s.strip_suffix("px").is_some_and(|n| number(n, 10., 96.))
                || ["rem", "em"].iter().any(|unit| s.strip_suffix(unit).is_some_and(|n| number(n, 0.65, 6.)))
                || s.strip_suffix('%').is_some_and(|n| number(n, 65., 300.))
        }
        "font-weight" => matches!(s, "normal" | "bold" | "bolder") || number(s, 100., 1000.),
        "font-style" => matches!(s, "normal" | "italic"),
        "font-variant-numeric" => s == "tabular-nums",
        "font-family" => s.split(',').all(|font| {
            let font = font.trim().trim_matches(['\'', '"']);
            !font.is_empty() && font.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b' ' | b'-'))
        }),
        "line-height" => number(s, 1., 3.) || s.strip_suffix("px").is_some_and(|n| number(n, 12., 120.)),
        "letter-spacing" => {
            s == "0"
                || s.strip_suffix("em").is_some_and(|n| number(n, -0.08, 1.))
                || s.strip_suffix("px").is_some_and(|n| number(n, -1., 12.))
        }
        _ => false,
    }
}

// Old reports may contain inline styles that were previously discarded.
// Continue discarding unsupported inline declarations on those documents.
pub(super) fn declarations(raw: &str, strict: bool) -> Result<(String, usize)> {
    let mut skipped = 0;
    let mut out = String::new();
    for part in raw.split(';').map(str::trim).filter(|p| !p.is_empty()) {
        let (key, val) = part.split_once(':').unwrap_or_default();
        let key = key.trim().to_ascii_lowercase();
        let val = val.trim().to_ascii_lowercase();
        if val.len() <= 200 && allowed(&key, &val) {
            out.push_str(&key);
            out.push(':');
            if key == "font-family" {
                out.push_str(&val.replace(['\'', '"'], ""));
            } else {
                out.push_str(&val);
            }
            out.push(';');
        } else if strict {
            return Err(invalid());
        } else {
            skipped += 1;
        }
    }
    Ok((out, skipped))
}

pub(super) fn stylesheet(raw: &str) -> Result<String> {
    let mut css = String::new();
    // Comments separate tokens. Never splice adjacent words together.
    let mut clean = String::new();
    let mut rest = raw;
    while let Some((before, comment)) = rest.split_once("/*") {
        clean.push_str(before);
        clean.push(' ');
        rest = comment.split_once("*/").ok_or_else(invalid)?.1;
    }
    clean.push_str(rest);
    let mut rest = clean.trim();
    let mut media = false;
    let mut count = 0;
    let mut rule = 0;
    while !rest.is_empty() {
        if media && rest.starts_with('}') {
            css.push('}');
            media = false;
            rest = rest[1..].trim_start();
            continue;
        }
        let (header, tail) = rest.split_once('{').ok_or_else(invalid)?;
        if let Some(condition) = header.strip_prefix("@media") {
            let pair =
                condition.trim().strip_prefix('(').and_then(|s| s.strip_suffix(')')).ok_or_else(invalid)?;
            let (key, value) = pair.split_once(':').ok_or_else(invalid)?;
            let supported = match key.trim() {
                "min-width" | "max-width" => length(value.trim()),
                "prefers-color-scheme" => matches!(value.trim(), "dark" | "light"),
                _ => false,
            };
            if media || !supported {
                return Err(invalid());
            }
            css.push_str(&format!("@media ({key}:{value}){{"));
            media = true;
            rest = tail.trim_start();
            continue;
        }
        rule += 1;
        let (block, tail) = tail.split_once('}').ok_or_else(invalid)?;
        for (i, s) in header.split(',').enumerate() {
            count += 1;
            if count > 256 {
                return Err(complex());
            }
            if i > 0 {
                css.push(',');
            }
            css.push_str(&selector(s.trim())?);
        }
        css.push('{');
        let (properties, _) = declarations(block, true).map_err(|e| {
            Error::invalid(format!("Check style rule {rule}. It uses a setting we cannot show."))
                .recovery(e.recovery.unwrap_or_default())
        })?;
        css.push_str(&properties);
        css.push('}');
        rest = tail.trim_start();
    }
    if media {
        return Err(invalid());
    }
    Ok(css)
}
