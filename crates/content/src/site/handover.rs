//! Handing a version to the client: a folder and a zip with instructions their web person can
//! follow, what was checked, and what changed since the last delivery. Same version, same zip.

use super::checks::Level;
use super::model::{FormMode, Lang, Listing, SiteBody};
use super::render::Files;
use super::store::{Site, Version};
use super::words;
use chausar_kernel::{Error, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::io::Write;

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Changes {
    /// The version compared with, when there is one.
    pub since: Option<i64>,
    /// Each change in words.
    pub lines: Vec<String>,
    pub files_added: usize,
    pub files_removed: usize,
    pub files_changed: usize,
}

fn listing_line(l: &Listing) -> String {
    words::title(Lang::En, l)
}

/// What changed from one version to another, in words.
pub fn changes(from: Option<&Version>, to: &Version) -> Changes {
    let Some(a) = from else {
        return Changes {
            since: None,
            lines: vec!["First version.".into()],
            files_added: to.files.len(),
            ..Default::default()
        };
    };
    let (x, y) = (&a.body, &to.body);
    let mut lines = vec![];
    if x.design != y.design {
        lines.push(
            format!(
                "Design: {:?} with {} became {:?} with {}.",
                x.design.style,
                x.design.brand.as_deref().unwrap_or("its own colour"),
                y.design.style,
                y.design.brand.as_deref().unwrap_or("its own colour")
            )
            .to_lowercase()
            .replacen("design", "Design", 1),
        );
    }
    if x.business != y.business {
        let (p, q) = (
            serde_json::to_value(&x.business).unwrap_or_default(),
            serde_json::to_value(&y.business).unwrap_or_default(),
        );
        let changed: Vec<String> = q
            .as_object()
            .map(|o| {
                o.iter()
                    .filter(|(k, v)| p.get(k.as_str()) != Some(v))
                    .map(|(k, _)| k.replace('_', " "))
                    .collect()
            })
            .unwrap_or_default();
        lines.push(format!("Business details changed: {}.", changed.join(", ")));
    }
    if x.languages != y.languages {
        lines.push(format!(
            "Languages: {} became {}.",
            x.languages.iter().map(|l| l.code()).collect::<Vec<_>>().join(", "),
            y.languages.iter().map(|l| l.code()).collect::<Vec<_>>().join(", ")
        ));
    }
    if x.home != y.home {
        lines.push("The order of the home page's sections changed.".into());
    }
    if x.form != y.form {
        lines.push("The enquiry form changed.".into());
    }
    if x.domain != y.domain {
        lines.push(format!(
            "Domain: {} became {}.",
            x.domain.as_deref().unwrap_or("none"),
            y.domain.as_deref().unwrap_or("none")
        ));
    }
    for l in &y.listings {
        match x.listings.iter().find(|o| o.id == l.id) {
            None => lines.push(format!("Added: {}.", listing_line(l))),
            Some(o) if o != l => {
                let mut what = vec![];
                if o.price != l.price {
                    let p = |m: &Option<chausar_kernel::Money>| {
                        m.as_ref().map(|m| words::price(Lang::En, m)).unwrap_or_else(|| "on request".into())
                    };
                    what.push(format!("price {} to {}", p(&o.price), p(&l.price)));
                }
                if o.status != l.status {
                    what.push(format!(
                        "status {} to {}",
                        words::status(Lang::En, o.status).to_lowercase(),
                        words::status(Lang::En, l.status).to_lowercase()
                    ));
                }
                if o.registration != l.registration {
                    what.push("registration".into());
                }
                if o.photos != l.photos || o.floor_plan != l.floor_plan {
                    what.push("photos".into());
                }
                if o.tour != l.tour {
                    what.push(match (o.tour.is_empty(), l.tour.is_empty()) {
                        (true, false) => format!("a walkthrough of {} rooms, on its own page", l.tour.len()),
                        (false, true) => "walkthrough taken off".into(),
                        _ => "walkthrough".into(),
                    });
                }
                if o.carpet_sqft != l.carpet_sqft {
                    what.push("carpet area".into());
                }
                if what.is_empty() {
                    what.push("details".into());
                }
                lines.push(format!("Changed: {} ({}).", listing_line(l), what.join(", ")));
            }
            _ => {}
        }
    }
    for o in &x.listings {
        if !y.listings.iter().any(|l| l.id == o.id) {
            lines.push(format!("Removed: {}.", listing_line(o)));
        }
    }
    let (held_x, held_y): (Vec<&str>, Vec<&str>) = (
        x.shown().1.iter().map(|(l, _)| l.id.as_str()).collect(),
        y.shown().1.iter().map(|(l, _)| l.id.as_str()).collect(),
    );
    for l in &y.listings {
        if held_y.contains(&l.id.as_str()) && !held_x.contains(&l.id.as_str()) {
            lines.push(format!("Held back now: {}.", listing_line(l)));
        }
        if !held_y.contains(&l.id.as_str()) && held_x.contains(&l.id.as_str()) {
            lines.push(format!("Shown now: {}.", listing_line(l)));
        }
    }
    for t in &to.texts {
        match a.texts.iter().find(|o| o.key == t.key && o.lang == t.lang) {
            None => lines.push(format!("New text: {} ({}).", t.key, t.lang.code())),
            Some(o) if o.text != t.text => {
                lines.push(format!("Text changed: {} ({}).", t.key, t.lang.code()))
            }
            _ => {}
        }
    }
    for o in &a.texts {
        if !to.texts.iter().any(|t| t.key == o.key && t.lang == o.lang) {
            lines.push(format!("Text removed: {} ({}).", o.key, o.lang.code()));
        }
    }
    let mut c = Changes { since: Some(a.n), lines, ..Default::default() };
    for f in &to.files {
        match a.files.iter().find(|o| o.path == f.path) {
            None => c.files_added += 1,
            Some(o) if o.sha != f.sha => c.files_changed += 1,
            _ => {}
        }
    }
    c.files_removed = a.files.iter().filter(|o| !to.files.iter().any(|f| f.path == o.path)).count();
    if c.lines.is_empty() && c.files_added + c.files_removed + c.files_changed == 0 {
        c.lines.push("Nothing changed.".into());
    }
    c
}

fn form_part(b: &SiteBody, action: Option<&str>) -> String {
    let biz = &b.business;
    let links = format!(
        "Every page also has links that need nothing: call {}{}{}.",
        biz.phone,
        biz.whatsapp.as_ref().map(|w| format!(", WhatsApp {w}")).unwrap_or_default(),
        biz.email.as_ref().map(|e| format!(", email {e}")).unwrap_or_default()
    );
    match (b.form.mode, action) {
        (FormMode::Chausar, Some(a)) => format!(
            "The form sends enquiries to\n  {a}\nThat address is the Chausar of the person who made this site; enquiries arrive there and are passed on to the business. Keep the form's address as it is.\n\nTo test it after uploading: open the contact page, fill in your own name and number, tick the box and send. You should see a thank-you page. Tell the person who made the site, so they can see it arrived.\n\n{links}"
        ),
        (FormMode::Service, Some(a)) => format!(
            "The form sends enquiries to the business's own form service at\n  {a}\nChausar cannot test that address without sending. After uploading, send one test enquiry with your own name and number, and check it arrives where that service delivers.\n\n{links}"
        ),
        _ => format!("This site has no form. {links}"),
    }
}

/// `HANDOVER.txt`, for the client's web person.
pub fn readme(site: &Site, v: &Version, ch: &Changes, action: Option<&str>, date: &str) -> String {
    let b = &v.body;
    let hindi = b.languages.contains(&Lang::Hi);
    let search = match &b.domain {
        Some(d) => format!("The sitemap is at https://{d}/sitemap.xml once the site is online. Add it in Google Search Console for the domain."),
        None => "The site has no domain yet, so it has no sitemap. Ask for a new version once the domain is known.".into(),
    };
    format!(
        "{title}, version {n}
Made with Chausar on {date}. Content {content}.

WHAT IS IN THIS FOLDER
site/        Every file of the website. Upload what is inside this folder, not the folder itself.
CHECKS.txt   What was checked before this version was handed over.
CHANGES.txt  {changes}

PUTTING IT ONLINE
The site is plain files: pages, one stylesheet and pictures. It needs no database, no PHP, no
scripts and no build step, and works on any ordinary web hosting.
- cPanel or similar: open File Manager, or connect by SFTP, go to public_html (or the folder of
  the domain) and upload everything inside site/, keeping the folders as they are.
- Netlify, Cloudflare Pages, GitHub Pages or other static hosting: publish the site/ folder as it is.
- The home page is index.html. 404.html is the page for addresses that do not exist; set it as the
  host's \"not found\" page if the host asks.{hi}
- Keep HTTPS on for the domain.

THE ENQUIRY FORM
{form}

PLEASE DO NOT CHANGE
- RERA registration numbers on listing pages and in the footer come from the business's records.
  If one changes, ask for a new version rather than editing the pages.
- Prices and areas are written from the records, in each language.
- A file edited by hand is replaced by the next version. Ask for changes instead.

GOING BACK
Every version is kept in Chausar. To go back, ask for an earlier version; it comes with its own folder
and zip, like this one.

SEARCH ENGINES
{search}
",
        title = site.title,
        n = v.n,
        content = &v.content[..12],
        changes = match ch.since {
            Some(n) => format!("What changed since version {n}, the last one handed over."),
            None => "This is the first version handed over.".into(),
        },
        hi = if hindi { "\n- The Hindi pages are in hi/, with the same names." } else { "" },
        form = form_part(b, action),
    )
}

pub fn checks_txt(v: &Version, m: &super::measure::Measure) -> String {
    let mut out = format!("Checked when version {} was built.\n\n", v.n);
    let blocking = v.findings.iter().filter(|f| f.level == Level::Blocking).count();
    out.push_str(&format!("Problems that stop a handover: {blocking}.\n"));
    let warn: Vec<_> = v.findings.iter().filter(|f| f.level == Level::Warning).collect();
    if warn.is_empty() {
        out.push_str("Things to know: none.\n");
    } else {
        out.push_str("Things to know:\n");
        for f in warn {
            out.push_str(&format!(
                "- {}{}\n",
                f.problem,
                f.page.as_ref().map(|p| format!(" ({p})")).unwrap_or_default()
            ));
        }
    }
    out.push_str("\nWhat was checked on every page: links and files lead somewhere inside the site, every picture\nhas alt text and a size, one main heading, the language, sized for phones, no scripts, readable\nstructured data, the form has labels, a consent box and a robot trap, and the weight on a phone.\nText and background colours read at 4.5 to 1 or better. Outside links are listed, never opened.\n\nPage                                   Phone, first view   Phone, whole page\n");
    for p in &m.pages {
        out.push_str(&format!(
            "{:<38} {:>10} KB {:>16} KB\n",
            p.path,
            p.weight_first.div_ceil(1024),
            p.weight_all.div_ceil(1024)
        ));
    }
    out
}

/// The zip, the same bytes for the same version: fixed times, sorted names.
pub fn zip(files: &Files, extra: &[(&str, String)]) -> Result<Vec<u8>> {
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut buf);
        let opt = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .last_modified_time(zip::DateTime::default())
            .unix_permissions(0o644);
        let err = |e: zip::result::ZipError| Error::internal(format!("zip: {e}"));
        for (name, text) in extra {
            z.start_file(*name, opt).map_err(err)?;
            z.write_all(text.as_bytes())?;
        }
        for (path, bytes) in files {
            z.start_file(format!("site/{path}"), opt).map_err(err)?;
            z.write_all(bytes)?;
        }
        z.finish().map_err(err)?;
    }
    Ok(buf.into_inner())
}

