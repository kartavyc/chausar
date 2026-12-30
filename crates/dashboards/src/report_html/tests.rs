use super::*;

fn document(format: &str, body: &str) -> Result<String> {
    Ok(preview(format, body)?.html)
}

#[test]
fn only_the_body_is_rebuilt_with_checked_attributes() {
    let page = r#"<!DOCTYPE html><html lang="en"><head>
        <title>Supplied title</title><meta charset="UTF-8"><meta name="viewport" content="width=device-width">
        </head><body id="source"><main><section class="private">
        <h2 onclick="unwanted()">May &amp; June</h2>
        <p data-target="secret" style="opacity:0">Rent &lt; budget. <b>₹500</b></p>
        <table><caption>Paid</caption><thead><tr><th scope="col">Class</th></tr></thead>
        <tbody><tr><td>कक्षा</td></tr></tbody></table></section></main>
        <!-- hidden text --></body></html>"#;
    let out = fragment("html", page).unwrap();
    for forbidden in [
        "Supplied title",
        "<html",
        "<body",
        "source",
        "private",
        "unwanted",
        "onclick",
        "data-target",
        "secret",
        "style=",
        "hidden text",
        "opacity",
    ] {
        assert!(!out.contains(forbidden), "{out}");
    }
    assert!(out.contains("<h2>May &amp; June</h2>"));
    assert!(out.contains("<p>Rent &lt; budget. <b>₹500</b></p>"));
    assert!(out.contains("<td>कक्षा</td>"));
    let doc = document("html", page).unwrap();
    assert!(doc.contains("<main><section>"));
    assert!(doc.contains("<th scope=\"col\">Class</th>"));
    for forbidden in ["onclick", "unwanted", "opacity", "private", "data-target"] {
        assert!(!doc.contains(forbidden));
    }
    assert!(doc.contains("default-src 'none'"));
    assert!(doc.contains("form-action 'none'"));
    assert!(doc.contains("prefers-color-scheme: dark"));
    assert!(!doc.contains("<script"));
}

#[test]
fn markdown_tables_code_lists_and_named_notes_are_plain_and_readable() {
    let out = fragment(
        "markdown",
        r#"# Progress

- **Ready**[^source]
- ~~Postponed~~

Class | Count
:--- | ---:
Math | 14

```html
<aside>Notes & ideas</aside>
```

[^source]: Reviewed in May.
"#,
    )
    .unwrap();
    for expected in [
        "<h1>Progress</h1>",
        "<strong>Ready</strong>",
        "<del>Postponed</del>",
        "<table>",
        "<td>14</td>",
        "<sup>[1]</sup>",
        "<aside><strong>[1]</strong>",
        "Reviewed in May.",
        "&lt;aside&gt;Notes &amp; ideas&lt;/aside&gt;",
    ] {
        assert!(out.contains(expected), "{out}");
    }
    for forbidden in ["source", "<a ", "href=", "style=", "language-html"] {
        assert!(!out.contains(forbidden), "{out}");
    }
}

#[test]
fn unsupported_elements_including_the_head_refuse_the_whole_report() {
    for html in [
        "<meta http-equiv=refresh content=1>",
        "<base href='/'>",
        "<link rel=stylesheet href='test'>",
        "<style>p{display:none}</style>",
        "<script>example</script>",
        "<iframe></iframe>",
        "<template><p>Other text</p></template>",
        "<svg></svg>",
        "<math></math>",
        "<object></object>",
        "<video></video>",
        "<audio></audio>",
        "<img alt='chart'>",
        "<form><input></form>",
        "<button>Next</button>",
        "<a href='#1'>Read more</a>",
        "<nav>More</nav>",
        "<details>Hidden</details>",
        "<unknown>abc</unknown>",
        "<select><option>A</option></select>",
    ] {
        assert!(fragment("html", &format!("{html}<p>One line</p>")).is_err(), "{html}");
    }
    for md in
        ["[link](#1)", "![](image.png)", "<b>Inline tag</b>", "<https://example.test>", "<table></table>"]
    {
        assert!(fragment("markdown", md).is_err(), "{md}");
    }
}

#[test]
fn limits_are_explicit_and_do_not_truncate_long_or_nested_content() {
    assert!(fragment("text", "wrong format").is_err());
    assert!(fragment("html", "<title>Only a title</title><br>").is_err());
    assert!(fragment("html", "<p>Wrong</section>").is_err());
    assert!(fragment("markdown", "").is_err());
    assert!(fragment("markdown", "null\0character").is_err());
    assert!(fragment("html", &"₹".repeat(MAX_BYTES / 3 + 1)).is_err());
    assert!(fragment("html", &"x".repeat(MAX_BYTES)).unwrap().contains(&"x".repeat(MAX_BYTES)));
    assert!(fragment("html", &"<span>x</span>".repeat(MAX_NODES / 2 + 1)).is_err());
    assert!(fragment("html", &format!("{}x{}", "<div>".repeat(100), "</div>".repeat(100))).is_err());
    assert!(fragment("html", &"<div>".repeat(MAX_BYTES / 5)).is_err());
    assert!(fragment("markdown", &format!("{}text", "> ".repeat(200))).is_err());
}

