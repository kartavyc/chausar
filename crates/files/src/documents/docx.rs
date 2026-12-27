//! Word documents written directly as WordprocessingML: real headings, lists, tables, links and
//! page numbers, A4 pages, and fonts that carry Devanagari and the rupee sign.

use super::Style;
use super::blocks::{Align, Block, Span};
use chausar_kernel::{Error, Result};
use std::io::Write;

fn x(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

struct Doc {
    body: String,
    links: Vec<String>,
    /// Ordered lists each restart numbering, so each gets its own numbering instance.
    nums: Vec<u32>,
    style: Style,
}

impl Doc {
    fn link_id(&mut self, url: &str) -> String {
        let i = match self.links.iter().position(|u| u == url) {
            Some(i) => i,
            None => {
                self.links.push(url.to_string());
                self.links.len() - 1
            }
        };
        format!("rIdL{}", i + 1)
    }
    fn runs(&mut self, spans: &[Span], extra: &str) -> String {
        let mut o = String::new();
        for s in spans {
            let mut rpr = String::from(extra);
            if s.bold {
                rpr.push_str("<w:b/><w:bCs/>");
            }
            if s.italic {
                rpr.push_str("<w:i/><w:iCs/>");
            }
            if s.code {
                rpr.push_str("<w:rFonts w:ascii=\"Consolas\" w:hAnsi=\"Consolas\" w:cs=\"Consolas\"/><w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"F3F4F6\"/>");
            }
            let link = s.link.as_deref().filter(|u| u.starts_with("http") || u.starts_with("mailto:"));
            if link.is_some() {
                rpr.push_str("<w:rStyle w:val=\"Hyperlink\"/>");
            }
            let mut run = String::new();
            for (i, line) in s.text.split('\n').enumerate() {
                if i > 0 {
                    run.push_str("<w:br/>");
                }
                run.push_str(&format!("<w:t xml:space=\"preserve\">{}</w:t>", x(line)));
            }
            let r = format!("<w:r><w:rPr>{rpr}</w:rPr>{run}</w:r>");
            match link {
                Some(u) => {
                    let id = self.link_id(u);
                    o.push_str(&format!("<w:hyperlink r:id=\"{id}\">{r}</w:hyperlink>"));
                }
                None => o.push_str(&r),
            }
        }
        o
    }
    fn para(&mut self, style: Option<&str>, ppr: &str, spans: &[Span]) -> String {
        let st = style.map(|s| format!("<w:pStyle w:val=\"{s}\"/>")).unwrap_or_default();
        let runs = self.runs(spans, "");
        format!("<w:p><w:pPr>{st}{ppr}</w:pPr>{runs}</w:p>")
    }
    fn blocks(&mut self, v: &[Block], depth: u32, num: Option<(u32, bool)>) {
        let mut first_para_after_title = false;
        for b in v {
            match b {
                Block::Heading(n, s) => {
                    let style = if *n == 1 { "Title".to_string() } else { format!("Heading{}", (n - 1).min(3)) };
                    let p = self.para(Some(&style), "", s);
                    self.body.push_str(&p);
                    first_para_after_title = *n == 1;
                }
                Block::Para(s) => {
                    let p = match num {
                        Some((id, _)) => self.para(Some("ListParagraph"), &format!("<w:numPr><w:ilvl w:val=\"{}\"/><w:numId w:val=\"{id}\"/></w:numPr>", depth.saturating_sub(1).min(8)), s),
                        None if first_para_after_title => self.para(Some("Subtitle"), "", s),
                        None => self.para(None, "", s),
                    };
                    self.body.push_str(&p);
                    first_para_after_title = false;
                }
                Block::List { ordered, items, .. } => {
                    let id = if *ordered {
                        let id = 3 + self.nums.len() as u32;
                        self.nums.push(id);
                        id
                    } else {
                        1
                    };
                    for it in items {
                        // The first paragraph carries the bullet; the rest of the item is indented under it.
                        let mut first = true;
                        for inner in it {
                            match inner {
                                Block::Para(_) if first => self.blocks(std::slice::from_ref(inner), depth + 1, Some((id, *ordered))),
                                Block::List { .. } => self.blocks(std::slice::from_ref(inner), depth + 1, None),
                                other => self.blocks(std::slice::from_ref(other), depth, None),
                            }
                            first = false;
                        }
                    }
                }
                Block::Table { align, head, rows } => self.table(align, head, rows),
                Block::Quote(v) => {
                    for inner in v {
                        if let Block::Para(s) = inner {
                            let p = self.para(Some("Quote"), "", s);
                            self.body.push_str(&p);
                        } else {
                            self.blocks(std::slice::from_ref(inner), depth, None);
                        }
                    }
                }
                Block::Code(c) => {
                    for line in c.lines() {
                        let p = self.para(Some("Code"), "", &[Span { text: line.to_string(), ..Default::default() }]);
                        self.body.push_str(&p);
                    }
                }
                Block::Rule => self.body.push_str("<w:p><w:pPr><w:pBdr><w:bottom w:val=\"single\" w:sz=\"6\" w:space=\"1\" w:color=\"D1D5DB\"/></w:pBdr></w:pPr></w:p>"),
            }
        }
    }
    fn table(&mut self, align: &[Align], head: &[Vec<Span>], rows: &[Vec<Vec<Span>>]) {
        let cols = head.len().max(rows.iter().map(Vec::len).max().unwrap_or(0)).max(1);
        let width = 9000 / cols as u32;
        let jc = |i: usize| match align.get(i) {
            Some(Align::Right) => "<w:jc w:val=\"right\"/>",
            Some(Align::Center) => "<w:jc w:val=\"center\"/>",
            _ => "",
        };
        let mut t = String::from(
            "<w:tbl><w:tblPr><w:tblStyle w:val=\"ChausarTable\"/><w:tblW w:w=\"5000\" w:type=\"pct\"/><w:tblLook w:val=\"04A0\" w:firstRow=\"1\"/></w:tblPr><w:tblGrid>",
        );
        for _ in 0..cols {
            t.push_str(&format!("<w:gridCol w:w=\"{width}\"/>"));
        }
        t.push_str("</w:tblGrid>");
        let row = |cells: &[Vec<Span>], header: bool, me: &mut Doc| -> String {
            let mut r = String::from("<w:tr>");
            if header {
                r.push_str("<w:trPr><w:tblHeader/><w:cantSplit/></w:trPr>");
            } else {
                r.push_str("<w:trPr><w:cantSplit/></w:trPr>");
            }
            for i in 0..cols {
                let empty = vec![];
                let c = cells.get(i).unwrap_or(&empty);
                let shade =
                    if header { "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"EEF2FF\"/>" } else { "" };
                let runs = me.runs(c, if header { "<w:b/><w:color w:val=\"1E3A8A\"/>" } else { "" });
                r.push_str(&format!(
                    "<w:tc><w:tcPr><w:tcW w:w=\"{width}\" w:type=\"dxa\"/>{shade}</w:tcPr><w:p><w:pPr><w:spacing w:before=\"60\" w:after=\"60\"/>{}</w:pPr>{runs}</w:p></w:tc>",
                    jc(i)
                ));
            }
            r.push_str("</w:tr>");
            r
        };
        if !head.is_empty() {
            let h = row(head, true, self);
            t.push_str(&h);
        }
        for r in rows {
            let b = row(r, false, self);
            t.push_str(&b);
        }
        t.push_str("</w:tbl><w:p/>");
        self.body.push_str(&t);
    }
}

fn styles(style: Style) -> String {
    let (title_jc, title_size, h1_extra) = match style {
        Style::Resume => ("<w:jc w:val=\"center\"/>", 48, "<w:caps/>"),
        Style::Proposal => ("", 52, ""),
        _ => ("", 44, ""),
    };
    let h1_border = if style == Style::Resume {
        "<w:pBdr><w:bottom w:val=\"single\" w:sz=\"8\" w:space=\"1\" w:color=\"111827\"/></w:pBdr>"
    } else {
        ""
    };
    let h1_color = if style == Style::Resume { "111827" } else { "1E3A8A" };
    let subtitle_jc = if style == Style::Resume { "<w:jc w:val=\"center\"/>" } else { "" };
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Calibri" w:hAnsi="Calibri" w:eastAsia="Calibri" w:cs="Nirmala UI"/><w:sz w:val="21"/><w:szCs w:val="21"/><w:color w:val="1D2433"/><w:lang w:val="en-IN" w:bidi="hi-IN"/></w:rPr></w:rPrDefault>
<w:pPrDefault><w:pPr><w:spacing w:after="120" w:line="276" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults>
<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style>
<w:style w:type="paragraph" w:styleId="Title"><w:name w:val="Title"/><w:basedOn w:val="Normal"/><w:next w:val="Subtitle"/><w:qFormat/><w:pPr><w:spacing w:after="60"/>{title_jc}<w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:b/><w:bCs/><w:color w:val="111827"/><w:sz w:val="{title_size}"/><w:szCs w:val="{title_size}"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Subtitle"><w:name w:val="Subtitle"/><w:basedOn w:val="Normal"/><w:qFormat/><w:pPr>{subtitle_jc}<w:spacing w:after="240"/></w:pPr><w:rPr><w:color w:val="4B5563"/><w:sz w:val="20"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:spacing w:before="300" w:after="100"/>{h1_border}<w:outlineLvl w:val="1"/></w:pPr><w:rPr>{h1_extra}<w:b/><w:bCs/><w:color w:val="{h1_color}"/><w:sz w:val="26"/><w:szCs w:val="26"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:spacing w:before="200" w:after="60"/><w:outlineLvl w:val="2"/></w:pPr><w:rPr><w:b/><w:bCs/><w:sz w:val="22"/><w:szCs w:val="22"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Heading3"><w:name w:val="heading 3"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:spacing w:before="160" w:after="40"/><w:outlineLvl w:val="3"/></w:pPr><w:rPr><w:b/><w:bCs/><w:i/><w:sz w:val="21"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="ListParagraph"><w:name w:val="List Paragraph"/><w:basedOn w:val="Normal"/><w:qFormat/><w:pPr><w:spacing w:after="40"/><w:contextualSpacing/></w:pPr></w:style>
<w:style w:type="paragraph" w:styleId="Quote"><w:name w:val="Quote"/><w:basedOn w:val="Normal"/><w:pPr><w:pBdr><w:left w:val="single" w:sz="18" w:space="8" w:color="C7D2FE"/></w:pBdr><w:ind w:left="360"/></w:pPr><w:rPr><w:color w:val="374151"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Code"><w:name w:val="Code"/><w:basedOn w:val="Normal"/><w:pPr><w:shd w:val="clear" w:color="auto" w:fill="F3F4F6"/><w:spacing w:after="0" w:line="240" w:lineRule="auto"/></w:pPr><w:rPr><w:rFonts w:ascii="Consolas" w:hAnsi="Consolas" w:cs="Consolas"/><w:sz w:val="18"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="Footer"><w:name w:val="footer"/><w:basedOn w:val="Normal"/><w:pPr><w:jc w:val="center"/></w:pPr><w:rPr><w:color w:val="6B7280"/><w:sz w:val="16"/></w:rPr></w:style>
<w:style w:type="character" w:styleId="Hyperlink"><w:name w:val="Hyperlink"/><w:rPr><w:color w:val="1D4ED8"/></w:rPr></w:style>
<w:style w:type="table" w:styleId="ChausarTable"><w:name w:val="Chausar Table"/><w:tblPr><w:tblBorders><w:top w:val="single" w:sz="8" w:color="C7D2FE"/><w:bottom w:val="single" w:sz="8" w:color="C7D2FE"/><w:insideH w:val="single" w:sz="4" w:color="E5E7EB"/></w:tblBorders><w:tblCellMar><w:left w:w="120" w:type="dxa"/><w:right w:w="120" w:type="dxa"/></w:tblCellMar></w:tblPr></w:style>
</w:styles>"#
    )
}

