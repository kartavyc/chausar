//! What must hold before a site is handed over, decided by code on the record and on the built
//! files. A blocking finding stops the handover; a warning is shown with it.

use super::design;
use super::measure::Measure;
use super::model::*;
use super::render::Files;
use super::words;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Blocking,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "SiteFinding")]
pub struct Finding {
    pub level: Level,
    /// A fixed word for programs, such as `broken_link`.
    pub code: String,
    /// The file it was found in, when it is about one page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
    /// What is wrong, in plain words.
    pub problem: String,
    /// What to do about it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
}
fn block(code: &str, page: Option<&str>, problem: String, fix: &str) -> Finding {
    Finding {
        level: Level::Blocking,
        code: code.into(),
        page: page.map(str::to_string),
        problem,
        fix: Some(fix.into()),
    }
}
fn warn(code: &str, page: Option<&str>, problem: String, fix: &str) -> Finding {
    Finding {
        level: Level::Warning,
        code: code.into(),
        page: page.map(str::to_string),
        problem,
        fix: Some(fix.into()),
    }
}

/// A text as stored, with whether a person approved it.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct TextState {
    pub key: String,
    pub lang: Lang,
    pub text: String,
    pub approved: bool,
}

/// The texts a site needs, worked out from the record.
pub fn required(b: &SiteBody) -> Vec<String> {
    let mut k = vec!["home.headline".to_string(), "home.intro".into(), "privacy.body".into()];
    if b.home.contains(&Section::About) {
        k.push("about.body".into());
    }
    if b.form.mode != FormMode::LinksOnly {
        k.push("form.consent".into());
    }
    k.extend(b.claims.iter().map(|c| format!("claim.{}", c.id)));
    k
}
/// Texts a site may also have.
pub fn optional(b: &SiteBody) -> Vec<String> {
    let mut k = vec!["contact.note".to_string()];
    k.extend(b.listings.iter().map(|l| format!("listing.{}.description", l.id)));
    k
}

/// Words that make a claim someone could rely on. In English and Hindi, as whole words or phrases.
const CLAIMS: &[&str] = &[
    "guarantee",
    "guaranteed",
    "assured",
    "assured returns",
    "returns",
    "return on investment",
    "roi",
    "100%",
    "risk-free",
    "risk free",
    "safe investment",
    "best",
    "no. 1",
    "number one",
    "#1",
    "award",
    "award-winning",
    "trusted by",
    "happy families",
    "happy customers",
    "satisfied customers",
    "years of experience",
    "lowest price",
    "cheapest",
    "only few left",
    "limited units",
    "selling fast",
    "गारंटी",
    "सुनिश्चित",
    "रिटर्न",
    "मुनाफ़ा",
    "मुनाफा",
    "सर्वश्रेष्ठ",
    "नंबर 1",
    "नंबर वन",
    "पुरस्कार",
    "खुश परिवार",
    "संतुष्ट ग्राहक",
    "साल का अनुभव",
    "वर्षों का अनुभव",
    "सबसे सस्ता",
    "जोखिम मुक्त",
];
/// Never on a site, whatever record stands behind it.
const NEVER: &[&str] = &[
    "guarantee",
    "guaranteed",
    "assured returns",
    "assured return",
    "risk-free",
    "risk free",
    "rera approved",
    "approved by rera",
    "rera-approved",
    "गारंटी",
    "सुनिश्चित रिटर्न",
    "जोखिम मुक्त",
    "rera स्वीकृत",
];
const SAMPLE: &[&str] = &[
    "lorem",
    "ipsum",
    "todo",
    "tbd",
    "xxx",
    "{{",
    "}}",
    "example.com",
    "example.in",
    "your company",
    "company name",
    "your name here",
    "placeholder",
    "sample text",
    "dummy",
    "test listing",
    "9999999999",
    "1234567890",
    "insert ",
    "[name]",
    "[city]",
];

fn has(text: &str, word: &str) -> bool {
    let t = text.to_lowercase();
    let w = word.to_lowercase();
    let alnum = |c: char| c.is_alphanumeric();
    let mut from = 0;
    while let Some(i) = t[from..].find(&w) {
        let at = from + i;
        let before = t[..at].chars().next_back();
        let after = t[at + w.len()..].chars().next();
        let edge_ok = |c: Option<char>, side: Option<char>| match (c, side) {
            (Some(c), Some(s)) => !(alnum(c) && alnum(s)),
            _ => true,
        };
        if edge_ok(before, w.chars().next()) && edge_ok(after, w.chars().next_back()) {
            return true;
        }
        from = at + w.len().max(1);
    }
    false
}
/// Counts like "500+ families" or "20 years".
fn counts(text: &str) -> bool {
    let re = regex::Regex::new(r"(?i)\b\d[\d,]*\s*\+|\b\d+\s*(years|families|homes sold|clients|customers|projects delivered|साल|वर्ष|परिवार|ग्राहक)").expect("a fixed pattern");
    re.is_match(text)
}

