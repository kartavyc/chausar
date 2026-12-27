//! One way to measure a site from its files, used for the client's old site and for every new
//! version alike, so a before and after compare like with like. It reads files and never opens
//! an address, runs a script or follows a link outside the files it was given.

use schemars::JsonSchema;
use scraper::{ElementRef, Html, Selector};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// A phone 360 CSS pixels wide at twice the density picks the first picture this wide.
pub const PHONE_PX: u32 = 720;

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct FormMeasure {
    pub action: String,
    pub method: String,
    /// Fields a screen reader cannot name.
    pub unlabelled: Vec<String>,
    /// A checkbox the visitor must tick before sending.
    pub consent_required: bool,
    /// A hidden field that catches robots.
    pub trap: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct PageMeasure {
    pub path: String,
    pub title: Option<String>,
    pub lang: Option<String>,
    pub viewport: bool,
    pub description: bool,
    pub h1: usize,
    /// Places where a heading level is skipped, such as `h2 then h4`.
    pub heading_skips: Vec<String>,
    pub skip_link: bool,
    pub images: usize,
    pub images_no_alt: Vec<String>,
    pub images_no_size: Vec<String>,
    /// Links, pictures and styles that point inside the site at something that is not there.
    pub broken: Vec<String>,
    /// Links to other sites. Listed, never opened.
    pub outside: Vec<String>,
    /// Scripts other than structured data.
    pub scripts: usize,
    /// `@type` of each structured data block; unreadable ones are in `structured_bad`.
    pub structured: Vec<String>,
    pub structured_bad: usize,
    pub structured_data: Vec<serde_json::Value>,
    pub forms: Vec<FormMeasure>,
    /// Bytes a phone loads before scrolling: the page, its styles and pictures not marked lazy.
    pub weight_first: u64,
    /// Bytes for the whole page on a phone.
    pub weight_all: u64,
    /// Files on other sites the page loads, which were not counted.
    pub not_counted: usize,
    pub registration_shown: bool,
    #[serde(skip)]
    pub text: String,
    /// Ids on the page, for links to `#id`.
    #[serde(skip)]
    pub ids: BTreeSet<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Measure {
    pub pages: Vec<PageMeasure>,
    pub files: usize,
    pub bytes: u64,
}

/// `../a/b.html` from `x/y.html`, as a path inside the site, or `None` when it climbs out.
pub fn resolve(from: &str, href: &str) -> Option<String> {
    let href = href.split(['#', '?']).next().unwrap_or("");
    let mut parts: Vec<&str> = if href.starts_with('/') {
        vec![]
    } else {
        let mut p: Vec<&str> = from.split('/').collect();
        p.pop();
        p
    };
    for seg in href.trim_start_matches('/').split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            s => parts.push(s),
        }
    }
    let mut out = parts.join("/");
    if out.is_empty() || href.ends_with('/') {
        out = if out.is_empty() { "index.html".into() } else { format!("{out}/index.html") };
    }
    Some(percent_decode(&out))
}
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(v) = u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16)
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn sel(s: &str) -> Selector {
    Selector::parse(s).expect("a fixed selector")
}

enum Target {
    Inside(String),
    Outside(String),
    Call,
    Inline(u64),
}
fn target(from: &str, href: &str) -> Target {
    let h = href.trim();
    let lower = h.to_ascii_lowercase();
    if lower.starts_with("tel:") || lower.starts_with("mailto:") || lower.starts_with("sms:") {
        Target::Call
    } else if lower.starts_with("data:") {
        Target::Inline(h.len() as u64 * 3 / 4)
    } else if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("//")
        || lower.starts_with("javascript:")
    {
        Target::Outside(h.to_string())
    } else {
        match resolve(from, h) {
            Some(p) => Target::Inside(p),
            None => Target::Outside(h.to_string()),
        }
    }
}

fn phone_pick(srcset: &str) -> Option<String> {
    let mut c: Vec<(u32, String)> = srcset
        .split(',')
        .filter_map(|part| {
            let mut it = part.split_whitespace();
            let url = it.next()?.to_string();
            let w = it.next().and_then(|d| d.strip_suffix('w')).and_then(|n| n.parse().ok()).unwrap_or(0);
            Some((w, url))
        })
        .collect();
    c.sort();
    c.iter().find(|(w, _)| *w >= PHONE_PX).or(c.last()).map(|(_, u)| u.clone())
}