fn numbering(ordered: &[u32]) -> String {
    let lvls = |fmt: &str| {
        (0..9)
            .map(|i| {
                let (text, font) = match fmt {
                    "bullet" => ([ "•", "◦", "▪" ][i % 3].to_string(), "<w:rPr><w:rFonts w:ascii=\"Calibri\" w:hAnsi=\"Calibri\"/></w:rPr>"),
                    _ => (format!("%{}.", i + 1), ""),
                };
                format!("<w:lvl w:ilvl=\"{i}\"><w:start w:val=\"1\"/><w:numFmt w:val=\"{}\"/><w:lvlText w:val=\"{text}\"/><w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"{}\" w:hanging=\"300\"/></w:pPr>{font}</w:lvl>",
                    if fmt == "bullet" { "bullet" } else if i % 3 == 1 { "lowerLetter" } else if i % 3 == 2 { "lowerRoman" } else { "decimal" },
                    420 + 360 * i)
            })
            .collect::<String>()
    };
    let mut s = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">",
    );
    s.push_str(&format!("<w:abstractNum w:abstractNumId=\"0\"><w:multiLevelType w:val=\"hybridMultilevel\"/>{}</w:abstractNum>", lvls("bullet")));
    s.push_str(&format!("<w:abstractNum w:abstractNumId=\"1\"><w:multiLevelType w:val=\"hybridMultilevel\"/>{}</w:abstractNum>", lvls("decimal")));
    s.push_str("<w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num>");
    for id in ordered {
        s.push_str(&format!("<w:num w:numId=\"{id}\"><w:abstractNumId w:val=\"1\"/><w:lvlOverride w:ilvl=\"0\"><w:startOverride w:val=\"1\"/></w:lvlOverride></w:num>"));
    }
    s.push_str("</w:numbering>");
    s
}