fn lang_name(l: Lang) -> &'static str {
    match l {
        Lang::En => "English",
        Lang::Hi => "Hindi",
    }
}

/// Checks on the record and its texts, before files exist.
pub fn record(b: &SiteBody, texts: &[TextState]) -> Vec<Finding> {
    let mut out = vec![];
    let get = |k: &str, l: Lang| texts.iter().find(|t| t.key == k && t.lang == l);
    for k in required(b) {
        for &l in &b.languages {
            match get(&k, l) {
                None => out.push(block(
                    "text_missing",
                    None,
                    format!("The text {k} in {} is missing.", lang_name(l)),
                    "Propose it, then approve it.",
                )),
                Some(t) if !t.approved => out.push(block(
                    "text_not_approved",
                    None,
                    format!("The text {k} in {} is waiting for approval.", lang_name(l)),
                    "Read it and approve it, or change it.",
                )),
                _ => {}
            }
        }
    }
    for k in optional(b) {
        for &l in &b.languages {
            if let Some(t) = get(&k, l)
                && !t.approved
            {
                out.push(warn(
                    "text_not_approved",
                    None,
                    format!("The text {k} in {} is waiting for approval and is left out.", lang_name(l)),
                    "Approve it to show it.",
                ));
            }
        }
    }
    // A registration is a number, not a seal of approval, whichever authority's name is used.
    let approved = regex::Regex::new(
        r"(?i)rera[\s-]*(approved|certified|sanctioned|स्वीकृत|प्रमाणित)|(approved|certified) by \w*rera",
    )
    .expect("a fixed pattern");
    // Every text in every language, approved or not: an unapproved one would only be shown later.
    for t in texts {
        let claim_key = t.key.starts_with("claim.");
        if let Some(m) = approved.find(&t.text) {
            out.push(block(
                "forbidden_claim",
                None,
                format!(
                    "The text {} ({}) says \"{}\", which a site may never say.",
                    t.key,
                    lang_name(t.lang),
                    m.as_str()
                ),
                "Take it out. Show the registration number instead.",
            ));
        }
        for w in NEVER.iter().filter(|w| !w.contains("rera")) {
            if has(&t.text, w) {
                out.push(block(
                    "forbidden_claim",
                    None,
                    format!(
                        "The text {} ({}) says \"{w}\", which a site may never say.",
                        t.key,
                        lang_name(t.lang)
                    ),
                    "Take it out. For a registration, show the registered number instead.",
                ));
            }
        }
        if !claim_key {
            if let Some(w) = CLAIMS.iter().find(|w| !NEVER.contains(w) && has(&t.text, w)) {
                out.push(block(
                    "claim_without_source",
                    None,
                    format!(
                        "The text {} ({}) makes a claim (\"{w}\") that no record backs.",
                        t.key,
                        lang_name(t.lang)
                    ),
                    "Remove it, or add it as a claim that names the record it comes from.",
                ));
            } else if counts(&t.text) {
                out.push(block(
                    "claim_without_source",
                    None,
                    format!("The text {} ({}) gives a count that no record backs.", t.key, lang_name(t.lang)),
                    "Remove the number, or add it as a claim that names the record it comes from.",
                ));
            }
        }
        if let Some(s) = SAMPLE.iter().find(|s| has(&t.text, s)) {
            out.push(block(
                "sample_text",
                None,
                format!("The text {} ({}) still has sample words (\"{s}\").", t.key, lang_name(t.lang)),
                "Write the real words.",
            ));
        }
    }
    let biz = &b.business;
    let fields = [
        ("name", biz.name.as_str()),
        ("phone", biz.phone.as_str()),
        ("office", biz.office.as_str()),
        ("city", biz.city.as_str()),
        ("state", biz.state.as_str()),
    ];
    for (f, v) in fields {
        if v.trim().is_empty() {
            out.push(block(
                "business_missing",
                None,
                format!("The business's {f} is missing."),
                "Fill it in on the site's record.",
            ));
        } else if let Some(s) = SAMPLE.iter().find(|s| has(v, s)) {
            out.push(block(
                "sample_text",
                None,
                format!("The business's {f} still has sample words (\"{s}\")."),
                "Write the real value.",
            ));
        }
    }
    if !biz.phone.trim().is_empty() && super::render::digits(&biz.phone).len() < 11 {
        out.push(block(
            "phone",
            None,
            "The phone number needs its country code, such as +91.".into(),
            "Write it as +91 followed by the number.",
        ));
    }
    if let Some(e) = &biz.email
        && (!e.contains('@') || !e.contains('.') || e.contains(' '))
    {
        out.push(block(
            "email",
            None,
            format!("\"{e}\" is not an email address."),
            "Correct it or leave it out.",
        ));
    }
    if biz.agent_registration.as_ref().is_none_or(|r| r.number.trim().is_empty()) {
        out.push(warn(
            "no_agent_registration",
            None,
            "The broker's own RERA agent registration is not on the site.".into(),
            "Add it if the broker has one; most states require agents to register.",
        ));
    }
    for r in biz.agent_registration.iter().chain(b.listings.iter().filter_map(|l| l.registration.as_ref())) {
        if !r.number.trim().is_empty() && !r.website.starts_with("https://") {
            out.push(block(
                "registration_website",
                None,
                format!("The authority's website for {} must be an https address.", r.number),
                "Copy the address from the authority's own site.",
            ));
        }
    }
    let (_, held) = b.shown();
    for (l, why) in held {
        let title = words::title(Lang::En, l);
        out.push(warn(
            "held_back",
            None,
            match why {
                Hold::NoRegistration => format!(
                    "{title} is held back: its record says a RERA registration is required and none is given."
                ),
                Hold::NotChecked => format!(
                    "{title} is held back: nobody has looked up its RERA number on the authority's site yet."
                ),
            },
            "Add the number and the day it was checked, or leave it off the site.",
        ));
    }
    for l in &b.listings {
        if l.photos.is_empty() {
            out.push(warn(
                "no_photos",
                None,
                format!("{} has no photos.", words::title(Lang::En, l)),
                "Ask the client for photos they own.",
            ));
        }
    }
    for c in &b.claims {
        if c.source.kind.trim().is_empty() || c.source.id.trim().is_empty() {
            out.push(block(
                "claim_without_source",
                None,
                format!("The claim {} names no record it comes from.", c.id),
                "Name the record, or remove the claim.",
            ));
        }
        if c.kind == ClaimKind::Testimonial && c.by.as_deref().is_none_or(|s| s.trim().is_empty()) {
            out.push(block(
                "testimonial_unnamed",
                None,
                format!("The testimonial {} does not say how its author agreed to be named.", c.id),
                "Add how they agreed to be named, such as a first name and area.",
            ));
        }
    }
    let p = design::palette(b.design.style, b.design.brand.as_deref());
    for (what, fg, bg, large) in design::pairs(&p) {
        let r = design::contrast(fg, bg);
        let need = if large { 3.0 } else { 4.5 };
        if r < need {
            out.push(block(
                "contrast",
                None,
                format!("The {what} read at {r:.1} to 1, less than {need:.1}."),
                "Choose a darker brand colour.",
            ));
        }
    }
    if b.domain.is_none() {
        out.push(warn(
            "no_domain",
            None,
            "The site has no domain yet, so it has no sitemap or canonical addresses.".into(),
            "Add the domain the client will use.",
        ));
    }
    out
}

