//! Four designs made from settings: type, scale, spacing, layout and colour. The client's brand
//! colour is moved toward dark (or light, on a dark design) until text on it and it on the page
//! read at 4.5 to 1, so contrast holds by construction and the checks can prove it.
//!
//! Fonts are the visitor's own system fonts, with Devanagari ones for Hindi: nothing is downloaded,
//! and a cheap phone shows text at once.

use super::model::Style;

pub fn parse_hex(s: &str) -> Option<(u8, u8, u8)> {
    let h = s.trim().strip_prefix('#')?;
    if h.len() != 6 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let v = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    Some((v(0)?, v(2)?, v(4)?))
}
pub fn hex((r, g, b): (u8, u8, u8)) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// WCAG relative luminance, in thousandths of a percent to stay exact enough without floats
/// leaking into anything but this colour arithmetic.
fn luminance((r, g, b): (u8, u8, u8)) -> f64 {
    let ch = |c: u8| {
        let c = c as f64 / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * ch(r) + 0.7152 * ch(g) + 0.0722 * ch(b)
}
/// Contrast ratio between two colours, 1 to 21.
pub fn contrast(a: (u8, u8, u8), b: (u8, u8, u8)) -> f64 {
    let (x, y) = (luminance(a), luminance(b));
    let (hi, lo) = if x > y { (x, y) } else { (y, x) };
    (hi + 0.05) / (lo + 0.05)
}
fn mix(a: (u8, u8, u8), b: (u8, u8, u8), t: f64) -> (u8, u8, u8) {
    let m = |x: u8, y: u8| (x as f64 + (y as f64 - x as f64) * t).round().clamp(0.0, 255.0) as u8;
    (m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
}

#[derive(Debug, Clone)]
pub struct Palette {
    pub bg: (u8, u8, u8),
    pub surface: (u8, u8, u8),
    pub text: (u8, u8, u8),
    pub muted: (u8, u8, u8),
    pub line: (u8, u8, u8),
    pub brand: (u8, u8, u8),
    pub on_brand: (u8, u8, u8),
    /// A soft tint of the brand for large areas.
    pub tint: (u8, u8, u8),
    pub dark: bool,
}

const WHITE: (u8, u8, u8) = (255, 255, 255);
const BLACK: (u8, u8, u8) = (0, 0, 0);

fn default_brand(s: Style) -> (u8, u8, u8) {
    match s {
        Style::Plain => (0x1f, 0x5f, 0xbf),
        Style::Ledger => (0x7a, 0x2e, 0x1d),
        Style::Courtyard => (0x2e, 0x7d, 0x5b),
        Style::Tower => (0xc9, 0xa2, 0x27),
    }
}

pub fn palette(style: Style, brand: Option<&str>) -> Palette {
    let want = brand.and_then(parse_hex).unwrap_or_else(|| default_brand(style));
    let (bg, surface, text, muted, line, dark) = match style {
        Style::Plain => (
            (0xff, 0xff, 0xff),
            (0xf5, 0xf6, 0xf7),
            (0x14, 0x16, 0x19),
            (0x55, 0x5b, 0x63),
            (0xdd, 0xe0, 0xe4),
            false,
        ),
        Style::Ledger => (
            (0xfb, 0xf8, 0xf1),
            (0xf3, 0xee, 0xe2),
            (0x22, 0x1d, 0x16),
            (0x5e, 0x55, 0x48),
            (0xd8, 0xcf, 0xbd),
            false,
        ),
        Style::Courtyard => (
            (0xff, 0xfd, 0xf9),
            (0xf4, 0xf1, 0xea),
            (0x1f, 0x24, 0x22),
            (0x52, 0x5a, 0x56),
            (0xe3, 0xdf, 0xd5),
            false,
        ),
        Style::Tower => (
            (0x0e, 0x0f, 0x11),
            (0x18, 0x1a, 0x1d),
            (0xf2, 0xf1, 0xee),
            (0xb3, 0xb0, 0xa8),
            (0x2c, 0x2f, 0x33),
            true,
        ),
    };
    // Move the brand toward black (or white on a dark page) until it reads on the page and its
    // label reads on it.
    let toward = if dark { WHITE } else { BLACK };
    let on = if dark { bg } else { WHITE };
    let mut b = want;
    for i in 0..=40 {
        let c = mix(want, toward, i as f64 / 40.0);
        let tint = mix(c, bg, if dark { 0.86 } else { 0.92 });
        if [bg, surface, tint].iter().all(|x| contrast(c, *x) >= 4.6) && contrast(on, c) >= 4.6 {
            b = c;
            break;
        }
        b = c;
    }
    let tint = mix(b, bg, if dark { 0.86 } else { 0.92 });
    Palette { bg, surface, text, muted, line, brand: b, on_brand: on, tint, dark }
}

type ColourPair = (&'static str, (u8, u8, u8), (u8, u8, u8), bool);

/// Every pair of colours a visitor reads, with whether the text is large (3 to 1 is enough then).
pub fn pairs(p: &Palette) -> Vec<ColourPair> {
    vec![
        ("text on the page", p.text, p.bg, false),
        ("quiet text on the page", p.muted, p.bg, false),
        ("text on panels", p.text, p.surface, false),
        ("quiet text on panels", p.muted, p.surface, false),
        ("text on tinted sections", p.text, p.tint, false),
        ("quiet text on tinted sections", p.muted, p.tint, false),
        ("links and brand words", p.brand, p.bg, false),
        ("links on panels", p.brand, p.surface, false),
        ("links on tinted sections", p.brand, p.tint, false),
        ("button labels", p.on_brand, p.brand, false),
    ]
}

struct Type {
    body: &'static str,
    head: &'static str,
    size: &'static str,
    ratio: f64,
    weight: u16,
    track: &'static str,
    radius: &'static str,
    space: f64,
    measure: &'static str,
}

const SANS: &str = "system-ui, -apple-system, \"Segoe UI\", Roboto, \"Noto Sans\", \"Helvetica Neue\", Arial, \"Noto Sans Devanagari\", \"Kohinoor Devanagari\", \"Nirmala UI\", Mangal, sans-serif";
const SERIF: &str = "\"Iowan Old Style\", \"Palatino Linotype\", Palatino, \"Book Antiqua\", Georgia, \"Noto Serif\", \"Noto Serif Devanagari\", \"Kohinoor Devanagari\", \"Nirmala UI\", serif";
const ROUND: &str = "\"Avenir Next\", Avenir, \"Segoe UI\", \"Nunito\", system-ui, -apple-system, Roboto, \"Noto Sans\", \"Noto Sans Devanagari\", \"Kohinoor Devanagari\", \"Nirmala UI\", sans-serif";
const DISPLAY: &str = "\"Avenir Next Condensed\", \"Avenir Next\", \"Helvetica Neue\", \"Segoe UI\", system-ui, Roboto, \"Noto Sans\", \"Noto Sans Devanagari\", \"Kohinoor Devanagari\", \"Nirmala UI\", sans-serif";
const DEVANAGARI: &str =
    "\"Noto Sans Devanagari\", \"Kohinoor Devanagari\", \"Nirmala UI\", Mangal, system-ui, sans-serif";
const DEVANAGARI_SERIF: &str =
    "\"Noto Serif Devanagari\", \"Kohinoor Devanagari\", \"Nirmala UI\", Mangal, serif";

fn kind(s: Style) -> Type {
    match s {
        Style::Plain => Type {
            body: SANS,
            head: SANS,
            size: "1rem",
            ratio: 1.25,
            weight: 650,
            track: "-0.02em",
            radius: "6px",
            space: 1.0,
            measure: "62ch",
        },
        Style::Ledger => Type {
            body: SERIF,
            head: SERIF,
            size: "1.0625rem",
            ratio: 1.3,
            weight: 500,
            track: "-0.01em",
            radius: "0",
            space: 1.15,
            measure: "60ch",
        },
        Style::Courtyard => Type {
            body: ROUND,
            head: ROUND,
            size: "1.0625rem",
            ratio: 1.22,
            weight: 700,
            track: "-0.01em",
            radius: "18px",
            space: 1.25,
            measure: "58ch",
        },
        Style::Tower => Type {
            body: SANS,
            head: DISPLAY,
            size: "1rem",
            ratio: 1.4,
            weight: 800,
            track: "-0.035em",
            radius: "2px",
            space: 1.1,
            measure: "60ch",
        },
    }
}

/// The stylesheet for a design and brand colour. One file for every page and language.
pub fn css(style: Style, brand: Option<&str>) -> String {
    let p = palette(style, brand);
    let t = kind(style);
    let step = |n: i32| format!("{:.3}rem", t.ratio.powi(n));
    let sp = |n: f64| format!("{:.3}rem", n * t.space);
    let hi_head = if style == Style::Ledger { DEVANAGARI_SERIF } else { DEVANAGARI };
    let mut out = format!(
        r#":root{{--bg:{bg};--surface:{surface};--text:{text};--muted:{muted};--line:{line};--brand:{brand};--on-brand:{on};--tint:{tint};
--body:{body};--head:{head};--size:{size};--weight:{weight};--track:{track};--radius:{radius};--measure:{measure};
--s1:{s1};--s2:{s2};--s3:{s3};--s4:{s4};--s5:{s5};--s6:{s6};
--h1:clamp({h1m},7vw,{h1});--h2:clamp({h3},4.5vw,{h2});--h3:{h3};--small:{small};color-scheme:{scheme}}}
*,*::before,*::after{{box-sizing:border-box}}
html{{-webkit-text-size-adjust:100%;text-size-adjust:100%}}
body{{margin:0;background:var(--bg);color:var(--text);font:400 var(--size)/1.6 var(--body);text-rendering:optimizeLegibility}}
:lang(hi) body,body:lang(hi){{line-height:1.75}}
:lang(hi){{--body:{dev};--head:{hihead}}}
img{{max-width:100%;height:auto;display:block}}
a{{color:var(--brand);text-underline-offset:.18em;text-decoration-thickness:1px}}
a:hover{{text-decoration-thickness:2px}}
:focus-visible{{outline:3px solid var(--brand);outline-offset:3px}}
h1,h2,h3{{font-family:var(--head);font-weight:var(--weight);letter-spacing:var(--track);line-height:1.15;margin:0 0 var(--s2)}}
:lang(hi) h1,:lang(hi) h2,:lang(hi) h3{{letter-spacing:0;line-height:1.35}}
h1{{font-size:var(--h1)}}h2{{font-size:var(--h2)}}h3{{font-size:var(--h3)}}
h2 a.more{{font-family:var(--body);font-size:var(--small);font-weight:600;letter-spacing:0;text-transform:none;font-style:normal}}
p{{margin:0 0 var(--s2);max-width:var(--measure)}}
.wrap{{width:min(100% - 2.5rem,72rem);margin-inline:auto}}
.skip{{position:absolute;left:-999px;top:0;background:var(--brand);color:var(--on-brand);padding:.6rem 1rem;z-index:9}}
.skip:focus{{left:1rem;top:1rem}}
.top{{border-bottom:1px solid var(--line)}}
.bar{{display:flex;flex-wrap:wrap;align-items:center;justify-content:space-between;gap:var(--s1) var(--s3);padding-block:var(--s2)}}
.brand{{display:flex;align-items:center;gap:.6rem;font-family:var(--head);font-weight:var(--weight);font-size:1.15rem;color:var(--text);text-decoration:none;letter-spacing:var(--track)}}
.brand img{{height:2.25rem;width:auto}}
nav ul{{list-style:none;display:flex;flex-wrap:wrap;gap:var(--s1) var(--s3);margin:0;padding:0}}
nav a{{color:var(--text);text-decoration:none;font-size:.95rem}}
nav a:hover,nav a[aria-current]{{color:var(--brand);text-decoration:underline}}
main{{display:block}}
section{{padding-block:var(--s5)}}
.eyebrow{{font-size:var(--small);letter-spacing:.08em;text-transform:uppercase;color:var(--muted);margin:0 0 var(--s1)}}
:lang(hi) .eyebrow{{letter-spacing:0;text-transform:none}}
.lead{{font-size:1.15em;color:var(--muted)}}
.btn{{display:inline-flex;align-items:center;justify-content:center;gap:.5rem;min-height:2.9rem;padding:.7rem 1.25rem;border-radius:var(--radius);background:var(--brand);color:var(--on-brand);font-weight:600;text-decoration:none;border:2px solid var(--brand);font-size:1rem;font-family:var(--body);cursor:pointer}}
.btn.ghost{{background:transparent;color:var(--brand)}}
.actions{{display:flex;flex-wrap:wrap;gap:var(--s1);margin-top:var(--s3)}}
.cards{{display:grid;gap:var(--s3);grid-template-columns:repeat(auto-fill,minmax(min(100%,18rem),1fr));padding:0;margin:0;list-style:none}}
.card{{display:flex;flex-direction:column;gap:var(--s1)}}
.card .t{{font-size:1.2rem;margin:0}}
.card .t a{{color:var(--text);text-decoration:none}}
.card .t a:hover{{color:var(--brand);text-decoration:underline}}
.card .pic{{aspect-ratio:4/3;overflow:hidden;background:var(--surface);border-radius:var(--radius)}}
.card .pic img{{width:100%;height:100%;object-fit:cover}}
.nopic{{display:flex;flex-direction:column;justify-content:flex-end;padding:var(--s2);background:var(--tint);color:var(--text);font-family:var(--head);font-weight:var(--weight);font-size:1.4rem;line-height:1.2}}
.nopic small{{font:400 var(--small)/1.4 var(--body);color:var(--muted)}}
.facts{{display:flex;flex-wrap:wrap;gap:.25rem 1rem;margin:0;padding:0;list-style:none;color:var(--muted);font-size:.95rem}}
.price{{font-weight:700;color:var(--text)}}
.reg{{font-size:var(--small);color:var(--muted);margin:0}}
dl.spec{{display:grid;grid-template-columns:minmax(8rem,auto) 1fr;gap:.6rem 1.5rem;margin:0 0 var(--s3)}}
dl.spec dt{{color:var(--muted)}}dl.spec dd{{margin:0;font-weight:600}}
.regbox{{display:flex;gap:var(--s2);align-items:center;border:2px solid var(--brand);border-radius:var(--radius);padding:var(--s2);margin:0 0 var(--s3);background:var(--bg)}}
.regbox p{{margin:0}}.regbox strong{{font-size:1.1rem;letter-spacing:.02em}}
.regbox img{{width:96px;height:96px;flex:none}}
.gallery{{display:grid;gap:var(--s1);grid-template-columns:repeat(auto-fill,minmax(min(100%,16rem),1fr));list-style:none;margin:0 0 var(--s3);padding:0}}
.gallery figure{{margin:0}}.gallery img{{border-radius:var(--radius);aspect-ratio:4/3;object-fit:cover;width:100%}}
.gallery figcaption{{font-size:var(--small);color:var(--muted);padding-top:.3rem}}
.amen{{columns:2 12rem;padding-left:1.1rem;margin:0 0 var(--s3)}}
.split{{display:grid;gap:var(--s4)}}
@media (min-width:56rem){{.split{{grid-template-columns:1.4fr 1fr;align-items:start}}}}
.stage{{position:relative;margin:0 0 var(--s1)}}.stage img{{width:100%;height:auto;border-radius:var(--radius);display:block}}
.door,.spot{{position:absolute;transform:translate(-50%,-50%);display:inline-flex;align-items:center;justify-content:center;min-width:2.75rem;min-height:2.75rem;padding:.4rem .8rem;border-radius:999px;background:var(--brand);color:var(--on-brand);font-weight:600;text-decoration:none;box-shadow:0 1px 6px rgba(0,0,0,.35);font-size:.95rem}}
.door:focus-visible,.spot:focus-visible{{outline:3px solid var(--text);outline-offset:3px}}
.door{{line-height:1.3;text-align:center;white-space:nowrap}}
@media (max-width:40rem){{.door{{white-space:normal;max-width:46%}}.door .go{{position:absolute;width:1px;height:1px;overflow:hidden;clip:rect(0 0 0 0);white-space:nowrap}}}}.door.from-left{{transform:translate(-1.4rem,-50%)}}.door.from-right{{transform:translate(calc(-100% + 1.4rem),-50%)}}
.rooms .room{{scroll-margin-top:var(--s3);margin:0 0 var(--s4);padding:0}}.room h2{{margin-top:0}}
.steps{{display:flex;flex-wrap:wrap;gap:var(--s2);justify-content:space-between}}
.roomlist{{padding-left:1.4rem;margin:0 0 var(--s3)}}.roomlist li{{padding:.3rem 0}}
.how{{color:var(--muted);max-width:44rem}}
.plan img{{background:var(--surface)}}
@media screen{{.rooms .room{{display:none}}.rooms .room:target,.rooms:not(:has(.room:target)) .room:first-child{{display:block}}}}
form.enquiry{{display:grid;gap:var(--s2);background:var(--surface);padding:var(--s3);border-radius:var(--radius);max-width:36rem}}
form.enquiry label{{display:grid;gap:.35rem;font-weight:600;font-size:.95rem}}
form.enquiry input,form.enquiry select,form.enquiry textarea{{font:400 1rem/1.4 var(--body);color:var(--text);background:var(--bg);border:1px solid var(--muted);border-radius:calc(var(--radius) / 2);padding:.7rem .8rem;min-height:2.9rem;width:100%}}
form.enquiry textarea{{min-height:6rem;resize:vertical}}
form.enquiry .check{{display:flex;gap:.7rem;align-items:flex-start;font-weight:400}}
form.enquiry .check input{{width:1.3rem;min-height:1.3rem;height:1.3rem;margin-top:.2rem;flex:none}}
form.enquiry .req{{color:var(--muted);font-weight:400}}
.trap{{position:absolute;left:-10000px;width:1px;height:1px;overflow:hidden}}
.links{{list-style:none;padding:0;margin:0 0 var(--s3);display:grid;gap:.6rem}}
.links a{{font-weight:600}}
blockquote{{margin:0;padding:0 0 0 var(--s2);border-left:3px solid var(--brand)}}
blockquote p{{font-size:1.1rem}}
blockquote footer{{color:var(--muted);font-size:var(--small)}}
.quotes{{display:grid;gap:var(--s4);grid-template-columns:repeat(auto-fit,minmax(min(100%,20rem),1fr))}}
.prose p{{max-width:var(--measure)}}
.crumbs{{font-size:var(--small);color:var(--muted);margin:0 0 var(--s2)}}
.crumbs a{{color:var(--muted)}}
.foot{{border-top:1px solid var(--line);padding-block:var(--s4);color:var(--muted);font-size:.95rem;margin-top:var(--s4)}}
.foot .wrap{{display:grid;gap:var(--s3);grid-template-columns:repeat(auto-fit,minmax(min(100%,15rem),1fr))}}
.foot p{{margin:0 0 .4rem}}.foot a{{color:var(--text)}}
.foot strong{{color:var(--text)}}
@media (prefers-reduced-motion:no-preference){{a,.btn{{transition:color .2s,background-color .2s,text-decoration-thickness .2s}}}}
@media print{{.top nav,.enquiry,.skip{{display:none}}}}
"#,
        bg = hex(p.bg),
        surface = hex(p.surface),
        text = hex(p.text),
        muted = hex(p.muted),
        line = hex(p.line),
        brand = hex(p.brand),
        on = hex(p.on_brand),
        tint = hex(p.tint),
        body = t.body,
        head = t.head,
        size = t.size,
        weight = t.weight,
        track = t.track,
        radius = t.radius,
        measure = t.measure,
        s1 = sp(0.5),
        s2 = sp(1.0),
        s3 = sp(1.5),
        s4 = sp(2.5),
        s5 = sp(4.0),
        s6 = sp(6.0),
        h1m = step(3),
        h1 = step(6),
        h2 = step(4),
        h3 = step(2),
        small = format_args!("{:.3}rem", 1.0 / t.ratio.sqrt()),
        scheme = if p.dark { "dark" } else { "light" },
        dev = DEVANAGARI,
        hihead = hi_head,
    );
    out.push_str(match style {
        Style::Plain => PLAIN,
        Style::Ledger => LEDGER,
        Style::Courtyard => COURTYARD,
        Style::Tower => TOWER,
    });
    out
}

/// Plain: a strict grid. Listings become a dense list with the picture on the left.
const PLAIN: &str = r#"
.hero{padding-block:var(--s5) var(--s4);border-bottom:1px solid var(--line)}
.hero .wrap{display:grid;gap:var(--s4)}
@media (min-width:56rem){.hero .wrap{grid-template-columns:1.1fr 1fr;align-items:center}}
.hero h1{max-width:16ch}
.hero .pic img{border-radius:var(--radius);aspect-ratio:4/3;object-fit:cover;width:100%}
.featured h2,.all h2{display:flex;justify-content:space-between;align-items:baseline;gap:1rem;flex-wrap:wrap;border-bottom:2px solid var(--text);padding-bottom:var(--s1)}
.cards{grid-template-columns:1fr;gap:0}
.card{display:grid;grid-template-columns:minmax(7rem,38%) 1fr;gap:var(--s2);padding-block:var(--s2);border-bottom:1px solid var(--line);align-items:start}
.card .body{display:flex;flex-direction:column;gap:.45rem}
@media (min-width:56rem){.card{grid-template-columns:16rem 1fr 12rem}.card .side{text-align:right}}
.card .side .price{font-size:1.25rem}
.about{background:var(--surface)}
.about .wrap{display:grid;gap:var(--s3)}
@media (min-width:56rem){.about .wrap{grid-template-columns:1fr 2fr}}
.contact .wrap{display:grid;gap:var(--s3)}
"#;

/// Ledger: an editor's page. Centred title between rules, numbered listings, facts with leaders.
const LEDGER: &str = r#"
.top{border-bottom:3px double var(--line)}
.brand{font-size:1.35rem;font-style:italic}
nav a{font-variant:small-caps;letter-spacing:.04em;font-size:1.05rem}
.hero{text-align:center;padding-block:var(--s6) var(--s4)}
.hero h1{max-width:20ch;margin-inline:auto;font-weight:500}
.hero .lead,.hero p{margin-inline:auto;font-style:italic}
.hero .actions{justify-content:center}
.hero .pic{margin-top:var(--s4)}
.hero .pic img{width:100%;aspect-ratio:21/9;object-fit:cover;border:1px solid var(--line);padding:6px;background:var(--surface)}
section h2{text-align:center;font-weight:500;font-style:italic}
section h2::after{content:"";display:block;width:3rem;height:1px;background:var(--brand);margin:var(--s1) auto 0}
.cards{counter-reset:item;grid-template-columns:repeat(auto-fill,minmax(min(100%,20rem),1fr));gap:var(--s4) var(--s3)}
.card{counter-increment:item;border-top:1px solid var(--text);padding-top:var(--s2)}
.card::before{content:counter(item,decimal-leading-zero);font-family:var(--head);font-size:2.2rem;color:var(--brand);line-height:1}
.card .pic{border-radius:0}
.facts{flex-direction:column;gap:.2rem;font-size:1rem}
.facts li{display:flex;gap:.4rem}
.facts li::after{content:"";order:1;flex:1;border-bottom:1px dotted var(--line);transform:translateY(-.35em)}
.facts li .v{order:2}
.btn{border-radius:0;letter-spacing:.03em}
dl.spec{grid-template-columns:1fr auto;border-top:1px solid var(--text)}
dl.spec dt,dl.spec dd{border-bottom:1px dotted var(--line);padding-block:.45rem}
dl.spec dd{text-align:right}
.regbox{border-width:1px;border-style:double;border-width:4px}
.about .prose{margin-inline:auto;max-width:38rem}
.about .prose p:first-of-type::first-letter{float:left;font-size:3.4em;line-height:.85;padding:.05em .08em 0 0;color:var(--brand);font-family:var(--head)}
blockquote{border:0;padding:0;text-align:center}
blockquote p{font-style:italic;font-size:1.25rem;margin-inline:auto}
.foot{border-top:3px double var(--line)}
"#;

/// Courtyard: soft, rounded, tinted sections and big photos on cards.
const COURTYARD: &str = r#"
.top{border:0;background:var(--bg)}
.brand{font-size:1.25rem}
nav a{padding:.45rem .9rem;border-radius:999px;background:var(--surface)}
nav a:hover{background:var(--tint)}
.hero{padding-block:var(--s4)}
.hero .wrap{display:grid;gap:var(--s3);background:var(--tint);border-radius:calc(var(--radius) * 1.6);padding:var(--s4) var(--s3)}
@media (min-width:56rem){.hero .wrap{grid-template-columns:1fr 1.1fr;align-items:center;padding:var(--s5)}}
.hero .pic img{border-radius:var(--radius);aspect-ratio:1/1;object-fit:cover;width:100%;box-shadow:0 18px 40px -20px rgba(0,0,0,.35)}
.btn{border-radius:999px;padding-inline:1.5rem}
.cards{grid-template-columns:repeat(auto-fill,minmax(min(100%,19rem),1fr))}
.card{background:var(--bg);border-radius:var(--radius);overflow:hidden;box-shadow:0 1px 2px rgba(0,0,0,.06),0 12px 28px -18px rgba(0,0,0,.25);padding-bottom:var(--s2)}
.card .pic{border-radius:0}
.card>*:not(.pic){padding-inline:var(--s2)}
.card .body{display:flex;flex-direction:column;gap:.5rem;padding-inline:var(--s2)}
.featured,.claims{background:var(--surface)}
.facts li{background:var(--surface);border-radius:999px;padding:.15rem .65rem}
.regbox{border-radius:var(--radius);border-width:0;background:var(--tint)}
form.enquiry{border-radius:var(--radius);background:var(--tint)}
form.enquiry input,form.enquiry select,form.enquiry textarea{border-radius:12px}
blockquote{border:0;background:var(--bg);border-radius:var(--radius);padding:var(--s3)}
.gallery img{border-radius:var(--radius)}
"#;

/// Tower: dark, large type, photos edge to edge, thin brand lines.
const TOWER: &str = r#"
.top{position:relative;border-bottom:1px solid var(--line)}
.brand{text-transform:uppercase;letter-spacing:.14em;font-size:.95rem}
:lang(hi) .brand{letter-spacing:0;text-transform:none}
nav a{text-transform:uppercase;letter-spacing:.12em;font-size:.8rem}
:lang(hi) nav a{letter-spacing:0;text-transform:none;font-size:.95rem}
.hero{padding:0;position:relative;border-bottom:1px solid var(--line)}
.hero .wrap{padding-block:var(--s6) var(--s5);position:relative;z-index:1}
.hero h1{font-size:clamp(2.6rem,9vw,5.6rem);max-width:13ch;text-transform:none}
.hero .lead{color:var(--text);opacity:.86}
.hero .pic{position:absolute;inset:0;margin:0}
.hero.has-pic .wrap{padding-inline:clamp(1.25rem,5vw,3.5rem)}
.hero .pic img{width:100%;height:100%;object-fit:cover}
.hero .pic::after{content:"";position:absolute;inset:0;background:linear-gradient(100deg,rgba(14,15,17,.94) 0%,rgba(14,15,17,.86) 45%,rgba(14,15,17,.5) 100%)}
@media (max-width:40rem){.hero .pic::after{background:rgba(14,15,17,.86)}}
.hero.has-pic h1,.hero.has-pic .lead{text-shadow:0 2px 18px rgba(0,0,0,.6)}
section h2{text-transform:uppercase;letter-spacing:.1em;font-size:1rem;color:var(--brand);font-family:var(--body);font-weight:600}
:lang(hi) section h2{letter-spacing:0;text-transform:none;font-size:1.25rem}
.cards{grid-template-columns:repeat(auto-fill,minmax(min(100%,22rem),1fr));gap:var(--s4) var(--s3)}
.card{border-top:1px solid var(--brand);padding-top:var(--s2)}
.card .pic{border-radius:0;aspect-ratio:3/2}
.card .t{font-size:1.5rem}
.btn{text-transform:uppercase;letter-spacing:.1em;font-size:.85rem;border-radius:0}
:lang(hi) .btn{letter-spacing:0;text-transform:none;font-size:1rem}
.regbox{border-width:1px;background:var(--surface)}
.about{border-block:1px solid var(--line)}
.about .prose p{font-size:1.2rem}
form.enquiry{background:var(--surface);border:1px solid var(--line)}
blockquote{border-left-color:var(--brand)}
.foot{background:#000;border-top:1px solid var(--line)}
"#;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_design_reads_with_any_brand() {
        for style in [Style::Plain, Style::Ledger, Style::Courtyard, Style::Tower] {
            for brand in
                ["#ffff00", "#00ff00", "#0000ff", "#ff69b4", "#777777", "#000000", "#ffffff", "#c9a227"]
            {
                let p = palette(style, Some(brand));
                for (what, fg, bg, large) in pairs(&p) {
                    let need = if large { 3.0 } else { 4.5 };
                    assert!(contrast(fg, bg) >= need, "{style:?} {brand}: {what} is {:.2}", contrast(fg, bg));
                }
            }
        }
    }
}