fn visible_text(doc: &Html) -> String {
    let mut out = String::new();
    for node in doc.root_element().descendants() {
        if let Some(t) = node.value().as_text() {
            let hidden = node.ancestors().any(|a| {
                a.value().as_element().is_some_and(|e| {
                    matches!(e.name(), "script" | "style" | "noscript" | "template" | "head")
                })
            });
            if !hidden {
                out.push_str(t);
                out.push(' ');
            }
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn labelled(doc: &Html, e: &ElementRef) -> bool {
    if e.value().attr("aria-label").is_some_and(|v| !v.trim().is_empty())
        || e.value().attr("aria-labelledby").is_some()
    {
        return true;
    }
    if e.ancestors().any(|a| a.value().as_element().is_some_and(|x| x.name() == "label")) {
        return true;
    }
    if let Some(id) = e.value().attr("id") {
        return doc.select(&sel("label[for]")).any(|l| l.value().attr("for") == Some(id));
    }
    false
}

pub fn page(path: &str, html: &str, files: &BTreeMap<String, Vec<u8>>) -> PageMeasure {
    let doc = Html::parse_document(html);
    let mut m = PageMeasure { path: path.into(), ..Default::default() };
    m.title = doc.select(&sel("title")).next().map(|t| t.text().collect::<String>().trim().to_string());
    m.lang = doc
        .select(&sel("html"))
        .next()
        .and_then(|h| h.value().attr("lang"))
        .map(str::to_string)
        .filter(|l| !l.is_empty());
    m.viewport = doc.select(&sel("meta[name=viewport]")).next().is_some();
    m.description = doc
        .select(&sel("meta[name=description]"))
        .next()
        .and_then(|d| d.value().attr("content"))
        .is_some_and(|c| !c.trim().is_empty());
    m.ids = doc.select(&sel("[id]")).filter_map(|e| e.value().attr("id").map(str::to_string)).collect();
    let mut last = 0usize;
    for h in doc.select(&sel("h1, h2, h3, h4, h5, h6")) {
        let n = h.value().name()[1..].parse::<usize>().unwrap_or(1);
        if n == 1 {
            m.h1 += 1;
        }
        if last > 0 && n > last + 1 {
            m.heading_skips.push(format!("h{last} then h{n}"));
        }
        last = n;
    }
    m.skip_link = doc
        .select(&sel("body a[href]"))
        .next()
        .and_then(|a| a.value().attr("href"))
        .is_some_and(|h| h.starts_with('#') && h.len() > 1);
    let size = |p: &str| files.get(p).map(|b| b.len() as u64);
    m.weight_first = html.len() as u64;
    m.weight_all = html.len() as u64;
    for l in doc.select(&sel("link[rel~=stylesheet][href]")) {
        match target(path, l.value().attr("href").unwrap_or_default()) {
            Target::Inside(p) => match size(&p) {
                Some(n) => {
                    m.weight_first += n;
                    m.weight_all += n;
                }
                None => m.broken.push(p),
            },
            Target::Inline(n) => {
                m.weight_first += n;
                m.weight_all += n;
            }
            _ => m.not_counted += 1,
        }
    }
    for s in doc.select(&sel("script")) {
        let ty = s.value().attr("type").unwrap_or("").to_ascii_lowercase();
        if ty == "application/ld+json" {
            let t: String = s.text().collect();
            match serde_json::from_str::<serde_json::Value>(&t) {
                Ok(v) => {
                    let ok =
                        v.get("@context").and_then(|c| c.as_str()).is_some_and(|c| c.contains("schema.org"));
                    match v.get("@type").and_then(|t| t.as_str()) {
                        Some(ty) if ok => m.structured.push(ty.to_string()),
                        _ => m.structured_bad += 1,
                    }
                    m.structured_data.push(v);
                }
                Err(_) => m.structured_bad += 1,
            }
        } else {
            m.scripts += 1;
            if let Some(src) = s.value().attr("src") {
                match target(path, src) {
                    Target::Inside(p) => match size(&p) {
                        Some(n) => {
                            m.weight_first += n;
                            m.weight_all += n;
                        }
                        None => m.broken.push(p),
                    },
                    _ => m.not_counted += 1,
                }
            }
        }
    }
    for img in doc.select(&sel("img")) {
        m.images += 1;
        let v = img.value();
        let src = v.attr("src").unwrap_or_default().to_string();
        if v.attr("alt").is_none() {
            m.images_no_alt.push(src.clone());
        } else if v.attr("alt").is_some_and(|a| a.trim().is_empty())
            && !img.ancestors().any(|a| {
                a.value()
                    .as_element()
                    .is_some_and(|e| e.name() == "a" && e.attr("class").is_some_and(|c| c.contains("brand")))
            })
        {
            // An empty alt says the picture is decoration; only a logo next to the name may be.
            m.images_no_alt.push(src.clone());
        }
        if v.attr("width").is_none() || v.attr("height").is_none() {
            m.images_no_size.push(src.clone());
        }
        let lazy = v.attr("loading") == Some("lazy");
        let pick = v.attr("srcset").and_then(phone_pick).unwrap_or(src.clone());
        for cand in v
            .attr("srcset")
            .map(|s| {
                s.split(',')
                    .filter_map(|c| c.split_whitespace().next().map(str::to_string))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
            .into_iter()
            .chain([src.clone()])
        {
            if let Target::Inside(p) = target(path, &cand)
                && size(&p).is_none()
                && !cand.is_empty()
            {
                m.broken.push(p);
            }
        }
        match target(path, &pick) {
            Target::Inside(p) => {
                if let Some(n) = size(&p) {
                    m.weight_all += n;
                    if !lazy {
                        m.weight_first += n;
                    }
                }
            }
            Target::Inline(n) => {
                m.weight_all += n;
                if !lazy {
                    m.weight_first += n;
                }
            }
            _ => m.not_counted += 1,
        }
    }
    for a in doc.select(&sel("a[href]")) {
        let href = a.value().attr("href").unwrap_or_default();
        if let Some(id) = href.strip_prefix('#') {
            if !id.is_empty() && !m.ids.contains(id) {
                m.broken.push(href.to_string());
            }
            continue;
        }
        match target(path, href) {
            Target::Inside(p) => {
                if !files.contains_key(&p) {
                    m.broken.push(p);
                } else if let Some((_, frag)) = href.split_once('#')
                    && !frag.is_empty()
                    && let Some(other) = files.get(&p)
                {
                    let t = String::from_utf8_lossy(other);
                    if !t.contains(&format!("id=\"{frag}\"")) {
                        m.broken.push(href.to_string());
                    }
                }
            }
            Target::Outside(u) => m.outside.push(u),
            _ => {}
        }
    }
    for f in doc.select(&sel("form")) {
        let mut fm = FormMeasure {
            action: f.value().attr("action").unwrap_or_default().to_string(),
            method: f.value().attr("method").unwrap_or("get").to_ascii_lowercase(),
            ..Default::default()
        };
        for e in f.select(&sel("input, select, textarea")) {
            let ty = e.value().attr("type").unwrap_or("text").to_ascii_lowercase();
            if matches!(ty.as_str(), "hidden" | "submit" | "button" | "reset" | "image") {
                continue;
            }
            let in_trap = e.ancestors().any(|a| {
                a.value().as_element().is_some_and(|x| {
                    x.attr("aria-hidden") == Some("true")
                        || x.attr("class").is_some_and(|c| c.split_whitespace().any(|c| c == "trap"))
                })
            });
            if in_trap {
                fm.trap = true;
            }
            if ty == "checkbox" && e.value().attr("required").is_some() {
                fm.consent_required = true;
            }
            if !labelled(&doc, &e) {
                fm.unlabelled.push(e.value().attr("name").unwrap_or("(no name)").to_string());
            }
        }
        m.forms.push(fm);
    }
    m.text = visible_text(&doc);
    let reg = regex::Regex::new(r"\b[A-Z]{1,5}[0-9]{8,16}\b").expect("a fixed pattern");
    m.registration_shown = m.text.to_ascii_uppercase().contains("RERA") && reg.is_match(&m.text);
    m.outside.sort();
    m.outside.dedup();
    m.broken.sort();
    m.broken.dedup();
    m
}

/// Every page of a site given as files.
pub fn site(files: &BTreeMap<String, Vec<u8>>) -> Measure {
    let mut out = Measure {
        files: files.len(),
        bytes: files.values().map(|b| b.len() as u64).sum(),
        ..Default::default()
    };
    for (p, b) in files {
        let lower = p.to_ascii_lowercase();
        if lower.ends_with(".html") || lower.ends_with(".htm") {
            out.pages.push(page(p, &String::from_utf8_lossy(b), files));
        }
    }
    out
}

/// What a person compares before and after, measured the same way on both.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Row {
    /// What is measured, in words.
    pub label: String,
    pub before: String,
    pub after: String,
    /// True when after is better, false when worse, none when the same or not comparable.
    pub better: Option<bool>,
}

fn kb(n: u64) -> String {
    format!("{} KB", n.div_ceil(1024))
}

pub fn compare(old: &Measure, new: &Measure) -> Vec<Row> {
    let heaviest = |m: &Measure| m.pages.iter().map(|p| p.weight_first).max().unwrap_or(0);
    let count = |m: &Measure, f: fn(&PageMeasure) -> usize| m.pages.iter().map(f).sum::<usize>();
    let share = |m: &Measure, f: fn(&PageMeasure) -> bool| {
        format!("{} of {}", m.pages.iter().filter(|p| f(p)).count(), m.pages.len())
    };
    let lower = |a: u64, b: u64| {
        if b < a {
            Some(true)
        } else if b > a {
            Some(false)
        } else {
            None
        }
    };
    let frac = |m: &Measure, f: fn(&PageMeasure) -> bool| {
        if m.pages.is_empty() {
            0.0
        } else {
            m.pages.iter().filter(|p| f(p)).count() as f64 / m.pages.len() as f64
        }
    };
    let higher_share = |f: fn(&PageMeasure) -> bool| {
        let (a, b) = (frac(old, f), frac(new, f));
        if b > a {
            Some(true)
        } else if b < a {
            Some(false)
        } else {
            None
        }
    };
    let mut rows = vec![
        Row {
            label: "Pages".into(),
            before: old.pages.len().to_string(),
            after: new.pages.len().to_string(),
            better: None,
        },
        Row {
            label: "Heaviest page on a phone, before scrolling".into(),
            before: kb(heaviest(old)),
            after: kb(heaviest(new)),
            better: lower(heaviest(old), heaviest(new)),
        },
    ];
    type Metric<T> = (&'static str, fn(&PageMeasure) -> T);
    let checks: [Metric<usize>; 4] = [
        ("Pictures without alt text", |p| p.images_no_alt.len()),
        ("Pictures without a set size", |p| p.images_no_size.len()),
        ("Links that lead nowhere", |p| p.broken.len()),
        ("Scripts the page needs", |p| p.scripts),
    ];
    for (label, f) in checks {
        let (a, b) = (count(old, f) as u64, count(new, f) as u64);
        rows.push(Row {
            label: label.into(),
            before: a.to_string(),
            after: b.to_string(),
            better: lower(a, b),
        });
    }
    let shares: [Metric<bool>; 6] = [
        ("Pages that say their language", |p| p.lang.is_some()),
        ("Pages sized for phones", |p| p.viewport),
        ("Pages with one main heading", |p| p.h1 == 1),
        ("Pages with structured data", |p| !p.structured.is_empty()),
        ("Pages with an enquiry form that asks for consent", |p| p.forms.iter().any(|f| f.consent_required)),
        ("Pages that show a RERA registration number", |p| p.registration_shown),
    ];
    for (label, f) in shares {
        rows.push(Row {
            label: label.into(),
            before: share(old, f),
            after: share(new, f),
            better: higher_share(f),
        });
    }
    let outside = |m: &Measure| m.pages.iter().map(|p| p.not_counted).sum::<usize>();
    rows.push(Row {
        label: "Files from other sites, not counted in the weight".into(),
        before: outside(old).to_string(),
        after: outside(new).to_string(),
        better: None,
    });
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paths_resolve_inside_the_site() {
        assert_eq!(resolve("hi/listings/a.html", "../../style.css").as_deref(), Some("style.css"));
        assert_eq!(resolve("index.html", "listings/a.html#x").as_deref(), Some("listings/a.html"));
        assert_eq!(resolve("a/b.html", "/c.html").as_deref(), Some("c.html"));
        assert_eq!(resolve("a.html", "../../x"), None);
        assert_eq!(resolve("a/b.html", "./").as_deref(), Some("a/index.html"));
        assert_eq!(resolve("index.html", "My%20Page.html").as_deref(), Some("My Page.html"));
    }
    #[test]
    fn a_page_is_measured() {
        let mut files = BTreeMap::new();
        files.insert("s.css".to_string(), vec![0u8; 2048]);
        files.insert("p.jpg".to_string(), vec![0u8; 50_000]);
        let html = r##"<!doctype html><html lang="en"><head><meta name="viewport" content="x"><link rel="stylesheet" href="s.css"><script src="https://cdn.example/x.js"></script></head>
<body><a href="#main">Skip</a><h1>A</h1><h3>B</h3><img src="p.jpg"><img src="gone.jpg" alt="x" width="1" height="1" loading="lazy">
<a href="nowhere.html">x</a><a href="https://other.example/">o</a><form action="/f"><input name="n"><label>Phone <input name="p"></label></form><main id="main">RERA P52100012345</main></body></html>"##;
        files.insert("index.html".into(), html.as_bytes().to_vec());
        let m = page("index.html", html, &files);
        assert_eq!(m.h1, 1);
        assert_eq!(m.heading_skips, vec!["h1 then h3"]);
        assert!(m.skip_link);
        assert_eq!(m.images_no_alt, vec!["p.jpg"]);
        assert_eq!(m.images_no_size, vec!["p.jpg"]);
        assert!(m.broken.contains(&"nowhere.html".to_string()) && m.broken.contains(&"gone.jpg".to_string()));
        assert_eq!(m.scripts, 1);
        assert_eq!(m.not_counted, 1);
        assert_eq!(m.forms[0].unlabelled, vec!["n"]);
        assert!(!m.forms[0].consent_required);
        assert!(m.registration_shown);
        assert_eq!(m.weight_first, html.len() as u64 + 2048 + 50_000);
    }
}
