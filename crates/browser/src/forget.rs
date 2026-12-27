//! Forgetting a person in the browser: addresses, titles, recorded steps, notes and downloads that
//! name them are cleared. Pictures and downloaded files are the owner's files and are listed instead.

use chausar_kernel::forget::scrub_table;
use chausar_kernel::{Forget, Kept, Result, Tx};

pub fn forget(tx: &Tx, f: &Forget) -> Result<Vec<Kept>> {
    let mut values = f.values();
    // Addresses spell names as slugs: /people/asha-rao, ?q=asha+rao, asha_rao, asha%20rao.
    for name in &f.names {
        let words: Vec<&str> = name.split_whitespace().collect();
        if words.len() > 1 {
            for sep in ["-", "_", "+", "%20", "."] {
                values.push(words.join(sep));
            }
        }
    }
    if values.is_empty() {
        return Ok(vec![]);
    }
    let ws = Some(f.workspace_id.as_str());
    // Notes and downloads that name them, before their text is cleared: their files stay the owner's.
    let mut kept = Vec::new();
    for (table, col, what) in [
        ("browser_annotations", "image_file", "A picture saved with a browser note"),
        ("browser_downloads", "file_id", "A file downloaded in the browser"),
    ] {
        let text = if table == "browser_annotations" {
            "t.note || ' ' || t.url || ' ' || coalesce(t.element, '')"
        } else {
            "t.url || ' ' || t.name"
        };
        let found: Vec<String> = {
            let mut q = tx.prepare(&format!(
                "SELECT coalesce(f.path, t.{col}) FROM {table} t LEFT JOIN files f ON f.id = t.{col}
                 WHERE t.workspace_id = ?1 AND t.{col} IS NOT NULL AND instr(lower({text}), lower(?2)) > 0"
            ))?;
            let mut all = Vec::new();
            for v in &values {
                let rows = q.query_map(rusqlite::params![f.workspace_id, v], |r| r.get::<_, String>(0))?;
                all.extend(rows.collect::<rusqlite::Result<Vec<_>>>()?);
            }
            all.sort();
            all.dedup();
            all
        };
        kept.extend(found.into_iter().map(|path| Kept {
            what: format!("{what}: {path}"),
            why: "It is in your files and may show them. Chausar does not change your files; delete it in Files if you want it gone.".into(),
        }));
    }
    let mut hit = 0;
    hit += scrub_table(tx, "browser_tabs", "id", &["url", "title", "reason"], ws, &values)?;
    hit += scrub_table(tx, "browser_history", "id", &["url", "title"], ws, &values)?;
    hit += scrub_table(tx, "browser_steps", "id", &["action", "url"], ws, &values)?;
    hit += scrub_table(tx, "browser_annotations", "id", &["note", "url", "element"], ws, &values)?;
    hit += scrub_table(tx, "browser_downloads", "id", &["url", "name", "path"], ws, &values)?;
    if hit > 0 {
        kept.push(Kept {
            what: "The browser's own history, cookies and saved pages".into(),
            why: "Chrome keeps these inside its profiles, where Chausar cannot safely change them. Pages about them may be among them.".into(),
        });
    }
    Ok(kept)
}