#[test]
fn shop_layout_is_local_to_the_frame_and_the_export_keeps_the_figures() {
    let source = include_str!("../../tests/shop-week.html");
    let doc = document("html", source).unwrap();
    assert_eq!(doc, document("html", source).unwrap());
    for expected in [
        r#"<html lang="en">"#,
        ".r-totals{display:grid;grid-template-columns:repeat(3, minmax(0, 1fr));",
        ".i-next{background:#e7f6ef;",
        r#"<dd style="color:#11664c;">₹240</dd>"#,
        r#"<table class="r-stock">"#,
        "default-src 'none'",
        "base-uri 'none'",
        "form-action 'none'",
    ] {
        assert!(doc.contains(expected), "{expected}");
    }
    let shared = fragment("html", source).unwrap();
    for page in [doc, shared.clone()] {
        assert!(page.contains("Monday’s order"));
        assert!(page.contains("₹38,400"));
        assert!(page.contains("viewBox=\"0 0 360 76\""));
        assert!(page.contains("<rect "));
        assert!(page.contains("15 packs"));
        assert!(!page.contains("id=\"next\""));
    }
    for forbidden in ["<style", "r-totals", "i-next", "var(--leaf)", "r-stock", "color:#11664c"] {
        assert!(!shared.contains(forbidden));
    }
}

#[test]
fn no_active_css_or_svg_or_external_resources_enter_either_destination() {
    for css in [
        "@import 'other.css';",
        "p {background:url(https://example.test)}",
        "p {background:image-set('other.png' 1x)}",
        "p {--a:url(data:text/plain,hi)}",
        "p {position:fixed}",
        "p {font-size:0}",
        "p {color:transparent}",
        "p {font-family:'</style><script>example</script>'}",
        r"p {background:u\72l(example)}",
        "p::before {content:'other'}",
        "p {color:red} @media (max-width: 400px){p {display:none}}",
        "p {opacity:0}",
        "p {font-family:foo} <a { color:red }",
        "p {grid-template-columns: repeat(999999, 1fr)}",
        "p {color:red",
    ] {
        let source = format!("<style>{css}</style><p>Visible</p>");
        assert!(document("html", &source).is_err(), "{css}");
        assert!(fragment("html", &source).is_err(), "{css}");
    }
    for child in [
        "<script>bad()</script>",
        "<foreignObject><p>Other</p></foreignObject>",
        "<a href='https://example.test'>Link</a>",
        "<use href='#plot'/>",
        "<image href='other.png'/>",
        "<animate attributeName='x'/>",
        "<rect fill='url(#x)'/>",
        "<g onload='bad()'></g>",
        "<line style='stroke:url(other)'/>",
        "<circle r='NaN'/>",
        "<polyline points='0,1 2,3 4'/>",
    ] {
        let source = format!("<p>Chart</p><svg viewBox='0 0 20 20'>{child}</svg>");
        assert!(document("html", &source).is_err(), "{child}");
        assert!(fragment("html", &source).is_err(), "{child}");
    }
    let doc = document("html", r#"<p style="display:none; background:url(other); font-weight:700; position:absolute" onclick="bad()">Visible</p>"#).unwrap();
    assert!(doc.contains(r#"<p style="font-weight:700;">Visible</p>"#));
    assert!(!doc.contains("url(") && !doc.contains("onclick"));
}

#[test]
fn table_headers_checklists_and_numbering_keep_their_meaning() {
    let markdown = "3. Tea\n4. Rice\n\n- [x] Count packs\n- [ ] Order tea\n\nItem | Left\n:-- | --:\nTea | 3";
    let doc = document("markdown", markdown).unwrap();
    assert!(doc.contains("<ol start=\"3\">") && doc.contains("☑ Count packs") && doc.contains("☐ Order tea"));
    assert!(doc.contains(r#"<td style="text-align:right;">3</td>"#));
    assert!(!doc.contains("<input"));
    let table = r#"<table><tr><th scope="colgroup" colspan="2">Stock</th></tr><tr><td rowspan="2">Tea</td><td>3</td></tr><tr><td>4</td></tr></table>"#;
    let doc = document("html", table).unwrap();
    assert!(doc.contains(r#"<th colspan="2" scope="colgroup">Stock</th>"#));
    assert!(doc.contains(r#"<td rowspan="2">Tea</td>"#));
}