pub fn render(title: &str, body: &[Block], style: Style) -> Result<Vec<u8>> {
    let mut d = Doc { body: String::new(), links: vec![], nums: vec![], style };
    d.blocks(body, 0, None);
    let footer = !matches!(d.style, Style::Resume | Style::Letter);
    let margin = if style == Style::Resume { 900 } else { 1200 };
    let sect = format!(
        "<w:sectPr>{}<w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:pgMar w:top=\"{margin}\" w:right=\"{margin}\" w:bottom=\"{margin}\" w:left=\"{margin}\" w:header=\"600\" w:footer=\"600\" w:gutter=\"0\"/></w:sectPr>",
        if footer { "<w:footerReference w:type=\"default\" r:id=\"rIdFooter\"/>" } else { "" }
    );
    let document = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><w:body>{}{sect}</w:body></w:document>",
        d.body
    );
    let mut rels = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rIdStyles\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/><Relationship Id=\"rIdNumbering\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering\" Target=\"numbering.xml\"/>",
    );
    if footer {
        rels.push_str("<Relationship Id=\"rIdFooter\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer\" Target=\"footer1.xml\"/>");
    }
    for (i, u) in d.links.iter().enumerate() {
        rels.push_str(&format!("<Relationship Id=\"rIdL{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink\" Target=\"{}\" TargetMode=\"External\"/>", i + 1, x(u)));
    }
    rels.push_str("</Relationships>");
    let footer_xml = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:ftr xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:p><w:pPr><w:pStyle w:val=\"Footer\"/></w:pPr><w:r><w:t xml:space=\"preserve\">Page </w:t></w:r><w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText xml:space=\"preserve\"> PAGE </w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r><w:r><w:t>1</w:t></w:r><w:r><w:fldChar w:fldCharType=\"end\"/></w:r></w:p></w:ftr>";
    let now = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ");
    let core = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:dcterms=\"http://purl.org/dc/terms/\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\"><dc:title>{}</dc:title><dc:creator>Chausar</dc:creator><dcterms:created xsi:type=\"dcterms:W3CDTF\">{now}</dcterms:created></cp:coreProperties>",
        x(title)
    );
    let types = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/><Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/><Override PartName=\"/word/numbering.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml\"/>{}<Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/></Types>",
        if footer {
            "<Override PartName=\"/word/footer1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml\"/>"
        } else {
            ""
        }
    );
    let root_rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/><Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties\" Target=\"docProps/core.xml\"/></Relationships>";

    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut buf);
        let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        let mut part = |name: &str, body: &str| -> Result<()> {
            z.start_file(name, o).map_err(Error::internal)?;
            z.write_all(body.as_bytes())?;
            Ok(())
        };
        part("[Content_Types].xml", &types)?;
        part("_rels/.rels", root_rels)?;
        part("docProps/core.xml", &core)?;
        part("word/document.xml", &document)?;
        part("word/styles.xml", &styles(style))?;
        part("word/numbering.xml", &numbering(&d.nums))?;
        part("word/_rels/document.xml.rels", &rels)?;
        if footer {
            part("word/footer1.xml", footer_xml)?;
        }
        z.finish().map_err(Error::internal)?;
    }
    Ok(buf.into_inner())
}
