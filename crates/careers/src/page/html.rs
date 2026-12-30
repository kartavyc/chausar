use super::{Code, Error, PageView, Response, StatusCode, private, stale};

pub(super) fn refused(e: &Error, back: Option<(&str, &str)>, hi: bool) -> Response {
    let status = match e.code {
        Code::NotFound => StatusCode::NOT_FOUND,
        Code::InvalidInput => StatusCode::BAD_REQUEST,
        Code::Internal => StatusCode::INTERNAL_SERVER_ERROR,
        _ => StatusCode::CONFLICT,
    };
    if status == StatusCode::INTERNAL_SERVER_ERROR {
        tracing::error!(detail = ?e.detail, "candidate page: {}", e.message);
    }
    let (message, recovery) = if hi {
        match e.message.as_str() {
            "This link has ended." => ("इस लिंक की अवधि समाप्त हो गई है।", "हमसे नया लिंक माँगें।"),
            "Your search is paused, so nothing was changed." => {
                ("आपकी नौकरी की तलाश रुकी हुई है। कोई बदलाव नहीं हुआ।", "फिर से शुरू करने के लिए हमें लिखें।")
            }
            "What should change?" => ("आप क्या बदलना चाहते हैं?", "बदलाव लिखकर फिर भेजें।"),
            "What would they like to know?" => ("आप क्या जानना चाहते हैं?", "अपना सवाल लिखकर फिर भेजें।"),
            "Write your answer first." => ("पहले अपना जवाब लिखें।", ""),
            text if text == stale().message && back.is_some_and(|(_, id)| id.starts_with("application:")) => {
                ("आवेदन बदल गया है। आपका जवाब दर्ज नहीं हुआ।", "नया संस्करण देखें और फिर जवाब दें।")
            }
            text if text == stale().message => {
                ("जानकारी बदल गई है। आपका जवाब दर्ज नहीं हुआ।", "नई जानकारी देखकर फिर जवाब दें।")
            }
            _ => ("आपका अनुरोध पूरा नहीं हो सका।", "पेज फिर से खोलें या हमें लिखें।"),
        }
    } else {
        (e.message.as_str(), e.recovery.as_deref().unwrap_or(""))
    };
    let link = back
        .map(|(token, _)| {
            let label = if hi {
                "अपने पेज पर वापस जाएँ"
            } else {
                "Back to your page"
            };
            format!(r#"<p><a href="/c/{}">{label}</a></p>"#, esc(token))
        })
        .unwrap_or_default();
    private(status, shell(hi, &format!("<h1>{}</h1><p>{}</p>{link}", esc(message), esc(recovery))))
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}
pub(super) fn shell(hi: bool, body: &str) -> String {
    let (lang, title) = if hi {
        ("hi", "आपकी नौकरी की तलाश")
    } else {
        ("en", "Your job search")
    };
    format!(
        "<!doctype html><html lang=\"{lang}\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>{}</title><style>\
         :root{{color-scheme:light dark}}body{{overflow-wrap:anywhere;font:16px/1.5 system-ui,sans-serif;max-width:38rem;margin:0 auto;padding:1.5rem 1rem 4rem}}h1{{font-size:1.4rem;margin:0 0 1rem}}h2{{font-size:1.05rem;margin:0 0 .4rem}}\
         section{{border:1px solid color-mix(in srgb,currentColor 18%,transparent);border-radius:12px;padding:1rem;margin:0 0 1rem}}ul{{margin:.2rem 0 .8rem;padding-left:1.1rem}}li{{white-space:pre-wrap;overflow-wrap:anywhere}}form{{display:flex;flex-wrap:wrap;gap:.5rem;margin:.4rem 0}}\
         button{{max-width:100%;overflow-wrap:anywhere;font:inherit;min-height:44px;padding:.4rem .9rem;border-radius:8px;border:1px solid color-mix(in srgb,currentColor 35%,transparent);background:transparent;color:inherit;cursor:pointer}}button:focus-visible,input:focus-visible,a:focus-visible{{outline:2px solid;outline-offset:2px}}\
         input[type=text]{{min-width:0;font:inherit;flex:1 1 12rem;min-height:44px;padding:.3rem .6rem;border-radius:8px;border:1px solid color-mix(in srgb,currentColor 35%,transparent);background:transparent;color:inherit}}small{{opacity:.7}}</style></head><body>{body}</body></html>",
        esc(title)
    )
}
pub(super) fn render(token: &str, v: &PageView, hi: bool) -> String {
    let token = esc(token);
    let greeting = if hi { "नमस्ते" } else { "Hello" };
    let mut out = format!("<h1>{greeting} {}</h1>", esc(&v.first_name));
    if v.paused {
        out += if hi {
            "<p>आपकी नौकरी की तलाश रुकी हुई है। फिर से शुरू करने के लिए हमें लिखें।</p>"
        } else {
            "<p>Your search is paused. Write to us when you want to carry on.</p>"
        };
    } else if v.items.is_empty() {
        out += if hi {
            "<p>अभी आपको कुछ करने की ज़रूरत नहीं है।</p>"
        } else {
            "<p>Nothing needs you right now.</p>"
        };
    }
    for i in &v.items {
        out += &format!("<section aria-label=\"{0}\"><h2>{0}</h2>", esc(&i.title));
        if !i.detail.is_empty() {
            out += &format!(
                "<ul>{}</ul>",
                i.detail.iter().map(|d| format!("<li>{}</li>", esc(d))).collect::<String>()
            );
        }
        if let Some(l) = i.link.as_deref().filter(|l| l.starts_with("https://")) {
            let label = if hi {
                "नौकरी का विज्ञापन खोलें"
            } else {
                "Open the job advert"
            };
            out += &format!(
                "<p><a href=\"{}\" rel=\"noreferrer noopener\" target=\"_blank\">{label}</a></p>",
                esc(l)
            );
        }
        if !v.paused {
            let hidden = format!(
                "<input type=\"hidden\" name=\"item\" value=\"{}\"><input type=\"hidden\" name=\"version\" value=\"{}\">",
                esc(&i.id),
                esc(&i.version)
            );
            for c in &i.choices {
                let words = if c.words {
                    format!(
                        "<input type=\"text\" name=\"words\" maxlength=\"2000\" aria-label=\"{}\">",
                        esc(&c.title)
                    )
                } else {
                    String::new()
                };
                out += &format!(
                    "<form method=\"post\" action=\"/c/{token}/answer\">{hidden}{words}<button name=\"action\" value=\"{}\">{}</button></form>",
                    esc(&c.action),
                    esc(&c.title)
                );
            }
        }
        out += "</section>";
    }
    out += if hi {
        "<p><small>यह निजी पेज सिर्फ़ आपके लिए है। इसका लिंक किसी से साझा न करें।</small></p>"
    } else {
        "<p><small>This page is private to you. Please do not share the link.</small></p>"
    };
    shell(hi, &out)
}
