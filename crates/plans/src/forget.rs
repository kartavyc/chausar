//! Taking one person (a customer, somebody written to) out of what is kept here. The person Chausar
//! works for clears what is known about them with `profile.clear`.

use chausar_kernel::forget::{Who, scrub_table_with};
use chausar_kernel::{Forget, Kept, Result, Tx};

/// Every table that keeps words, its key and the columns with words in them.
const TEXTS: &[(&str, &str, &[&str])] = &[
    ("profile_facts", "id", &["text", "value", "origin"]),
    ("plan_options", "id", &["title"]),
    ("plan_option_versions", "rowid", &["body", "why"]),
    ("plan_option_words", "id", &["text"]),
    ("plans", "id", &["title"]),
    ("plan_versions", "rowid", &["body", "why"]),
    ("plan_changes", "id", &["body", "why"]),
    ("plan_progress", "id", &["goal", "note"]),
    ("plan_activations", "id", &["steps", "problem", "still_there"]),
    ("plan_made", "rowid", &["title"]),
];

pub fn forget(tx: &Tx, f: &Forget) -> Result<Vec<Kept>> {
    let who = Who::new(f)?;
    for (table, key, cols) in TEXTS {
        scrub_table_with(tx, table, key, cols, Some(&f.workspace_id), &who)?;
    }
    Ok(vec![])
}