/// Where the form sends, and whether that still works after the handover.
pub fn form(b: &SiteBody, base: Option<&str>) -> Vec<Finding> {
    match b.form.mode {
        FormMode::Chausar => match base {
            Some(u) if u.starts_with("https://") => vec![warn(
                "form_needs_chausar",
                None,
                format!(
                    "Enquiries arrive only while this Chausar is running and reachable at {u}. While it is off, a visitor's form cannot send; the call and WhatsApp links still work."
                ),
                "Keep this Chausar running where that address leads, or use the client's own form service.",
            )],
            _ => vec![block(
                "form_unreachable",
                None,
                "The form would send enquiries to this computer, which visitors cannot reach.".into(),
                "Set the https address where this Chausar is reachable, or use the client's form service, or links only.",
            )],
        },
        FormMode::Service => match &b.form.action {
            Some(a) if a.starts_with("https://") => vec![warn(
                "form_untested",
                None,
                "Enquiries go to the client's own form service, which Chausar cannot test without sending."
                    .into(),
                "After upload, send one test enquiry and see it arrive.",
            )],
            _ => vec![block(
                "form_action",
                None,
                "The client's form service needs an https address.".into(),
                "Copy the address their form service gave them.",
            )],
        },
        FormMode::LinksOnly => vec![warn(
            "no_form",
            None,
            "The site has no form; visitors can only call, WhatsApp or email.".into(),
            "Fine for a small broker. Add a form when someone can answer enquiries.",
        )],
    }
}

/// Bytes a phone loads before scrolling, at most.
pub const FIRST_VIEW: u64 = 600 * 1024;
/// Bytes for a whole page, at most.
pub const WHOLE: u64 = 3 * 1024 * 1024;

