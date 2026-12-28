//! From records and approved texts to plain files. Every page in every language is written here
//! by code: no template a model filled in, no script but structured data, and the same facts in
//! the same words wherever they appear.

use super::design;
use super::model::*;
use super::share;
use super::words::{self, w};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub type Texts = BTreeMap<(String, Lang), String>;
pub type Files = BTreeMap<String, Vec<u8>>;

/// A picture made ready for the web: widths with their file paths, and the size of the largest.
#[derive(Debug, Clone)]
pub struct Pic {
    pub widths: Vec<(u32, String)>,
    pub width: u32,
    pub height: u32,
}

/// Everything a build needs besides the record itself.
pub struct Inputs<'a> {
    pub body: &'a SiteBody,
    pub texts: &'a Texts,
    pub pics: &'a BTreeMap<String, Pic>,
    /// Where the form posts, when it posts somewhere.
    pub action: Option<String>,
    pub title: &'a str,
}

pub fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}
fn pct(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}
pub fn digits(phone: &str) -> String {
    phone.chars().filter(|c| c.is_ascii_digit()).collect()
}
fn paras(text: &str) -> String {
    text.split("\n\n")
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| format!("<p>{}</p>", esc(p).replace('\n', "<br>")))
        .collect()
}

/// Where a page lives for a language: the main language at the root, others in their folder.
pub fn path(body: &SiteBody, lang: Lang, page: &str) -> String {
    if body.languages.first() == Some(&lang) { page.to_string() } else { format!("{}/{page}", lang.code()) }
}
/// From one file to another, relative, so the site works in any folder of any host.
pub fn rel(from: &str, to: &str) -> String {
    let depth = from.matches('/').count();
    format!("{}{to}", "../".repeat(depth))
}

struct Page<'a> {
    i: &'a Inputs<'a>,
    lang: Lang,
    /// This page's path, as in the manifest.
    at: String,
    /// The same page without the language folder.
    page: String,
}
impl Page<'_> {
    fn to(&self, page: &str) -> String {
        rel(&self.at, &path(self.i.body, self.lang, page))
    }
    fn asset(&self, file: &str) -> String {
        rel(&self.at, file)
    }
    fn text(&self, key: &str) -> Option<&str> {
        self.i.texts.get(&(key.to_string(), self.lang)).map(String::as_str)
    }
    fn img(&self, id: &str, alt: &str, sizes: &str, lazy: bool) -> String {
        let Some(p) = self.i.pics.get(id) else { return String::new() };
        let largest = p.widths.last().map(|(_, f)| f.clone()).unwrap_or_default();
        let set =
            p.widths.iter().map(|(w, f)| format!("{} {w}w", self.asset(f))).collect::<Vec<_>>().join(", ");
        format!(
            r#"<img src="{}" srcset="{}" sizes="{}" width="{}" height="{}" alt="{}"{} decoding="async">"#,
            self.asset(&largest),
            set,
            sizes,
            p.width,
            p.height,
            esc(alt),
            if lazy { r#" loading="lazy""# } else { "" }
        )
    }
}

fn phone_link(b: &Business) -> String {
    format!("tel:+{}", digits(&b.phone))
}
fn wa_link(b: &Business, lang: Lang, about: Option<&str>) -> Option<String> {
    let n = digits(b.whatsapp.as_deref()?);
    if n.len() < 10 {
        return None;
    }
    let hello = match (lang, about) {
        (Lang::En, Some(t)) => format!("Hello, I saw {t} on your website."),
        (Lang::En, None) => "Hello, I saw your website.".to_string(),
        (Lang::Hi, Some(t)) => format!("नमस्ते, मैंने आपकी वेबसाइट पर {t} देखा।"),
        (Lang::Hi, None) => "नमस्ते, मैंने आपकी वेबसाइट देखी।".to_string(),
    };
    Some(format!("https://wa.me/{n}?text={}", pct(&hello)))
}

fn reg_line(lang: Lang, r: &Registration, label: &str) -> String {
    format!(
        r#"{} <strong>{}</strong> ({}, <a href="{}" rel="nofollow">{}</a>)"#,
        w(lang, label),
        esc(&r.number),
        esc(&r.authority),
        esc(&r.website),
        esc(r.website.trim_start_matches("https://").trim_end_matches('/'))
    )
}

/// The photo a page leads with: the outside of the first listing that has a usable one.
fn lead<'a>(i: &Inputs<'a>, listings: &[&'a Listing]) -> Option<(&'a Listing, &'a Photo)> {
    listings.iter().find_map(|l| {
        l.photos
            .iter()
            .find(|ph| ph.room == Room::Exterior)
            .or(l.photos.first())
            .filter(|ph| i.pics.contains_key(&ph.asset_id))
            .map(|ph| (*l, ph))
    })
}

