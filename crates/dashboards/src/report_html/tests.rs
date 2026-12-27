use super::*;

#[test]
fn only_the_body_is_rebuilt_and_no_original_attributes_survive() {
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
        "scope=",
    ] {
        assert!(!out.contains(forbidden), "{out}");
    }
    assert!(out.contains("<h2>May &amp; June</h2>"));
    assert!(out.contains("<p>Rent &lt; budget. <b>₹500</b></p>"));
    assert!(out.contains("<td>कक्षा</td>"));
    let doc = document("html", page).unwrap();
    assert!(doc.contains(&out));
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
        "<style>p{color:red}</style>",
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