pub fn slug(s: &str) -> String {
    let s: String =
        s.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let s = s.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
    if s.is_empty() { "site".into() } else { s }
}

/// `2026-12-16` for a time in milliseconds, in UTC.
pub fn date(ms: i64) -> String {
    let z = ms.div_euclid(86_400_000) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// The warnings worth telling the client, each once: the same problem on several pages is one
/// thing to know (CHECKS.txt names the pages).
pub fn warnings(findings: &[super::checks::Finding]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for f in findings.iter().filter(|f| f.level == Level::Warning) {
        if !out.contains(&f.problem) {
            out.push(f.problem.clone());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn dates() {
        assert_eq!(super::date(0), "1970-01-01");
        assert_eq!(super::date(1_797_379_200_000), "2026-12-16");
        assert_eq!(super::slug("Kalyani Homes & Co."), "kalyani-homes-co");
    }

    #[test]
    fn a_problem_on_several_pages_is_told_once() {
        use super::super::checks::{Finding, Level};
        let f = |page: &str, problem: &str, level| Finding {
            level,
            code: "x".into(),
            page: Some(page.into()),
            problem: problem.into(),
            fix: None,
        };
        let all = [
            f("index.html", "Headings skip a level (h1 then h3).", Level::Warning),
            f("hi/index.html", "Headings skip a level (h1 then h3).", Level::Warning),
            f("listings/a.html", "A has no photos.", Level::Warning),
            f("contact.html", "A link leads nowhere.", Level::Blocking),
        ];
        assert_eq!(super::warnings(&all), ["Headings skip a level (h1 then h3).", "A has no photos."]);
    }
}