fn head(p: &Page, title: &str, description: &str, ld: Option<Value>, listings: &[&Listing]) -> String {
    let b = p.i.body;
    let mut alt = String::new();
    for l in &b.languages {
        let other = path(b, *l, &p.page);
        alt.push_str(&format!(
            r#"<link rel="alternate" hreflang="{}" href="{}">"#,
            l.code(),
            rel(&p.at, &other)
        ));
    }
    let canonical = b
        .domain
        .as_ref()
        .map(|d| {
            format!(r#"<link rel="canonical" href="https://{d}/{}">"#, p.at.trim_end_matches("index.html"))
        })
        .unwrap_or_default();
    let ld = ld
        .map(|v| {
            format!(r#"<script type="application/ld+json">{}</script>"#, v.to_string().replace("</", "<\\/"))
        })
        .unwrap_or_default();
    let style = match b.design.style {
        Style::Plain => "plain",
        Style::Ledger => "ledger",
        Style::Courtyard => "courtyard",
        Style::Tower => "tower",
    };
    let photo = lead(p.i, listings)
        .and_then(|(l, ph)| Some((p.i.pics.get(&ph.asset_id)?, words::alt(p.lang, ph.room, l))));
    let share = share::tags(b, p.lang, title, description, photo);
    let theme = design::hex(design::palette(b.design.style, b.design.brand.as_deref()).bg);
    format!(
        r##"<!doctype html>
<html lang="{lang}" class="d-{style}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<meta name="description" content="{desc}">
{share}<meta name="theme-color" content="{theme}">
<link rel="stylesheet" href="{css}">
{canonical}{alt}{ld}
</head>
<body>
<a class="skip" href="#main">{skip}</a>
"##,
        lang = p.lang.code(),
        title = esc(title),
        desc = esc(description),
        css = p.asset("style.css"),
        skip = w(p.lang, "skip"),
    )
}

fn header(p: &Page) -> String {
    let b = p.i.body;
    let logo = b.business.logo.as_ref().map(|id| p.img(id, "", "9rem", false)).unwrap_or_default();
    let mut nav = vec![
        (p.to("listings.html"), w(p.lang, "listings").to_string(), "listings.html"),
        (p.to("contact.html"), w(p.lang, "contact").to_string(), "contact.html"),
    ];
    for l in &b.languages {
        if *l != p.lang {
            nav.push((rel(&p.at, &path(b, *l, &p.page)), l.name().to_string(), ""));
        }
    }
    let items: String = nav
        .iter()
        .map(|(href, label, page)| {
            let current = if !page.is_empty() && p.page == *page { r#" aria-current="page""# } else { "" };
            let lang = b
                .languages
                .iter()
                .find(|l| l.name() == label)
                .map(|l| format!(r#" lang="{0}" hreflang="{0}""#, l.code()))
                .unwrap_or_default();
            format!(r#"<li><a href="{href}"{current}{lang}>{}</a></li>"#, esc(label))
        })
        .collect();
    format!(
        r#"<header class="top"><div class="wrap bar"><a class="brand" href="{home}">{logo}<span>{name}</span></a><nav aria-label="{menu}"><ul>{items}</ul></nav></div></header>
<main id="main">
"#,
        home = p.to("index.html"),
        name = esc(&b.business.name),
        menu = w(p.lang, "menu"),
    )
}

fn footer(p: &Page) -> String {
    let b = p.i.body;
    let biz = &b.business;
    let reg = biz
        .agent_registration
        .as_ref()
        .filter(|r| !r.number.trim().is_empty())
        .map(|r| format!("<p>{}</p>", reg_line(p.lang, r, "agent_registration")))
        .unwrap_or_default();
    let wa = wa_link(biz, p.lang, None)
        .map(|u| format!(r#"<p><a href="{}">{}</a></p>"#, esc(&u), w(p.lang, "whatsapp")))
        .unwrap_or_default();
    let mail = biz
        .email
        .as_ref()
        .map(|e| format!(r#"<p><a href="mailto:{0}">{0}</a></p>"#, esc(e)))
        .unwrap_or_default();
    format!(
        r#"</main>
<footer class="foot"><div class="wrap">
<div><p><strong>{name}</strong></p><p>{office}</p>{reg}</div>
<div><p><a href="{tel}">{phone}</a></p>{wa}{mail}</div>
<div><p><a href="{privacy}">{privacy_label}</a></p></div>
</div></footer>
</body>
</html>
"#,
        name = esc(&biz.name),
        office = esc(&biz.office),
        tel = phone_link(biz),
        phone = esc(&biz.phone),
        privacy = p.to("privacy.html"),
        privacy_label = w(p.lang, "privacy"),
    )
}

fn facts(p: &Page, l: &Listing) -> String {
    let mut out = Vec::new();
    let price = match &l.price {
        Some(m) => words::price(p.lang, m),
        None => w(p.lang, "price_on_request").to_string(),
    };
    out.push(format!(r#"<li class="price"><span class="v">{}</span></li>"#, esc(&price)));
    if let Some(a) = l.carpet_sqft {
        out.push(format!(r#"<li><span class="v">{}</span></li>"#, esc(&words::area(p.lang, a))));
    }
    out.push(format!(r#"<li><span class="v">{}</span></li>"#, words::status(p.lang, l.status)));
    format!(r#"<ul class="facts">{}</ul>"#, out.join(""))
}

/// A listing's card. Its title is one level below the heading of the list it is in (`h`).
fn card(p: &Page, l: &Listing, lazy: bool, h: u8) -> String {
    let title = words::title(p.lang, l);
    let href = p.to(&format!("listings/{}.html", l.id));
    let pic = match l.photos.first() {
        Some(ph) if p.i.pics.contains_key(&ph.asset_id) => {
            p.img(&ph.asset_id, &words::alt(p.lang, ph.room, l), "(min-width: 56rem) 33vw, 100vw", lazy)
        }
        _ => format!(
            r#"<div class="nopic" aria-hidden="true">{}<small>{}</small></div>"#,
            esc(l.configuration.as_deref().unwrap_or(words::kind(p.lang, l.kind))),
            esc(&l.locality)
        ),
    };
    let reg = l
        .registration
        .as_ref()
        .filter(|r| !r.number.trim().is_empty())
        .map(|r| format!(r#"<p class="reg">{} {}</p>"#, w(p.lang, "registration"), esc(&r.number)))
        .unwrap_or_default();
    let project =
        l.project.as_ref().map(|x| format!(r#"<p class="eyebrow">{}</p>"#, esc(x))).unwrap_or_default();
    format!(
        r#"<li class="card"><div class="pic">{pic}</div><div class="body">{project}<h{h} class="t"><a href="{href}">{title}</a></h{h}>{facts}{reg}</div></li>"#,
        title = esc(&title),
        facts = facts(p, l),
    )
}

fn form(p: &Page, listing: Option<&Listing>) -> String {
    let b = p.i.body;
    let consent = p.text("form.consent").unwrap_or_default();
    let Some(action) = (match b.form.mode {
        FormMode::LinksOnly => return String::new(),
        _ => p.i.action.clone(),
    }) else {
        return format!(r#"<p>{}</p>"#, w(p.lang, "no_form"));
    };
    let req = format!(r#" <span class="req">({})</span>"#, w(p.lang, "required"));
    let mut f = format!(
        r#"<form class="enquiry" id="enquiry" method="post" action="{action}" accept-charset="utf-8">
<input type="hidden" name="lang" value="{lang}"><input type="hidden" name="page" value="{page}">"#,
        action = esc(&action),
        lang = p.lang.code(),
        page = esc(&p.at),
    );
    if let Some(l) = listing {
        f.push_str(&format!(r#"<input type="hidden" name="listing" value="{}">"#, esc(&l.id)));
    }
    f.push_str(&format!(
        r#"
<label>{name}{req}<input name="name" required maxlength="80" autocomplete="name"></label>
<label>{phone}{req}<input name="phone" type="tel" required maxlength="20" autocomplete="tel" inputmode="tel"></label>
<label>{email}<input name="email" type="email" maxlength="120" autocomplete="email"></label>"#,
        name = w(p.lang, "your_name"),
        phone = w(p.lang, "your_phone"),
        email = w(p.lang, "your_email"),
    ));
    for a in &b.form.asks {
        let (name, label) = match a {
            Ask::Budget => ("budget", "budget"),
            Ask::Timeline => ("timeline", "timeline"),
            Ask::Loan => ("loan", "loan"),
            Ask::Visit => ("visit", "visit"),
        };
        let options: Vec<(String, String)> = if *a == Ask::Budget {
            let bands = &b.form.budget_bands;
            if bands.is_empty() {
                continue;
            }
            let mut o: Vec<(String, String)> = bands
                .iter()
                .map(|m| {
                    (
                        format!("upto-{}", m.minor / 100),
                        format!("{} {}", w(p.lang, "up_to"), words::price(p.lang, m)),
                    )
                })
                .collect();
            if let Some(last) = bands.last() {
                let more = match p.lang {
                    Lang::En => format!("{} {}", w(p.lang, "more_than"), words::price(p.lang, last)),
                    Lang::Hi => format!("{} {}", words::price(p.lang, last), w(p.lang, "more_than")),
                };
                o.push((format!("over-{}", last.minor / 100), more));
            }
            o
        } else {
            words::ask_options(p.lang, *a).into_iter().map(|(v, l)| (v.to_string(), l.to_string())).collect()
        };
        f.push_str(&format!(
            r#"
<label>{}<select name="{name}"><option value="">{}</option>{}</select></label>"#,
            w(p.lang, label),
            w(p.lang, "choose"),
            options
                .iter()
                .map(|(v, l)| format!(r#"<option value="{}">{}</option>"#, esc(v), esc(l)))
                .collect::<String>()
        ));
    }
    f.push_str(&format!(
        r#"
<label>{msg}<textarea name="message" maxlength="1000" rows="4"></textarea></label>
<div class="trap" aria-hidden="true"><label>{trap}<input name="company_site" tabindex="-1" autocomplete="off"></label></div>
<label class="check"><input type="checkbox" name="consent" value="yes" required><span>{consent}</span></label>
<button class="btn" type="submit">{send}</button>
</form>"#,
        msg = w(p.lang, "message"),
        trap = w(p.lang, "trap"),
        consent = esc(consent),
        send = w(p.lang, "send"),
    ));
    f
}

fn contact_links(p: &Page, about: Option<&str>) -> String {
    let biz = &p.i.body.business;
    let mut li = vec![format!(
        r#"<li>{}: <a href="{}">{}</a></li>"#,
        w(p.lang, "call"),
        phone_link(biz),
        esc(&biz.phone)
    )];
    if let Some(u) = wa_link(biz, p.lang, about) {
        li.push(format!(r#"<li><a href="{}">{}</a></li>"#, esc(&u), w(p.lang, "whatsapp")));
    }
    if let Some(e) = &biz.email {
        li.push(format!(r#"<li>{}: <a href="mailto:{1}">{1}</a></li>"#, w(p.lang, "email"), esc(e)));
    }
    li.push(format!(r#"<li>{}: {}</li>"#, w(p.lang, "office"), esc(&biz.office)));
    format!(r#"<ul class="links">{}</ul>"#, li.concat())
}

fn org(b: &SiteBody) -> Value {
    let biz = &b.business;
    let mut v = json!({
        "@context": "https://schema.org",
        "@type": "RealEstateAgent",
        "name": biz.name,
        "telephone": format!("+{}", digits(&biz.phone)),
        "areaServed": biz.city,
        "address": {"@type": "PostalAddress", "addressLocality": biz.office, "addressRegion": biz.state, "addressCountry": "IN"},
    });
    if let Some(e) = &biz.email {
        v["email"] = json!(e);
    }
    if let Some(d) = &b.domain {
        v["url"] = json!(format!("https://{d}/"));
    }
    v
}

fn listing_ld(b: &SiteBody, l: &Listing, lang: Lang) -> Value {
    let place = match l.kind {
        Kind::Apartment => "Apartment",
        Kind::Villa | Kind::RowHouse => "SingleFamilyResidence",
        _ => "Place",
    };
    let mut about = json!({"@type": place, "address": {"@type": "PostalAddress", "addressLocality": l.locality, "addressRegion": b.business.state, "addressCountry": "IN"}});
    if let Some(a) = l.carpet_sqft {
        about["floorSize"] = json!({"@type": "QuantitativeValue", "value": a, "unitCode": "FTK"});
    }
    let mut v = json!({
        "@context": "https://schema.org",
        "@type": "RealEstateListing",
        "name": words::title(lang, l),
        "inLanguage": lang.code(),
        "about": about,
        "provider": {"@type": "RealEstateAgent", "name": b.business.name, "telephone": format!("+{}", digits(&b.business.phone))},
    });
    if let Some(p) = &l.price {
        v["offers"] =
            json!({"@type": "Offer", "price": format!("{}", p.minor / 100), "priceCurrency": p.currency});
    }
    if let Some(d) = &b.domain {
        v["url"] = json!(format!("https://{d}/{}", path(b, lang, &format!("listings/{}.html", l.id))));
    }
    v
}

fn hero(p: &Page, featured: &[&Listing]) -> String {
    let pic = lead(p.i, featured)
        .map(|(l, ph)| {
            format!(
                r#"<div class="pic">{}</div>"#,
                p.img(&ph.asset_id, &words::alt(p.lang, ph.room, l), "(min-width: 56rem) 50vw, 100vw", false)
            )
        })
        .unwrap_or_default();
    let wa = wa_link(&p.i.body.business, p.lang, None)
        .map(|u| format!(r#"<a class="btn ghost" href="{}">{}</a>"#, esc(&u), w(p.lang, "whatsapp")))
        .unwrap_or_else(|| {
            format!(
                r#"<a class="btn ghost" href="{}">{}</a>"#,
                phone_link(&p.i.body.business),
                w(p.lang, "call")
            )
        });
    format!(
        r#"<section class="hero{has}"><div class="wrap"><div><h1>{h}</h1><p class="lead">{intro}</p><div class="actions"><a class="btn" href="{contact}{anchor}">{enquire}</a>{wa}</div></div>{pic}</div></section>
"#,
        has = if pic.is_empty() { "" } else { " has-pic" },
        h = esc(p.text("home.headline").unwrap_or_default()),
        intro = esc(p.text("home.intro").unwrap_or_default()),
        contact = p.to("contact.html"),
        anchor = enquiry_anchor(p),
        enquire = enquiry_label(p),
    )
}

fn home(i: &Inputs, lang: Lang) -> String {
    let b = i.body;
    let at = path(b, lang, "index.html");
    let p = Page { i, lang, at, page: "index.html".into() };
    let (shown, _) = b.shown();
    let mut featured: Vec<&Listing> = shown.iter().copied().filter(|l| l.featured).collect();
    if featured.is_empty() {
        featured = shown.iter().copied().take(3).collect();
    }
    let title = format!("{} | {}", b.business.name, p.text("home.headline").unwrap_or_default());
    let mut html = head(&p, &title, p.text("home.intro").unwrap_or_default(), Some(org(b)), &featured);
    html.push_str(&header(&p));
    for s in &b.home {
        match s {
            Section::Hero => html.push_str(&hero(&p, &featured)),
            Section::Featured if !featured.is_empty() => html.push_str(&format!(
                r#"<section class="featured"><div class="wrap"><h2>{} <a class="more" href="{}">{}</a></h2><ul class="cards">{}</ul></div></section>
"#,
                w(lang, "featured"),
                p.to("listings.html"),
                w(lang, "all_listings"),
                featured.iter().map(|l| card(&p, l, true, 3)).collect::<String>()
            )),
            Section::Listings if !shown.is_empty() => html.push_str(&format!(
                r#"<section class="all"><div class="wrap"><h2>{}</h2><ul class="cards">{}</ul></div></section>
"#,
                w(lang, "listings"),
                shown.iter().map(|l| card(&p, l, true, 3)).collect::<String>()
            )),
            Section::About => {
                if let Some(t) = p.text("about.body") {
                    html.push_str(&format!(
                        r#"<section class="about"><div class="wrap"><h2>{}</h2><div class="prose">{}</div></div></section>
"#,
                        w(lang, "about"),
                        paras(t)
                    ));
                }
            }
            Section::Claims => {
                let q: String = b
                    .claims
                    .iter()
                    .filter_map(|c| p.text(&format!("claim.{}", c.id)).map(|t| (c, t)))
                    .map(|(c, t)| match c.kind {
                        ClaimKind::Testimonial => format!(
                            r#"<blockquote><p>{}</p><footer>{}{}</footer></blockquote>"#,
                            esc(t),
                            c.by.as_deref().map(|by| format!("{}, ", esc(by))).unwrap_or_default(),
                            w(lang, "source_note")
                        ),
                        _ => format!(r#"<blockquote><p>{}</p><footer>{}</footer></blockquote>"#, esc(t), w(lang, "source_note")),
                    })
                    .collect();
                if !q.is_empty() {
                    html.push_str(&format!(
                        r#"<section class="claims"><div class="wrap"><h2>{}</h2><div class="quotes">{q}</div></div></section>
"#,
                        w(lang, "claims")
                    ));
                }
            }
            Section::Contact => html.push_str(&format!(
                r#"<section class="contact"><div class="wrap"><h2>{}</h2>{}{}<p><a class="btn" href="{}{}">{}</a></p></div></section>
"#,
                w(lang, "contact"),
                p.text("contact.note").map(paras).unwrap_or_default(),
                contact_links(&p, None),
                p.to("contact.html"),
                enquiry_anchor(&p),
                enquiry_label(&p)
            )),
            _ => {}
        }
    }
    html.push_str(&footer(&p));
    html
}

fn listings_page(i: &Inputs, lang: Lang) -> String {
    let b = i.body;
    let p = Page { i, lang, at: path(b, lang, "listings.html"), page: "listings.html".into() };
    let (shown, _) = b.shown();
    let mut html = head(
        &p,
        &format!("{} | {}", w(lang, "listings"), b.business.name),
        &format!("{} {}", w(lang, "listings"), b.business.name),
        None,
        &shown,
    );
    html.push_str(&header(&p));
    html.push_str(&format!(
        r#"<section class="all"><div class="wrap"><h1>{}</h1><ul class="cards">{}</ul></div></section>
"#,
        w(lang, "listings"),
        shown.iter().enumerate().map(|(n, l)| card(&p, l, n > 1, 2)).collect::<String>()
    ));
    html.push_str(&footer(&p));
    html
}

fn listing_page(i: &Inputs, lang: Lang, l: &Listing) -> String {
    let b = i.body;
    let page = format!("listings/{}.html", l.id);
    let p = Page { i, lang, at: path(b, lang, &page), page };
    let title = words::title(lang, l);
    let price = match &l.price {
        Some(m) => words::price(lang, m),
        None => w(lang, "price_on_request").to_string(),
    };
    let desc = format!("{title}. {price}.");
    let mut html =
        head(&p, &format!("{title} | {}", b.business.name), &desc, Some(listing_ld(b, l, lang)), &[l]);
    html.push_str(&header(&p));
    let reg = l.registration.as_ref().filter(|r| !r.number.trim().is_empty()).map(|r| {
        let qr =
            r.qr.as_ref()
                .filter(|q| i.pics.contains_key(*q))
                .map(|q| p.img(q, w(lang, "qr"), "96px", false))
                .unwrap_or_default();
        format!(r#"<div class="regbox">{qr}<p>{}</p></div>"#, reg_line(lang, r, "registration"))
    });
    let mut spec = vec![(w(lang, "price"), price.clone())];
    if let Some(c) = &l.configuration {
        spec.push((w(lang, "configuration"), c.clone()));
    }
    if let Some(a) = l.carpet_sqft {
        spec.push((w(lang, "carpet"), words::area(lang, a)));
    }
    spec.push((w(lang, "status"), words::status(lang, l.status).to_string()));
    if let Some(d) = &l.possession {
        spec.push((w(lang, "possession"), words::month(lang, d)));
    }
    spec.push((w(lang, "location"), format!("{}, {}", l.locality, l.city)));
    if let Some(x) = &l.project {
        spec.push((w(lang, "project"), x.clone()));
    }
    let spec: String = spec.iter().map(|(k, v)| format!("<dt>{k}</dt><dd>{}</dd>", esc(v))).collect();
    let gallery: String = l
        .photos
        .iter()
        .filter(|ph| i.pics.contains_key(&ph.asset_id))
        .enumerate()
        .map(|(n, ph)| {
            format!(
                "<li><figure>{}<figcaption>{}</figcaption></figure></li>",
                p.img(&ph.asset_id, &words::alt(lang, ph.room, l), "(min-width: 56rem) 33vw, 100vw", n > 0),
                words::room(lang, ph.room)
            )
        })
        .collect();
    let amen: String = l.amenities.iter().map(|a| format!("<li>{}</li>", words::amenity(lang, *a))).collect();
    let plan = l
        .floor_plan
        .as_ref()
        .filter(|f| i.pics.contains_key(*f))
        .map(|f| {
            format!(
                r#"<h2>{}</h2>{}"#,
                w(lang, "floor_plan"),
                p.img(
                    f,
                    &format!("{}, {title}", w(lang, "floor_plan")),
                    "(min-width: 56rem) 60vw, 100vw",
                    true
                )
            )
        })
        .unwrap_or_default();
    html.push_str(&format!(
        r#"<section class="listing"><div class="wrap">
<p class="crumbs"><a href="{home}">{home_l}</a> / <a href="{all}">{all_l}</a></p>
<h1>{title}</h1>
{reg}
<div class="split"><div>
<dl class="spec">{spec}</dl>
{tour}
{gallery}
<div class="prose">{desc}</div>
{amen}
{plan}
</div><div>
<h2>{enquire}</h2>
{links}
{form}
</div></div>
</div></section>
"#,
        home = p.to("index.html"),
        home_l = w(lang, "home"),
        all = p.to("listings.html"),
        all_l = w(lang, "listings"),
        title = esc(&title),
        reg = reg.unwrap_or_default(),
        tour = if has_tour(i, l) {
            format!(
                r#"<p><a class="btn" href="{}">{}</a></p>"#,
                p.to(&tour_page_name(l)),
                w(lang, "tour_open")
            )
        } else {
            String::new()
        },
        gallery = if gallery.is_empty() {
            String::new()
        } else {
            format!(r#"<h2>{}</h2><ul class="gallery">{gallery}</ul>"#, w(lang, "photos"))
        },
        desc = p.text(&format!("listing.{}.description", l.id)).map(paras).unwrap_or_default(),
        amen = if amen.is_empty() {
            String::new()
        } else {
            format!(r#"<h2>{}</h2><ul class="amen">{amen}</ul>"#, w(lang, "amenities"))
        },
        enquire = enquiry_label(&p),
        links = contact_links(&p, Some(&title)),
        form = form(&p, Some(l)),
    ));
    html.push_str(&footer(&p));
    html
}

fn tour_page_name(l: &Listing) -> String {
    format!("listings/{}-walkthrough.html", l.id)
}

/// A walkthrough is made only when every room's photo could be prepared for the web.
fn has_tour(i: &Inputs, l: &Listing) -> bool {
    !l.tour.is_empty() && l.tour.iter().all(|r| i.pics.contains_key(&r.photo))
}

fn room_label(lang: Lang, r: &TourRoom) -> String {
    let kind = words::room(lang, r.room);
    match (&r.name, lang) {
        (Some(n), Lang::En) if !n.trim().is_empty() => n.trim().to_string(),
        (Some(n), _) if !n.trim().is_empty() => format!("{kind} ({})", n.trim()),
        _ => kind.to_string(),
    }
}

/// The walkthrough: one section per room in the order a visitor walks, each a link target, so it
/// works with no script at all. With styles, one room shows at a time; without, they read in order.
fn tour_page(i: &Inputs, lang: Lang, l: &Listing) -> String {
    let b = i.body;
    let page = tour_page_name(l);
    let p = Page { i, lang, at: path(b, lang, &page), page };
    let title = words::title(lang, l);
    let h1 = format!("{}: {title}", w(lang, "tour_title"));
    let mut html = head(&p, &format!("{h1} | {}", b.business.name), &h1, None, &[l]);
    html.push_str(&header(&p));
    let reg = l
        .registration
        .as_ref()
        .filter(|r| !r.number.trim().is_empty())
        .map(|r| format!(r#"<div class="regbox"><p>{}</p></div>"#, reg_line(lang, r, "registration")))
        .unwrap_or_default();
    let label =
        |id: &str| l.tour.iter().find(|r| r.id == id).map(|r| room_label(lang, r)).unwrap_or_default();
    let n = l.tour.len();
    let mut rooms = String::new();
    for (k, r) in l.tour.iter().enumerate() {
        let me = room_label(lang, r);
        let doors: String = r
            .doors
            .iter()
            .map(|d| {
                // The label grows away from the nearer edge, so it stays on the photo on a phone.
                let side = if d.at.x < 35.0 { " from-left" } else if d.at.x > 65.0 { " from-right" } else { "" };
                format!(
                    r##"<a class="door{side}" href="#r-{}" style="left:{:.1}%;top:{:.1}%"><span><span class="go">{} </span>{}</span></a>"##,
                    d.to,
                    d.at.x,
                    d.at.y,
                    w(lang, "tour_go"),
                    esc(&label(&d.to))
                )
            })
            .collect();
        let mut steps = vec![];
        if k > 0 {
            steps.push(format!(
                r##"<a href="#r-{}">{}: {}</a>"##,
                l.tour[k - 1].id,
                w(lang, "tour_prev"),
                esc(&room_label(lang, &l.tour[k - 1]))
            ));
        }
        if k + 1 < n {
            steps.push(format!(
                r##"<a href="#r-{}">{}: {}</a>"##,
                l.tour[k + 1].id,
                w(lang, "tour_next"),
                esc(&room_label(lang, &l.tour[k + 1]))
            ));
        }
        rooms.push_str(&format!(
            r#"<section class="room" id="r-{id}" aria-labelledby="h-{id}"><h2 id="h-{id}">{num}. {me}</h2><div class="stage">{img}{doors}</div><p class="steps">{steps}</p></section>
"#,
            id = r.id,
            num = k + 1,
            me = esc(&me),
            img = p.img(&r.photo, &format!("{me}, {title}"), "(min-width: 56rem) 60vw, 100vw", k > 0),
            steps = steps.join(" "),
        ));
    }
    let list: String = l
        .tour
        .iter()
        .map(|r| format!(r##"<li><a href="#r-{}">{}</a></li>"##, r.id, esc(&room_label(lang, r))))
        .collect();
    let plan = l
        .floor_plan
        .as_ref()
        .filter(|f| i.pics.contains_key(*f) && l.tour.iter().any(|r| r.on_plan.is_some()))
        .map(|f| {
            let spots: String = l
                .tour
                .iter()
                .enumerate()
                .filter_map(|(k, r)| {
                    r.on_plan.map(|s| {
                        format!(
                            r##"<a class="spot" href="#r-{}" style="left:{:.1}%;top:{:.1}%" aria-label="{}">{}</a>"##,
                            r.id,
                            s.x,
                            s.y,
                            esc(&room_label(lang, r)),
                            k + 1
                        )
                    })
                })
                .collect();
            format!(
                r#"<h2>{}</h2><div class="stage plan">{}{spots}</div>"#,
                w(lang, "tour_plan"),
                p.img(f, &format!("{}, {title}", w(lang, "floor_plan")), "(min-width: 56rem) 30vw, 100vw", true)
            )
        })
        .unwrap_or_default();
    html.push_str(&format!(
        r#"<section class="tour"><div class="wrap">
<p class="crumbs"><a href="{home}">{home_l}</a> / <a href="{all}">{all_l}</a> / <a href="{back}">{title}</a></p>
<h1>{h1}</h1>
{reg}
<p class="how">{how}</p>
<div class="split"><div class="rooms">
{rooms}</div><div>
<nav aria-label="{rooms_l}"><h2>{rooms_l}</h2><ol class="roomlist">{list}</ol></nav>
{plan}
<p><a href="{back}">{back_l}</a></p>
{links}
</div></div>
</div></section>
"#,
        home = p.to("index.html"),
        home_l = w(lang, "home"),
        all = p.to("listings.html"),
        all_l = w(lang, "listings"),
        back = p.to(&format!("listings/{}.html", l.id)),
        back_l = w(lang, "tour_back"),
        title = esc(&title),
        h1 = esc(&h1),
        how = w(lang, "tour_how"),
        rooms_l = w(lang, "tour_rooms"),
        links = contact_links(&p, Some(&title)),
    ));
    html.push_str(&footer(&p));
    html
}

fn simple(i: &Inputs, lang: Lang, page: &str, h1: &str, body: String) -> String {
    let b = i.body;
    let p = Page { i, lang, at: path(b, lang, page), page: page.into() };
    let mut html = head(&p, &format!("{h1} | {}", b.business.name), h1, None, &[]);
    html.push_str(&header(&p));
    html.push_str(&format!(
        r#"<section><div class="wrap"><h1>{}</h1>{}</div></section>
"#,
        esc(h1),
        body.replace("{HOME}", &p.to("index.html"))
    ));
    html.push_str(&footer(&p));
    html
}

fn enquiry_label(p: &Page) -> &'static str {
    w(p.lang, if p.i.body.form.mode == FormMode::LinksOnly { "contact" } else { "enquire" })
}

/// The form's place on the contact page. A site without a form has none, so its buttons open the
/// contact page with the call and WhatsApp links.
fn enquiry_anchor(p: &Page) -> &'static str {
    if p.i.body.form.mode == super::model::FormMode::LinksOnly { "" } else { "#enquiry" }
}

fn contact_page(i: &Inputs, lang: Lang) -> String {
    let b = i.body;
    let p = Page { i, lang, at: path(b, lang, "contact.html"), page: "contact.html".into() };
    let details = p.text("contact.note").map(paras).unwrap_or_default() + &contact_links(&p, None);
    let body = if b.form.mode == FormMode::LinksOnly {
        details
    } else {
        format!(
            r#"<div class="split"><div>{details}</div><div><h2>{}</h2>{}</div></div>"#,
            enquiry_label(&p),
            form(&p, None)
        )
    };
    simple(i, lang, "contact.html", w(lang, "contact"), body)
}

/// Every file of the site: pages in each language, the stylesheet, `sitemap.xml`, `robots.txt`.
/// Pictures are added by the caller, who made them.
pub fn site(i: &Inputs) -> Files {
    let b = i.body;
    let mut f = Files::new();
    f.insert("style.css".into(), design::css(b.design.style, b.design.brand.as_deref()).into_bytes());
    let (shown, _) = b.shown();
    let mut pages = vec![];
    for &lang in &b.languages {
        f.insert(path(b, lang, "index.html"), home(i, lang).into_bytes());
        f.insert(path(b, lang, "listings.html"), listings_page(i, lang).into_bytes());
        f.insert(path(b, lang, "contact.html"), contact_page(i, lang).into_bytes());
        let privacy = i.texts.get(&("privacy.body".to_string(), lang)).map(|t| paras(t)).unwrap_or_default();
        f.insert(
            path(b, lang, "privacy.html"),
            simple(
                i,
                lang,
                "privacy.html",
                w(lang, "privacy"),
                format!(r#"<div class="prose">{privacy}</div>"#),
            )
            .into_bytes(),
        );
        f.insert(
            path(b, lang, "thanks.html"),
            simple(
                i,
                lang,
                "thanks.html",
                w(lang, "thanks_title"),
                format!(
                    r#"<p>{}</p><p><a href="{{HOME}}">{}</a></p>"#,
                    w(lang, "thanks_body"),
                    w(lang, "back_home")
                ),
            )
            .into_bytes(),
        );
        for l in &shown {
            f.insert(
                path(b, lang, &format!("listings/{}.html", l.id)),
                listing_page(i, lang, l).into_bytes(),
            );
            if has_tour(i, l) {
                f.insert(path(b, lang, &tour_page_name(l)), tour_page(i, lang, l).into_bytes());
            }
        }
        pages.extend(
            ["index.html", "listings.html", "contact.html", "privacy.html"].iter().map(|x| path(b, lang, x)),
        );
        pages.extend(shown.iter().map(|l| path(b, lang, &format!("listings/{}.html", l.id))));
        pages.extend(shown.iter().filter(|l| has_tour(i, l)).map(|l| path(b, lang, &tour_page_name(l))));
    }
    for &lang in &b.languages {
        f.insert(
            path(b, lang, "404.html"),
            simple(
                i,
                lang,
                "404.html",
                w(lang, "not_found_title"),
                format!(
                    r#"<p>{}</p><p><a href="{{HOME}}">{}</a></p>"#,
                    w(lang, "not_found_body"),
                    w(lang, "back_home")
                ),
            )
            .into_bytes(),
        );
    }
    let mut robots = String::from("User-agent: *\nAllow: /\n");
    if let Some(d) = &b.domain {
        let urls: String = pages
            .iter()
            .map(|p| format!("<url><loc>https://{d}/{}</loc></url>\n", p.trim_end_matches("index.html")))
            .collect();
        f.insert(
            "sitemap.xml".into(),
            format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n{urls}</urlset>\n").into_bytes(),
        );
        robots.push_str(&format!("Sitemap: https://{d}/sitemap.xml\n"));
    }
    f.insert("robots.txt".into(), robots.into_bytes());
    f
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn relative_paths() {
        assert_eq!(rel("index.html", "style.css"), "style.css");
        assert_eq!(rel("hi/listings/a.html", "style.css"), "../../style.css");
        assert_eq!(rel("listings/a.html", "hi/index.html"), "../hi/index.html");
    }
}
