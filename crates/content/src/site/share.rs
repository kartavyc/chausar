//! What a chat app shows when somebody sends the link to a page: its title, a line about it and,
//! where the page has an address of its own, a photo. Only words and pictures already on the page
//! are used, because every app that is given the link reads them.

use super::model::{Lang, SiteBody};
use super::render::{Pic, esc};

fn locale(l: Lang) -> &'static str {
    match l {
        Lang::En => "en_IN",
        Lang::Hi => "hi_IN",
    }
}

/// The link preview tags for one page. A preview photo needs a complete `https://` address, so it
/// is left out until the record names the domain. A private link on this Chausar is never written
/// into the page: whoever has it can open the website.
pub fn tags(
    b: &SiteBody,
    lang: Lang,
    title: &str,
    description: &str,
    photo: Option<(&Pic, String)>,
) -> String {
    let mut out = String::new();
    let mut add = |attr: &str, name: &str, content: &str| {
        let content = content.trim();
        if !content.is_empty() {
            out.push_str(&format!(r#"<meta {attr}="{name}" content="{}">"#, esc(content)));
            out.push('\n');
        }
    };
    add("property", "og:type", "website");
    add("property", "og:site_name", &b.business.name);
    add("property", "og:title", title);
    add("property", "og:description", description);
    add("property", "og:locale", locale(lang));
    for other in b.languages.iter().filter(|l| **l != lang) {
        add("property", "og:locale:alternate", locale(*other));
    }
    let photo = photo.and_then(|(pic, alt)| {
        let domain = b.domain.as_deref()?;
        let (_, file) = pic.widths.last()?;
        Some((format!("https://{domain}/{file}"), pic, alt))
    });
    if let Some((address, pic, alt)) = &photo {
        add("property", "og:image", address);
        if pic.width > 0 && pic.height > 0 {
            add("property", "og:image:width", &pic.width.to_string());
            add("property", "og:image:height", &pic.height.to_string());
        }
        add("property", "og:image:alt", alt);
    }
    add("name", "twitter:card", if photo.is_some() { "summary_large_image" } else { "summary" });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(domain: Option<&str>) -> SiteBody {
        let mut b = SiteBody { languages: vec![Lang::En, Lang::Hi], ..Default::default() };
        b.business.name = "Lotus \"Garden\" Homes".into();
        b.business.phone = "+91 90000 55501".into();
        b.domain = domain.map(str::to_owned);
        b
    }
    fn pic() -> Pic {
        Pic {
            widths: vec![(480, "img/a-480.jpg".into()), (960, "img/a-960.jpg".into())],
            width: 960,
            height: 640,
        }
    }

    #[test]
    fn a_photo_needs_the_websites_own_address() {
        let p = pic();
        let with = tags(&body(Some("www.lotus.test")), Lang::Hi, "T", "D", Some((&p, "Outside".into())));
        assert!(
            with.contains(r#"<meta property="og:image" content="https://www.lotus.test/img/a-960.jpg">"#)
        );
        assert!(with.contains(r#"<meta property="og:image:width" content="960">"#));
        assert!(with.contains(r#"<meta property="og:image:alt" content="Outside">"#));
        assert!(with.contains(r#"<meta name="twitter:card" content="summary_large_image">"#));
        assert!(with.contains(r#"<meta property="og:locale" content="hi_IN">"#));
        assert!(with.contains(r#"<meta property="og:locale:alternate" content="en_IN">"#));
        for without in [
            tags(&body(None), Lang::En, "T", "D", Some((&p, "Outside".into()))),
            tags(&body(Some("www.lotus.test")), Lang::En, "T", "D", None),
        ] {
            assert!(!without.contains("og:image"));
            assert!(without.contains(r#"<meta name="twitter:card" content="summary">"#));
        }
    }

    #[test]
    fn words_are_escaped_and_an_empty_line_is_left_out() {
        let out = tags(&body(None), Lang::En, r#"A "quiet" <home> & garden"#, " \n", None);
        assert!(out.contains(r#"content="A &quot;quiet&quot; &lt;home&gt; &amp; garden""#));
        assert!(out.contains(r#"content="Lotus &quot;Garden&quot; Homes""#));
        assert!(!out.contains("og:description"));
        assert!(!out.contains("55501"));
    }
}
