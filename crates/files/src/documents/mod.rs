//! Reading documents (`text`) and making them (`make`): PDF, Word, Excel, web pages and Markdown
//! from Markdown content, laid out well enough to send to a client.

pub mod blocks;
pub mod docx;
pub mod html;
pub mod table;
pub mod table_pdf;
pub mod table_text;
pub mod text;
pub mod xlsx;
pub mod xml;

use chausar_kernel::{Error, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    #[default]
    Pdf,
    Docx,
    Xlsx,
    Html,
    Md,
}
impl Format {
    pub fn ext(self) -> &'static str {
        match self {
            Format::Pdf => "pdf",
            Format::Docx => "docx",
            Format::Xlsx => "xlsx",
            Format::Html => "html",
            Format::Md => "md",
        }
    }
}

/// How the document is laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    /// Reports, notes, anything.
    #[default]
    Document,
    /// Name centred on top, contact line under it, ruled section headings, compact lists.
    Resume,
    /// Cover title, accented sections, page numbers.
    Proposal,
    /// Plain and roomy.
    Letter,
}

/// One spreadsheet tab.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Sheet {
    pub name: String,
    pub rows: Vec<Vec<String>>,
    /// First row is a header.
    #[serde(default = "yes")]
    pub header: bool,
}
fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MakeInput {
    /// Where to save it, such as `Proposals/Acme.pdf`. The right extension is added if missing.
    pub path: String,
    pub format: Format,
    /// The document in Markdown: `#` for the title, `##` for sections, lists, tables, **bold**.
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub style: Style,
    /// For `xlsx`: the sheets. Without them, each Markdown table becomes a sheet.
    #[serde(default)]
    pub sheets: Vec<Sheet>,
}

/// What `make` produced: bytes ready to save, or a page that still needs printing to PDF.
pub enum Made {
    Bytes(Vec<u8>),
    PrintPdf { html: String },
}

pub fn target_path(i: &MakeInput) -> String {
    let ext = format!(".{}", i.format.ext());
    if i.path.to_ascii_lowercase().ends_with(&ext) {
        i.path.clone()
    } else {
        format!("{}{ext}", i.path.trim_end_matches('.'))
    }
}

pub fn title_of(i: &MakeInput, b: &[blocks::Block]) -> String {
    i.title.clone().filter(|t| !t.trim().is_empty()).unwrap_or_else(|| {
        b.iter()
            .find_map(|b| match b {
                blocks::Block::Heading(1, s) => Some(blocks::plain(s)),
                _ => None,
            })
            .unwrap_or_else(|| {
                i.path
                    .rsplit('/')
                    .next()
                    .unwrap_or("Document")
                    .rsplit_once('.')
                    .map_or(i.path.clone(), |(s, _)| s.to_string())
            })
    })
}

pub fn make(i: &MakeInput) -> Result<Made> {
    if i.content.trim().is_empty() && !(i.format == Format::Xlsx && !i.sheets.is_empty()) {
        return Err(Error::invalid("The document has no content.").recovery("Write the content in Markdown."));
    }
    let mut b = blocks::parse(&i.content);
    let title = title_of(i, &b);
    // A title given separately leads the document when the content has none.
    if i.title.is_some() && !b.iter().any(|x| matches!(x, blocks::Block::Heading(1, _))) {
        b.insert(
            0,
            blocks::Block::Heading(1, vec![blocks::Span { text: title.clone(), ..Default::default() }]),
        );
    }
    Ok(match i.format {
        Format::Md => {
            let mut s = i.content.trim().to_string();
            if i.title.is_some() && !s.starts_with("# ") {
                s = format!("# {title}\n\n{s}");
            }
            Made::Bytes((s + "\n").into_bytes())
        }
        Format::Html => Made::Bytes(html::render(&title, &b, i.style).into_bytes()),
        Format::Pdf => Made::PrintPdf { html: html::render(&title, &b, i.style) },
        Format::Docx => Made::Bytes(docx::render(&title, &b, i.style)?),
        Format::Xlsx => {
            let sheets = if i.sheets.is_empty() { xlsx::sheets_from(&b, &title) } else { i.sheets.clone() };
            Made::Bytes(xlsx::render(&sheets)?)
        }
    })
}
