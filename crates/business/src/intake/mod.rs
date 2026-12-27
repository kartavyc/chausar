//! A file that a client sends, as it is, becomes records: a layout a person confirmed once is
//! applied in code to every row, and the file comes in whole or not at all. See
//! `docs/design/client-files.md`.

pub mod apply;
pub mod ops;
pub mod spec;
pub mod store;
pub mod table;
pub mod values;

/// Words that start a row of totals or balances rather than a row of the table (the files module
/// uses the same list to find where a table ends).
pub fn totals_word(first: &str) -> bool {
    let f = first.trim().to_lowercase();
    ["total", "grand total", "sub total", "subtotal", "closing balance", "opening balance", "balance carried"]
        .iter()
        .any(|w| f == *w || f.starts_with(&format!("{w} ")) || f.starts_with(&format!("{w}:")))
}