/// Checks on the built files, from the same measurement an old site gets.
pub fn built(b: &SiteBody, files: &Files, m: &Measure) -> Vec<Finding> {
    let mut out = vec![];
    let (shown, _) = b.shown();
    for p in &m.pages {
        let at = Some(p.path.as_str());
        for x in &p.broken {
            out.push(block(
                "broken_link",
                at,
                format!("A link or file on this page leads nowhere: {x}."),
                "Rebuild the site; if it stays, tell Chausar's makers.",
            ));
        }
        for x in &p.images_no_alt {
            out.push(block(
                "no_alt",
                at,
                format!("A picture has no alt text: {x}."),
                "Say what each photo shows in the listing record.",
            ));
        }
        for x in &p.images_no_size {
            out.push(block(
                "no_size",
                at,
                format!("A picture has no width and height: {x}."),
                "Rebuild the site.",
            ));
        }
        if p.lang.is_none() {
            out.push(block("no_lang", at, "The page does not say its language.".into(), "Rebuild the site."));
        }
        if !p.viewport {
            out.push(block(
                "no_viewport",
                at,
                "The page is not sized for phones.".into(),
                "Rebuild the site.",
            ));
        }
        if p.h1 != 1 && p.path != "404.html" {
            out.push(block(
                "headings",
                at,
                format!("The page has {} main headings instead of one.", p.h1),
                "Rebuild the site.",
            ));
        }
        for s in &p.heading_skips {
            out.push(warn("heading_order", at, format!("Headings skip a level ({s})."), "Give each heading the level just below the one it sits under; screen readers move through a page by them."));
        }
        if !p.skip_link {
            out.push(warn(
                "no_skip_link",
                at,
                "The page has no link to skip to its content.".into(),
                "Rebuild the site.",
            ));
        }
        if p.scripts > 0 {
            out.push(block(
                "script",
                at,
                "The page runs a script.".into(),
                "Sites made here need none; remove it.",
            ));
        }
        if p.structured_bad > 0 {
            out.push(block(
                "structured_data",
                at,
                "The page's structured data cannot be read.".into(),
                "Rebuild the site.",
            ));
        }
        if p.weight_first > FIRST_VIEW {
            out.push(block(
                "too_heavy",
                at,
                format!(
                    "A phone loads {} KB before scrolling, more than {} KB.",
                    p.weight_first.div_ceil(1024),
                    FIRST_VIEW / 1024
                ),
                "Use fewer or smaller photos at the top of the page.",
            ));
        } else if p.weight_all > WHOLE {
            out.push(block(
                "too_heavy",
                at,
                format!(
                    "The whole page is {} KB on a phone, more than {} KB.",
                    p.weight_all.div_ceil(1024),
                    WHOLE / 1024
                ),
                "Use fewer photos on this page.",
            ));
        }
        for f in &p.forms {
            if !f.unlabelled.is_empty() {
                out.push(block(
                    "form_labels",
                    at,
                    format!(
                        "Form fields without a name a screen reader can say: {}.",
                        f.unlabelled.join(", ")
                    ),
                    "Rebuild the site.",
                ));
            }
            if !f.consent_required {
                out.push(block(
                    "form_consent",
                    at,
                    "The form does not ask for consent before sending.".into(),
                    "Rebuild the site.",
                ));
            }
            if !f.trap {
                out.push(warn(
                    "form_trap",
                    at,
                    "The form has no field to catch robots.".into(),
                    "Rebuild the site.",
                ));
            }
            if f.method != "post" {
                out.push(block(
                    "form_method",
                    at,
                    "The form sends by GET, which puts what people type in addresses.".into(),
                    "Rebuild the site.",
                ));
            }
        }
        // The listing pages carry their own facts as the record says.
        for l in &shown {
            if p.path.ends_with(&format!("listings/{}.html", l.id)) {
                if let Some(r) = l.registration.as_ref().filter(|r| !r.number.trim().is_empty())
                    && !p.text.contains(r.number.trim())
                {
                    out.push(block(
                        "registration_missing",
                        at,
                        format!("The page does not show the registration number {}.", r.number),
                        "Rebuild the site.",
                    ));
                }
                let price = p
                    .structured_data
                    .iter()
                    .find(|v| v["@type"] == "RealEstateListing")
                    .and_then(|v| v["offers"]["price"].as_str().map(str::to_string));
                let want = l.price.as_ref().map(|m| format!("{}", m.minor / 100));
                if price != want {
                    out.push(block(
                        "structured_price",
                        at,
                        "The price in the structured data is not the record's price.".into(),
                        "Rebuild the site.",
                    ));
                }
            }
        }
    }
    for l in &shown {
        for lang in &b.languages {
            let f = super::render::path(b, *lang, &format!("listings/{}.html", l.id));
            if !files.contains_key(&f) {
                out.push(block(
                    "page_missing",
                    None,
                    format!("The page {f} was not made."),
                    "Rebuild the site.",
                ));
            }
        }
    }
    out
}
