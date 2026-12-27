//! Text tables: the encoding a file was saved in, the sign between its cells, and its rows.
//!
//! Nothing here guesses where a guess could change a figure. An encoding is known from its byte
//! order mark or by being valid UTF-8; otherwise the file is read as Windows-1252, the one other
//! encoding spreadsheet programs save CSV in on the computers our clients use, and refused when it
//! holds a byte that Windows-1252 does not have.

use super::table::{Cell, Limits};
use chausar_kernel::{Error, Result};

/// The text of a file and the name of the encoding it was in.
pub fn decode(b: &[u8]) -> Result<(String, &'static str)> {
    let utf16 = |b: &[u8], le: bool| -> Result<String> {
        if b.len() % 2 == 1 {
            return Err(Error::invalid(
                "The file looks like UTF-16 text but ends half way through a letter.",
            )
            .recovery("Save it again from the program it came from, as CSV UTF-8."));
        }
        let units: Vec<u16> = b
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| if le { u16::from_le_bytes(*p) } else { u16::from_be_bytes(*p) })
            .collect();
        String::from_utf16(&units).map_err(|_| {
            Error::invalid("The file looks like UTF-16 text but has letters that cannot be read.")
                .recovery("Save it again from the program it came from, as CSV UTF-8.")
        })
    };
    let (text, enc) = if let Some(rest) = b.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        (utf8(rest)?, "utf-8 with byte order mark")
    } else if let Some(rest) = b.strip_prefix(&[0xFF, 0xFE]) {
        (utf16(rest, true)?, "utf-16le")
    } else if let Some(rest) = b.strip_prefix(&[0xFE, 0xFF]) {
        (utf16(rest, false)?, "utf-16be")
    } else if let Some(le) = utf16_without_mark(b) {
        (utf16(b, le)?, if le { "utf-16le" } else { "utf-16be" })
    } else if let Ok(s) = std::str::from_utf8(b) {
        (s.to_string(), "utf-8")
    } else {
        (windows_1252(b)?, "windows-1252")
    };
    if text.contains('\0') {
        return Err(Error::invalid("This file is not a table of text.")
            .recovery("Send the spreadsheet itself, or save it as CSV."));
    }
    Ok((text, enc))
}

fn utf8(b: &[u8]) -> Result<String> {
    String::from_utf8(b.to_vec()).map_err(|_| {
        Error::invalid("The file says it is UTF-8 but has letters that cannot be read.")
            .recovery("Save it again from the program it came from, as CSV UTF-8.")
    })
}

/// Plain Latin text saved as UTF-16 without a mark has a zero in every other byte.
fn utf16_without_mark(b: &[u8]) -> Option<bool> {
    let head = &b[..b.len().min(2000) & !1];
    if head.len() < 4 {
        return None;
    }
    let pairs = head.len() / 2;
    let odd = head.iter().skip(1).step_by(2).filter(|x| **x == 0).count();
    let even = head.iter().step_by(2).filter(|x| **x == 0).count();
    if odd * 10 >= pairs * 7 && even == 0 {
        Some(true)
    } else if even * 10 >= pairs * 7 && odd == 0 {
        Some(false)
    } else {
        None
    }
}

/// Windows-1252: Latin-1 with letters in 0x80..0x9F. Five of those bytes mean nothing.
fn windows_1252(b: &[u8]) -> Result<String> {
    const HIGH: [char; 32] = [
        '€', '\0', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\0', 'Ž', '\0', '\0', '‘', '’',
        '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\0', 'ž', 'Ÿ',
    ];
    b.iter()
        .map(|&x| match x {
            0x80..=0x9F => Some(HIGH[(x - 0x80) as usize]).filter(|c| *c != '\0'),
            _ => Some(x as char),
        })
        .collect::<Option<String>>()
        .ok_or_else(|| {
            Error::invalid("The file is saved in an encoding that cannot be told for certain.")
                .recovery("Save it again from the program it came from, as CSV UTF-8.")
        })
}

/// The sign between cells: the one that splits the first lines into the same number of cells most
/// often. A file of one column has none to find and is read as commas.
pub fn delimiter(text: &str) -> char {
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).take(30).collect();
    let mut best = (',', 0usize, 0usize);
    for d in ['\t', ';', ',', '|'] {
        let counts: Vec<usize> = lines.iter().map(|l| fields_in(l, d)).collect();
        let mut seen: std::collections::BTreeMap<usize, usize> = Default::default();
        for c in counts.iter().filter(|c| **c > 1) {
            *seen.entry(*c).or_default() += 1;
        }
        if let Some((width, n)) = seen.into_iter().max_by_key(|(w, n)| (*n, *w))
            && (n, width) > (best.1, best.2)
        {
            best = (d, n, width);
        }
    }
    best.0
}

fn fields_in(line: &str, d: char) -> usize {
    let mut quoted = false;
    1 + line
        .chars()
        .filter(|c| {
            if *c == '"' {
                quoted = !quoted;
            }
            *c == d && !quoted
        })
        .count()
}

/// Rows of cells, with quotes as spreadsheet programs write them. Bounded by `lim`; a limit that is
/// reached is an error that names it.
pub fn rows(text: &str, d: char, lim: &Limits) -> Result<Vec<Vec<Cell>>> {
    let mut out: Vec<Vec<Cell>> = Vec::new();
    let mut row: Vec<Cell> = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    let push = |row: &mut Vec<Cell>, cell: &mut String, line: usize| -> Result<()> {
        if row.len() >= lim.raw_cols {
            return Err(lim.too_wide(line));
        }
        row.push(Cell::text(std::mem::take(cell)));
        Ok(())
    };
    while let Some(c) = chars.next() {
        let line = out.len() + 1;
        if cell.len() > lim.cell_chars * 4 {
            return Err(lim.too_long(line, row.len() + 1));
        }
        match (quoted, c) {
            (true, '"') if chars.peek() == Some(&'"') => {
                chars.next();
                cell.push('"');
            }
            (true, '"') => quoted = false,
            (true, c) => cell.push(c),
            (false, '"') if cell.trim().is_empty() => {
                cell.clear();
                quoted = true;
            }
            (false, '\r') => {}
            (false, '\n') => {
                push(&mut row, &mut cell, line)?;
                out.push(std::mem::take(&mut row));
                if out.len() > lim.lines {
                    return Err(lim.too_many_lines());
                }
            }
            (false, c) if c == d => push(&mut row, &mut cell, line)?,
            (false, c) => cell.push(c),
        }
    }
    if quoted {
        return Err(Error::invalid(format!(
            "Row {} of the file opens a quote that is never closed.",
            out.len() + 1
        ))
        .recovery("Save the file again from the program it came from; a cell was cut off."));
    }
    if !cell.is_empty() || !row.is_empty() {
        push(&mut row, &mut cell, out.len() + 1)?;
        out.push(row);
    }
    Ok(out)
}
