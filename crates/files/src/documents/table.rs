//! A table read out of a file a client sent: CSV and its cousins, xlsx, xls and a PDF's text. It says what it
//! found (sheets, header row, columns, rows, a few sample rows, the notes above and below) so a
//! person or an agent can decide how to read it, and gives every row when asked.
//!
//! A client's file is outside text. Cells are data: a formula is never run, its stored value is
//! read as a value and marked `formula`. Everything is bounded, and a bound that is reached is an
//! error that names it, never a quiet cut.

use super::{table_pdf, table_text};
use chausar_kernel::{Error, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Cursor, Read};

/// How far a file may go. One value for the engine; tests make smaller ones.
#[derive(Debug, Clone)]
pub struct Limits {
    /// Bytes of the file as sent.
    pub file_bytes: usize,
    /// Bytes of a workbook once unpacked, all its parts together.
    pub unpacked_bytes: u64,
    /// Rows of the table under its header.
    pub rows: usize,
    /// Lines of the file, notes and empty lines included.
    pub lines: usize,
    /// Columns that hold something.
    pub cols: usize,
    /// Cells in one line of text before its empty end is cut off, and the column of a workbook cell.
    pub raw_cols: usize,
    /// Letters in one cell (Excel's own limit).
    pub cell_chars: usize,
    /// Cells an xls workbook may span, empty ones included.
    pub xls_cells: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Limits {
            file_bytes: 25 * 1024 * 1024,
            unpacked_bytes: 200 * 1024 * 1024,
            rows: 50_000,
            lines: 52_000,
            cols: 200,
            raw_cols: 16_384,
            cell_chars: 32_767,
            xls_cells: 3_000_000,
        }
    }
}
impl Limits {
    pub(crate) fn too_wide(&self, line: usize) -> Error {
        Error::invalid(format!("Row {line} of the file has more than {} cells.", self.raw_cols))
            .recovery("Send the table alone, without the empty columns after it.")
    }
    pub(crate) fn too_long(&self, line: usize, col: usize) -> Error {
        Error::invalid(format!(
            "Row {line}, column {col} of the file holds more than {} letters.",
            self.cell_chars
        ))
        .recovery("A cell that long is not part of a table. Send the table alone.")
    }
    pub(crate) fn too_many_lines(&self) -> Error {
        Error::invalid(format!("The file has more than {} lines.", self.lines))
            .recovery("Send it in parts, for example one month at a time.")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A number as the workbook stored it, written out in full.
    Number,
    /// A date the workbook stored as a date, written `2026-11-05` (with the time when it has one).
    Date,
    Bool,
    /// A workbook error such as `#N/A`.
    Error,
}

/// One cell as text. Text files have only text; a workbook says what kind a cell was.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Cell {
    pub v: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<Kind>,
    /// The cell held a formula; `v` is the value the workbook stored, which was never worked out here.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub formula: bool,
}
impl Cell {
    pub fn text(v: String) -> Self {
        Cell { v, kind: None, formula: false }
    }
    pub fn is_empty(&self) -> bool {
        self.v.trim().is_empty()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Row {
    /// The row's number in the file or sheet, counted from 1 as the client sees it.
    pub n: usize,
    /// One cell for each column, in the order of `columns`.
    pub cells: Vec<Cell>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SheetInfo {
    pub name: String,
    /// Lines that hold anything.
    pub rows: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TableFormat {
    Text,
    Xlsx,
    Xls,
    /// The text layer of a PDF, cells worked out from where the letters stand.
    Pdf,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Table {
    /// Of the file's bytes, so the same file is known again.
    pub sha256: String,
    pub format: TableFormat,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encoding: Option<String>,
    /// `tab`, `;`, `,` or `|`, for text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delimiter: Option<String>,
    /// Every sheet of a workbook.
    pub sheets: Vec<SheetInfo>,
    /// The sheet the table was read from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet: Option<String>,
    /// The row the column names are on, counted from 1.
    pub header_row: usize,
    pub columns: Vec<String>,
    /// Rows under the header, empty ones not counted.
    pub rows: usize,
    /// Lines above the header, as text: titles, account numbers, periods.
    pub above: Vec<String>,
    /// Lines after the table, as text: totals, closing balances, notes.
    pub below: Vec<String>,
    /// Empty rows inside the table, left out.
    pub blank_rows: usize,
    /// Lines inside the table that are not rows of it, as text: in a PDF, page numbers and the
    /// header repeated on each page.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub between: Vec<String>,
    /// Cells that held a formula.
    pub formulas: usize,
    /// The first rows, as they are.
    pub sample: Vec<Row>,
    /// Every row, when asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub all: Option<Vec<Row>>,
}

/// What to read and how.
#[derive(Debug, Clone, Default)]
pub struct Want {
    pub sheet: Option<String>,
    /// The header row, counted from 1, when it is known.
    pub header_row: Option<usize>,
    /// Column names that must be on the header row; the first row with all of them is the header.
    pub expect: Vec<String>,
    pub all: bool,
}

/// Column names compared without case, spaces or punctuation.
pub fn norm(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

pub fn read(bytes: &[u8], want: &Want, lim: &Limits) -> Result<Table> {
    if bytes.len() > lim.file_bytes {
        return Err(Error::invalid(format!(
            "The file is larger than {} MB.",
            lim.file_bytes / (1024 * 1024)
        ))
        .recovery("Send it in parts, for example one month at a time."));
    }
    if bytes.is_empty() {
        return Err(Error::invalid("The file is empty."));
    }
    let sha256 = hex::encode(Sha256::digest(bytes));
    let (format, grid, sheets, sheet, encoding, delimiter) = if bytes.starts_with(b"PK\x03\x04") {
        let (sheets, name, grid) = xlsx(bytes, want, lim)?;
        (TableFormat::Xlsx, grid, sheets, Some(name), None, None)
    } else if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
        let (sheets, name, grid) = xls(bytes, want, lim)?;
        (TableFormat::Xls, grid, sheets, Some(name), None, None)
    } else if bytes.len() >= 5 && find(&bytes[..bytes.len().min(1024)], b"%PDF-") {
        if want.sheet.is_some() {
            return Err(Error::invalid("This file is a PDF and has no sheets."));
        }
        (TableFormat::Pdf, table_pdf::grid(bytes, lim)?, vec![], None, None, None)
    } else {
        if want.sheet.is_some() {
            return Err(Error::invalid("This file is text and has no sheets."));
        }
        let (text, enc) = table_text::decode(bytes)?;
        let d = table_text::delimiter(&text);
        let grid = table_text::rows(&text, d, lim)?;
        let name = if d == '\t' { "tab".to_string() } else { d.to_string() };
        (TableFormat::Text, grid, vec![], None, Some(enc.to_string()), Some(name))
    };
    shape(grid, want, lim, Shaped { sha256, format, sheets, sheet, encoding, delimiter })
}

fn find(h: &[u8], n: &[u8]) -> bool {
    h.windows(n.len()).any(|w| w == n)
}

struct Shaped {
    sha256: String,
    format: TableFormat,
    sheets: Vec<SheetInfo>,
    sheet: Option<String>,
    encoding: Option<String>,
    delimiter: Option<String>,
}

fn filled(r: &[Cell]) -> usize {
    r.iter().filter(|c| !c.is_empty()).count()
}
fn line_text(r: &[Cell]) -> String {
    r.iter().filter(|c| !c.is_empty()).map(|c| c.v.trim()).collect::<Vec<_>>().join(" | ")
}
/// Words that start a row of totals or balances rather than a row of the table.
pub fn totals_word(first: &str) -> bool {
    let f = first.trim().to_lowercase();
    ["total", "grand total", "sub total", "subtotal", "closing balance", "opening balance", "balance carried"]
        .iter()
        .any(|w| f == *w || f.starts_with(&format!("{w} ")) || f.starts_with(&format!("{w}:")))
}

fn shape(mut grid: Vec<Vec<Cell>>, want: &Want, lim: &Limits, s: Shaped) -> Result<Table> {
    // Cells past the last one that holds anything are not columns.
    let mut formulas = 0;
    for (i, r) in grid.iter_mut().enumerate() {
        while r.last().is_some_and(Cell::is_empty) {
            r.pop();
        }
        if r.len() > lim.cols {
            return Err(Error::invalid(format!(
                "Row {} of the file has more than {} columns.",
                i + 1,
                lim.cols
            ))
            .recovery("Send the table alone, without what is beside it."));
        }
        for (j, c) in r.iter().enumerate() {
            if c.v.chars().count() > lim.cell_chars {
                return Err(lim.too_long(i + 1, j + 1));
            }
            formulas += usize::from(c.formula);
        }
    }
    if grid.iter().all(|r| filled(r) == 0) {
        return Err(Error::invalid("The file has no table in it."));
    }
    let header = header_row(&grid, want)?;
    let width = grid[header].len().max(grid.iter().skip(header + 1).map(Vec::len).max().unwrap_or(0));
    let mut columns: Vec<String> = Vec::with_capacity(width);
    for j in 0..width {
        let raw = grid[header]
            .get(j)
            .map(|c| c.v.split_whitespace().collect::<Vec<_>>().join(" "))
            .unwrap_or_default();
        let base = if raw.is_empty() { format!("Column {}", j + 1) } else { raw };
        let mut name = base.clone();
        let mut k = 2;
        while columns.iter().any(|c| norm(c) == norm(&name)) {
            name = format!("{base} ({k})");
            k += 1;
        }
        columns.push(name);
    }
    let above = grid[..header].iter().filter(|r| filled(r) > 0).map(|r| line_text(r)).collect();
    // The table ends at its last row that looks like one: more than a third of the columns filled
    // and not a row of totals. What follows is kept as notes.
    let named = filled(&grid[header]).max(1);
    let mut end = grid.len();
    while end > header + 1 {
        let r = &grid[end - 1];
        let first = r.iter().find(|c| !c.is_empty()).map(|c| c.v.as_str()).unwrap_or("");
        if filled(r) == 0 || filled(r) * 3 <= named || totals_word(first) {
            end -= 1;
        } else {
            break;
        }
    }
    let below = grid[end..].iter().filter(|r| filled(r) > 0).map(|r| line_text(r)).collect();
    let mut body: Vec<Row> = Vec::new();
    let mut blank_rows = 0;
    let mut between = Vec::new();
    let pdf = s.format == TableFormat::Pdf;
    let head: Vec<String> = grid[header].iter().map(|c| norm(&c.v)).collect();
    for (i, r) in grid.drain(..end).enumerate().skip(header + 1) {
        if filled(&r) == 0 {
            blank_rows += 1;
            continue;
        }
        if pdf {
            // A PDF has no empty cells, only letters: a line with a cell missing cannot be put
            // into columns for certain, so it is refused rather than shifted.
            if filled(&r) * 3 <= named || r.iter().map(|c| norm(&c.v)).eq(head.iter().cloned()) {
                between.push(line_text(&r));
                continue;
            }
            if r.len() != head.len() {
                return Err(Error::invalid(format!(
                    "Line {} of the PDF does not split into the {} columns of its header, so its cells cannot be told apart for certain.",
                    i + 1,
                    head.len()
                ))
                .recovery("Ask for the same report as a spreadsheet or CSV."));
            }
        }
        let mut cells = r;
        cells.resize(width, Cell::default());
        body.push(Row { n: i + 1, cells });
    }
    if body.len() > lim.rows {
        return Err(Error::invalid(format!("The table has more than {} rows.", lim.rows))
            .recovery("Send it in parts, for example one month at a time."));
    }
    Ok(Table {
        sha256: s.sha256,
        format: s.format,
        encoding: s.encoding,
        delimiter: s.delimiter,
        sheets: s.sheets,
        sheet: s.sheet,
        header_row: header + 1,
        columns,
        rows: body.len(),
        above,
        below,
        blank_rows,
        between,
        formulas,
        sample: body.iter().take(5).cloned().collect(),
        all: want.all.then_some(body),
    })
}

fn header_row(grid: &[Vec<Cell>], want: &Want) -> Result<usize> {
    if let Some(h) = want.header_row {
        if h == 0 || h > grid.len() || filled(&grid[h - 1]) == 0 {
            return Err(Error::invalid(format!("Row {h} of the file is not a row of column names.")));
        }
        return Ok(h - 1);
    }
    if !want.expect.is_empty() {
        let need: Vec<String> = want.expect.iter().map(|c| norm(c)).collect();
        return grid
            .iter()
            .take(200)
            .position(|r| {
                let have: Vec<String> = r.iter().map(|c| norm(&c.v)).collect();
                need.iter().all(|n| have.contains(n))
            })
            .ok_or_else(|| {
                Error::invalid(format!(
                    "No row of the file has all of these columns: {}.",
                    want.expect.join(", ")
                ))
            });
    }
    // The widest rows are the table's; its header is the first of them that is all words.
    let widest = grid.iter().map(|r| filled(r)).max().unwrap_or(0);
    let words = |r: &Vec<Cell>| {
        r.iter().filter(|c| !c.is_empty()).all(|c| c.kind.is_none() && c.v.trim().parse::<f64>().is_err())
    };
    Ok(grid
        .iter()
        .position(|r| filled(r) >= 2 && filled(r) * 5 >= widest * 4 && words(r))
        .or_else(|| grid.iter().position(|r| filled(r) > 0))
        .unwrap_or(0))
}

/// A number written out as Excel shows it: at most 15 significant digits, no exponent.
fn number(f: f64) -> String {
    if !f.is_finite() {
        return f.to_string();
    }
    if f == f.trunc() && f.abs() < 1e15 {
        return format!("{}", f as i64);
    }
    let digits = 14 - f.abs().log10().floor() as i32;
    let s = format!("{:.*}", digits.clamp(0, 20) as usize, f);
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s };
    if s == "-0" { "0".into() } else { s }
}

fn from_data(d: &calamine::Data) -> Cell {
    use calamine::Data;
    let (v, kind) = match d {
        Data::Empty => (String::new(), None),
        Data::String(s) => (s.clone(), None),
        Data::Int(i) => (i.to_string(), Some(Kind::Number)),
        Data::Float(f) => (number(*f), Some(Kind::Number)),
        Data::Bool(b) => (if *b { "TRUE" } else { "FALSE" }.into(), Some(Kind::Bool)),
        Data::DateTime(x) if x.is_datetime() => {
            let (y, mo, d, h, mi, se, _) = x.to_ymd_hms_milli();
            let v = if (h, mi, se) == (0, 0, 0) {
                format!("{y:04}-{mo:02}-{d:02}")
            } else {
                format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{se:02}")
            };
            (v, Some(Kind::Date))
        }
        Data::DateTime(x) => (number(x.as_f64()), Some(Kind::Number)),
        Data::DateTimeIso(s) | Data::DurationIso(s) => (s.clone(), Some(Kind::Date)),
        Data::Error(e) => (format!("{e}"), Some(Kind::Error)),
    };
    Cell { v, kind, formula: false }
}

/// Every part of a workbook unpacked and counted before anything reads it, so a small file that
/// unpacks to gigabytes is refused instead of filling the memory.
pub(super) fn unpacked_size(bytes: &[u8], lim: &Limits) -> Result<()> {
    let bomb = || {
        Error::invalid(format!(
            "The workbook unpacks to more than {} MB.",
            lim.unpacked_bytes / (1024 * 1024)
        ))
        .recovery("Send the table alone, or save it as CSV.")
    };
    let broken = || Error::invalid("The workbook cannot be opened; it may be damaged.");
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| broken())?;
    if z.len() > 10_000 {
        return Err(bomb());
    }
    let mut total = 0u64;
    for i in 0..z.len() {
        let f = z.by_index(i).map_err(|_| broken())?;
        let left = lim.unpacked_bytes.saturating_sub(total);
        let n = std::io::copy(&mut f.take(left + 1), &mut std::io::sink()).map_err(|_| broken())?;
        total += n;
        if total > lim.unpacked_bytes {
            return Err(bomb());
        }
    }
    Ok(())
}

fn pick(names: &[String], want: &Want) -> Result<String> {
    match &want.sheet {
        Some(s) => names.iter().find(|n| norm(n) == norm(s)).cloned().ok_or_else(|| {
            Error::invalid(format!("The workbook has no sheet called \"{s}\". It has: {}.", names.join(", ")))
        }),
        None => names.first().cloned().ok_or_else(|| Error::invalid("The workbook has no sheets.")),
    }
}

fn xlsx(bytes: &[u8], want: &Want, lim: &Limits) -> Result<(Vec<SheetInfo>, String, Vec<Vec<Cell>>)> {
    use calamine::{Reader, Xlsx};
    unpacked_size(bytes, lim)?;
    let broken = |e: calamine::XlsxError| {
        Error::invalid("The workbook cannot be opened; it may be damaged.").detail(e.to_string())
    };
    let mut wb: Xlsx<_> = Xlsx::new(Cursor::new(bytes)).map_err(broken)?;
    let names = wb.sheet_names();
    let chosen = pick(&names, want)?;
    let mut sheets = Vec::new();
    let mut grid = Vec::new();
    for name in &names {
        let mut g: Vec<Vec<Cell>> = Vec::new();
        let mut r = wb.worksheet_cells_reader(name).map_err(broken)?;
        // Other sheets are only counted, a row at a time, never held.
        let (mut counted, mut last) = (0usize, None);
        while let Some(c) = r.next_cell_with_formula_metadata().map_err(broken)? {
            let (row, col) = (c.pos.0 as usize, c.pos.1 as usize);
            let mut cell = from_data(&calamine::Data::from(c.value));
            cell.formula = c.formula.is_some();
            if cell.is_empty() {
                continue;
            }
            if *name != chosen {
                if last != Some(row) {
                    counted += 1;
                    last = Some(row);
                }
                continue;
            }
            if row >= lim.lines {
                return Err(lim.too_many_lines());
            }
            if col >= lim.raw_cols.min(lim.cols * 4) {
                return Err(Error::invalid(format!(
                    "Sheet \"{name}\" has something in column {}, past the {} columns a table may have.",
                    col + 1,
                    lim.cols
                ))
                .recovery("Send the table alone, without what is beside it."));
            }
            if g.len() <= row {
                g.resize_with(row + 1, Vec::new);
            }
            let line = &mut g[row];
            if line.len() <= col {
                line.resize(col + 1, Cell::default());
            }
            line[col] = cell;
        }
        let rows = if *name == chosen { g.iter().filter(|r| filled(r) > 0).count() } else { counted };
        sheets.push(SheetInfo { name: name.clone(), rows });
        if *name == chosen {
            grid = g;
        }
    }
    Ok((sheets, chosen, grid))
}

fn xls(bytes: &[u8], want: &Want, lim: &Limits) -> Result<(Vec<SheetInfo>, String, Vec<Vec<Cell>>)> {
    use calamine::{Reader, Xls, XlsOptions};
    let mut opts = XlsOptions::default();
    opts.max_cells = lim.xls_cells;
    let mut wb = Xls::new_with_options(Cursor::new(bytes), opts).map_err(|e| match e {
        calamine::XlsError::CellLimitExceeded { .. } => {
            Error::invalid(format!("The workbook spans more than {} cells.", lim.xls_cells))
                .recovery("Send the table alone, or save it as CSV.")
        }
        e => Error::invalid("The workbook cannot be opened; it may be damaged.").detail(e.to_string()),
    })?;
    let names = wb.sheet_names();
    let chosen = pick(&names, want)?;
    let mut sheets = Vec::new();
    let mut grid = Vec::new();
    for name in &names {
        let range = wb
            .worksheet_range(name)
            .map_err(|e| Error::invalid("A sheet cannot be read.").detail(e.to_string()))?;
        let formulas = wb.worksheet_formula(name).unwrap_or_default();
        let (r0, c0) = range.start().unwrap_or((0, 0));
        let mut g: Vec<Vec<Cell>> = vec![Vec::new(); r0 as usize];
        for (i, row) in range.rows().enumerate() {
            let mut line = vec![Cell::default(); c0 as usize];
            for (j, d) in row.iter().enumerate() {
                let mut cell = from_data(d);
                let pos = (r0 + i as u32, c0 + j as u32);
                cell.formula = formulas.get_value(pos).is_some_and(|f| !f.is_empty());
                line.push(cell);
            }
            g.push(line);
        }
        if g.len() > lim.lines {
            return Err(lim.too_many_lines());
        }
        sheets.push(SheetInfo { name: name.clone(), rows: g.iter().filter(|r| filled(r) > 0).count() });
        if *name == chosen {
            grid = g;
        }
    }
    Ok((sheets, chosen, grid))
}
