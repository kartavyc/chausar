//! A table out of a PDF's text layer. A PDF has no cells, only letters placed on a page, so the
//! cells are worked out from where the letters stand: a gap wider than a letter is the border of a
//! cell. What cannot be told apart for certain is refused in `table::shape` (a row that does not
//! split into its header's columns), never guessed. A scan has no letters and is refused.

use super::table::{Cell, Limits};
use chausar_kernel::{Error, Result};
use flate2::read::ZlibDecoder;
use pdf_extract::{MediaBox, OutputDev, OutputError, Transform};
use std::io::Read;

/// Pages read at most.
const PAGES: u32 = 200;

struct Glyph {
    x: f64,
    y: f64,
    end: f64,
    size: f64,
    c: String,
}

#[derive(Default)]
struct Letters {
    pages: Vec<Vec<Glyph>>,
    count: usize,
    most: usize,
}
impl OutputDev for Letters {
    fn begin_page(
        &mut self,
        _: u32,
        _: &MediaBox,
        _: Option<(f64, f64, f64, f64)>,
    ) -> std::result::Result<(), OutputError> {
        self.pages.push(Vec::new());
        Ok(())
    }
    fn end_page(&mut self) -> std::result::Result<(), OutputError> {
        Ok(())
    }
    fn output_character(
        &mut self,
        trm: &Transform,
        width: f64,
        _spacing: f64,
        font_size: f64,
        c: &str,
    ) -> std::result::Result<(), OutputError> {
        self.count += 1;
        if self.count > self.most {
            // Stops the reader; the caller says why.
            return Err(OutputError::FormatError(std::fmt::Error));
        }
        let size = font_size * (trm.m11 * trm.m22).abs().sqrt();
        let (x, y) = (trm.m31, trm.m32);
        if let Some(p) = self.pages.last_mut() {
            p.push(Glyph { x, y, end: x + width * size, size: size.max(0.1), c: c.to_string() });
        }
        Ok(())
    }
    fn begin_word(&mut self) -> std::result::Result<(), OutputError> {
        Ok(())
    }
    fn end_word(&mut self) -> std::result::Result<(), OutputError> {
        Ok(())
    }
    fn end_line(&mut self) -> std::result::Result<(), OutputError> {
        Ok(())
    }
}

/// Every compressed part of the file unpacked into nothing first, so a small PDF that unpacks to
/// gigabytes is refused before the reader holds it in memory.
pub(super) fn unpacked_size(bytes: &[u8], lim: &Limits) -> Result<()> {
    let mut total = 0u64;
    let mut at = 0;
    while let Some(i) = find(&bytes[at..], b"stream") {
        let mut start = at + i + 6;
        if bytes.get(start) == Some(&b'\r') {
            start += 1;
        }
        if bytes.get(start) == Some(&b'\n') {
            start += 1;
        }
        let end = find(&bytes[start..], b"endstream").map_or(bytes.len(), |e| start + e);
        if bytes.get(start) == Some(&0x78) {
            let left = lim.unpacked_bytes.saturating_sub(total);
            let n =
                std::io::copy(&mut ZlibDecoder::new(&bytes[start..end]).take(left + 1), &mut std::io::sink())
                    .unwrap_or(0);
            total += n;
            if total > lim.unpacked_bytes {
                return Err(Error::invalid(format!(
                    "The PDF unpacks to more than {} MB.",
                    lim.unpacked_bytes / (1024 * 1024)
                ))
                .recovery("Ask for the same report as a spreadsheet or CSV."));
            }
        }
        at = (end + b"endstream".len()).min(bytes.len()).max(start);
    }
    Ok(())
}

fn find(h: &[u8], n: &[u8]) -> Option<usize> {
    h.windows(n.len()).position(|w| w == n)
}

/// The lines of every page, top to bottom, each split into cells where the letters stand apart.
pub fn grid(bytes: &[u8], lim: &Limits) -> Result<Vec<Vec<Cell>>> {
    unpacked_size(bytes, lim)?;
    let broken = || Error::invalid("The PDF cannot be opened; it may be damaged.");
    let doc = std::panic::catch_unwind(|| pdf_extract::Document::load_mem(bytes))
        .map_err(|_| broken())?
        .map_err(|_| broken())?;
    if doc.is_encrypted() {
        return Err(Error::invalid("The PDF is locked with a password.")
            .recovery("Ask for the report without a password, or as a spreadsheet or CSV."));
    }
    if doc.get_pages().len() > PAGES as usize {
        return Err(Error::invalid(format!("The PDF has more than {PAGES} pages."))
            .recovery("Send it in parts, for example one month at a time."));
    }
    let most = lim.lines.saturating_mul(80);
    let mut out = Letters { most, ..Default::default() };
    let done =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| pdf_extract::output_doc(&doc, &mut out)))
            .map_err(|_| broken())?;
    if out.count > most {
        return Err(Error::invalid(format!("The PDF holds more than {most} letters."))
            .recovery("Send it in parts, for example one month at a time."));
    }
    done.map_err(|e| broken().detail(format!("{e:?}")))?;
    let mut grid = Vec::new();
    for page in out.pages {
        for line in lines(page) {
            grid.push(cells(line));
            if grid.len() > lim.lines {
                return Err(lim.too_many_lines());
            }
        }
    }
    if grid.iter().all(|r| r.iter().all(Cell::is_empty)) {
        return Err(Error::invalid(
            "This PDF has no text in it. It looks like a scan or a picture of pages, and a table cannot be read from a picture.",
        )
        .recovery("Ask for the same report as a spreadsheet or CSV."));
    }
    Ok(grid)
}

/// Letters on the same height are one line; lines run from the top of the page down.
fn lines(mut g: Vec<Glyph>) -> Vec<Vec<Glyph>> {
    g.sort_by(|a, b| b.y.total_cmp(&a.y).then(a.x.total_cmp(&b.x)));
    let mut out: Vec<Vec<Glyph>> = Vec::new();
    for l in g {
        match out.last_mut() {
            Some(line) if (line[0].y - l.y).abs() <= line[0].size * 0.5 => line.push(l),
            _ => out.push(vec![l]),
        }
    }
    for line in &mut out {
        line.sort_by(|a, b| a.x.total_cmp(&b.x));
    }
    out
}

/// A gap of more than one letter's height is the border between two cells; a smaller one is a space.
fn cells(line: Vec<Glyph>) -> Vec<Cell> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut last_end: Option<f64> = None;
    for g in line {
        if g.c.trim().is_empty() {
            continue;
        }
        if let Some(e) = last_end {
            let gap = g.x - e;
            if gap > g.size {
                out.push(Cell::text(std::mem::take(&mut cur)));
            } else if gap > g.size * 0.1 {
                cur.push(' ');
            }
        }
        cur.push_str(&g.c);
        last_end = Some(g.end);
    }
    if !cur.is_empty() {
        out.push(Cell::text(cur));
    }
    out
}
