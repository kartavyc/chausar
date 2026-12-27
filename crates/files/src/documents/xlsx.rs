//! Spreadsheets: given sheets, or every table in the Markdown. Numbers and rupee amounts become real
//! numbers with formats, so the sheet adds up.

use super::Sheet;
use super::blocks::{Block, plain};
use chausar_kernel::{Error, Result};
use rust_xlsxwriter::{Color, Format, FormatBorder, Workbook};

/// Tables found in the blocks, each as a sheet.
pub fn sheets_from(blocks: &[Block], title: &str) -> Vec<Sheet> {
    let mut out = Vec::new();
    let mut heading = title.to_string();
    for b in blocks {
        match b {
            Block::Heading(_, s) => heading = plain(s),
            Block::Table { head, rows, .. } => {
                let mut r = vec![head.iter().map(|c| plain(c)).collect::<Vec<_>>()];
                r.extend(rows.iter().map(|row| row.iter().map(|c| plain(c)).collect()));
                out.push(Sheet { name: heading.clone(), rows: r, header: true });
            }
            _ => {}
        }
    }
    out
}

enum Cell {
    Text(String),
    Number(f64, Kind),
}
#[derive(Clone, Copy)]
enum Kind {
    Plain,
    Rupees,
    Percent,
}

/// `₹1,20,000.50`, `Rs. 500`, `1,234`, `12.5%` and plain numbers. Anything else stays text.
fn cell(s: &str) -> Cell {
    let t = s.trim();
    let (body, kind) = if let Some(r) = t
        .strip_prefix('₹')
        .or_else(|| t.strip_prefix("Rs."))
        .or_else(|| t.strip_prefix("Rs"))
        .or_else(|| t.strip_prefix("INR"))
    {
        (r.trim(), Kind::Rupees)
    } else if let Some(p) = t.strip_suffix('%') {
        (p.trim(), Kind::Percent)
    } else {
        (t, Kind::Plain)
    };
    let neg = body.starts_with('-') || (body.starts_with('(') && body.ends_with(')'));
    let digits = body.trim_start_matches('-').trim_matches(|c| c == '(' || c == ')').replace(',', "");
    let looks = !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit() || c == '.') && digits.matches('.').count() <= 1
        // Phone numbers and ids with leading zeros stay text.
        && !(digits.len() > 1 && digits.starts_with('0') && !digits.starts_with("0."))
        && digits.len() <= 15;
    match (looks, digits.parse::<f64>()) {
        (true, Ok(v)) => {
            let v = if neg { -v } else { v };
            Cell::Number(if matches!(kind, Kind::Percent) { v / 100.0 } else { v }, kind)
        }
        _ => Cell::Text(s.to_string()),
    }
}

fn sheet_name(n: &str, used: &mut Vec<String>) -> String {
    let mut base: String = n
        .chars()
        .filter(|c| !matches!(c, '[' | ']' | ':' | '*' | '?' | '/' | '\\'))
        .take(28)
        .collect::<String>()
        .trim()
        .trim_matches('\'')
        .to_string();
    if base.is_empty() {
        base = "Sheet".into();
    }
    let mut name = base.clone();
    let mut i = 2;
    while used.iter().any(|u| u.eq_ignore_ascii_case(&name)) {
        name = format!("{base} {i}");
        i += 1;
    }
    used.push(name.clone());
    name
}

pub fn render(sheets: &[Sheet]) -> Result<Vec<u8>> {
    if sheets.is_empty() {
        return Err(Error::invalid("There is no table to put in a spreadsheet.")
            .recovery("Give sheets with rows, or Markdown with at least one table."));
    }
    let mut wb = Workbook::new();
    let border = Color::RGB(0xE5E7EB);
    let head = Format::new()
        .set_bold()
        .set_font_color(Color::RGB(0x1E3A8A))
        .set_background_color(Color::RGB(0xEEF2FF))
        .set_border_bottom(FormatBorder::Medium)
        .set_border_bottom_color(Color::RGB(0xC7D2FE));
    let text =
        Format::new().set_text_wrap().set_border_bottom(FormatBorder::Thin).set_border_bottom_color(border);
    let num = Format::new()
        .set_num_format("#,##0.##")
        .set_border_bottom(FormatBorder::Thin)
        .set_border_bottom_color(border);
    // Indian digit grouping for rupees: 1,20,000.00
    let inr = Format::new()
        .set_num_format("[$₹-4009] #,##,##0.00")
        .set_border_bottom(FormatBorder::Thin)
        .set_border_bottom_color(border);
    let pct = Format::new()
        .set_num_format("0.0%")
        .set_border_bottom(FormatBorder::Thin)
        .set_border_bottom_color(border);
    let mut used = Vec::new();
    for s in sheets {
        let ws = wb.add_worksheet();
        ws.set_name(sheet_name(&s.name, &mut used)).map_err(Error::internal)?;
        let mut widths: Vec<usize> = Vec::new();
        for (r, row) in s.rows.iter().enumerate() {
            for (c, v) in row.iter().enumerate() {
                let (r16, c16) = (r as u32, c as u16);
                let w = v.chars().count().clamp(6, 60);
                if widths.len() <= c {
                    widths.resize(c + 1, 6);
                }
                widths[c] = widths[c].max(w);
                if s.header && r == 0 {
                    ws.write_string_with_format(r16, c16, v, &head).map_err(Error::internal)?;
                    continue;
                }
                match cell(v) {
                    Cell::Number(n, Kind::Plain) => ws.write_number_with_format(r16, c16, n, &num),
                    Cell::Number(n, Kind::Rupees) => ws.write_number_with_format(r16, c16, n, &inr),
                    Cell::Number(n, Kind::Percent) => ws.write_number_with_format(r16, c16, n, &pct),
                    Cell::Text(t) => ws.write_string_with_format(r16, c16, &t, &text),
                }
                .map_err(Error::internal)?;
            }
        }
        for (c, w) in widths.iter().enumerate() {
            ws.set_column_width(c as u16, (*w as f64) * 1.15 + 2.0).map_err(Error::internal)?;
        }
        if s.header && s.rows.len() > 1 {
            ws.set_freeze_panes(1, 0).map_err(Error::internal)?;
            let cols = s.rows.iter().map(Vec::len).max().unwrap_or(1).max(1) as u16;
            ws.autofilter(0, 0, (s.rows.len() - 1) as u32, cols - 1).map_err(Error::internal)?;
        }
    }
    wb.save_to_buffer().map_err(Error::internal)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn amounts_become_numbers() {
        assert!(matches!(cell("₹1,20,000.50"), Cell::Number(v, Kind::Rupees) if (v - 120000.5).abs() < 1e-9));
        assert!(matches!(cell("12.5%"), Cell::Number(v, Kind::Percent) if (v - 0.125).abs() < 1e-9));
        assert!(matches!(cell("09876543210"), Cell::Text(_)));
        assert!(matches!(cell("Design"), Cell::Text(_)));
        assert!(matches!(cell("(500)"), Cell::Number(v, _) if v == -500.0));
    }
}
