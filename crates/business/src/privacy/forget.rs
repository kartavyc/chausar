//! The business module's part of forgetting a person.

pub(crate) mod drafts;

use super::{about, retention};
use crate::objects::{self, Object};
use crate::types::MANAGED;
use chausar_kernel::forget::{Copy, Known, Read, Who, scrub_table_where, scrub_table_with};
use chausar_kernel::{Forget, Kept, Result, Tx};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

/// What business knows about the same person, through firm links only: their own records (the
/// same id, the exact same email or phone, a customer's contact person), and copies other modules
/// published that point at those records or are about one of their addresses.
pub fn also_known(c: &Connection, f: &Forget) -> Result<Known> {
    let ws = f.workspace_id.as_str();
    let ids = serde_json::to_string(&f.ids())?;
    let keys = f.keys();
    let emails: Vec<String> = keys.iter().filter(|k| k.contains('@')).cloned().collect();
    let phones: Vec<String> = keys.iter().filter(|k| k.starts_with('+')).cloned().collect();
    let mut q = c.prepare(&format!(
        "SELECT {} FROM objects WHERE workspace_id=?1 AND type IN ('person','customer','lead') AND (
           id IN (SELECT value FROM json_each(?2))
           OR lower(json_extract(fields,'$.email')) IN (SELECT value FROM json_each(?3))
           OR json_extract(fields,'$.phone') IN (SELECT value FROM json_each(?4))
           OR json_extract(fields,'$.person') IN (SELECT value FROM json_each(?2))
           OR id IN (SELECT json_extract(o.fields,'$.person') FROM objects o WHERE o.id IN (SELECT value FROM json_each(?2))))",
        objects::COLS
    ))?;
    let own: Vec<Object> = q
        .query_map(
            params![ws, ids, serde_json::to_string(&emails)?, serde_json::to_string(&phones)?],
            objects::row,
        )?
        .collect::<rusqlite::Result<_>>()?;
    let mut k = Known::default();
    for o in &own {
        k.record_ids.push(o.id.clone());
        for f in ["email", "phone"] {
            if let Some(a) = o.fields.get(f).and_then(Value::as_str) {
                k.addresses.push(a.to_string());
            }
        }
        k.names.push(o.title.clone());
        if let Some(n) = o.fields.get("name").and_then(Value::as_str) {
            k.names.push(n.to_string());
        }
    }
    let all_ids: Vec<&str> = f.ids().into_iter().chain(own.iter().map(|o| o.id.as_str())).collect();
    let mut q = c.prepare(
        "SELECT DISTINCT o.type, o.project_key FROM objects o, json_tree(o.fields) j
         WHERE o.workspace_id=?1 AND o.project_key IS NOT NULL AND j.type='text'
         AND (j.value IN (SELECT value FROM json_each(?2)) OR (j.key='subject' AND j.value IN (SELECT value FROM json_each(?3))))",
    )?;
    k.copies = q
        .query_map(params![ws, serde_json::to_string(&all_ids)?, serde_json::to_string(&keys)?], |r| {
            Ok(Copy { type_: r.get(0)?, key: r.get(1)? })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(k)
}

/// id, type, state, title, fields, lineage.
type Row = (String, String, Option<String>, String, Option<String>, Option<String>);

fn is_final(o: &Object) -> bool {
    matches!(o.type_.as_str(), "invoice" | "credit_note" | "payment" | "refund")
        && !matches!(o.state.as_deref(), Some("draft") | Some("discarded"))
}

fn billed_customer(o: &Object) -> Option<&str> {
    if !is_final(o) {
        return None;
    }
    o.fields.get("customer").and_then(Value::as_str)
}

pub(crate) fn copy_id(c: &impl Read, ws: &str, ty: &str, key: &str) -> Result<Option<String>> {
    Ok(c.prepare_read("SELECT id FROM objects WHERE workspace_id=? AND type=? AND project_key=?")?
        .query_row(params![ws, ty, key], |r| r.get(0))
        .optional()?)
}

fn country(c: &Connection, ws: &str) -> Result<Option<String>> {
    let w = chausar_kernel::base::workspace(c, ws)?;
    Ok(chausar_kernel::address::country(w.settings.get("country").and_then(Value::as_str), &w.timezone)
        .map(str::to_string))
}

/// What issued money documents keep about them, and the law that says so.
fn money_kept(c: &Connection, ws: &str, n: usize) -> Result<Kept> {
    Ok(retention::kept(country(c, ws)?.as_deref(), n))
}

/// What forgetting `f` will keep in the business's records, found as `forget` finds it, for the
/// owner to read before they confirm.
pub fn stays(c: &Connection, f: &Forget) -> Result<Vec<Kept>> {
    let ws = f.workspace_id.as_str();
    let ids: Vec<String> = f.ids().into_iter().map(str::to_string).collect();
    let related = about(c, ws, &ids)?;
    let n = related
        .iter()
        .filter_map(billed_customer)
        .filter(|id| ids.iter().any(|own| own.as_str() == *id) && objects::load(c, ws, id).is_ok())
        .count();
    Ok(if n > 0 { vec![money_kept(c, ws, n)?] } else { vec![] })
}

/// The business module's part of forgetting: records, versions, history, search, relations,
/// insights, briefings and bank lines. Issued money documents stay, pointing at a record cut down
/// to what the law needs on them.
pub fn forget(tx: &Tx, f: &Forget) -> Result<Vec<Kept>> {
    let ws = f.workspace_id.as_str();
    let ids: Vec<String> = f.ids().into_iter().map(str::to_string).collect();
    // Record ids stay out of the matchers: relation fields are handled by `unpoint`, and the kept
    // record's id must survive in the invoices that point at it.
    let no_ids = Forget { record_id: String::new(), other_ids: vec![], copies: vec![], ..f.clone() };
    let who = Who::new(&no_ids)?;
    // Preserve names on issued billing documents. Payment paper has its own payer snapshot,
    // so the ledger title, reference and history need no separate copy of the name.
    let reach = Who::new(&Forget { names: vec![], ..no_ids.clone() })?;
    let drafts = drafts::plan(tx, f)?;
    let mut kept = Vec::new();
    let mut gone: Vec<String> = Vec::new();
    // Copies other modules published about them go first, with their links, history and search.
    for c in &f.copies {
        if let Some(id) = copy_id(&**tx, ws, &c.type_, &c.key)? {
            erase(tx, &id)?;
            gone.push(id);
        }
    }
    let related = about(&**tx, ws, &ids)?;
    for o in &related {
        let only_theirs = matches!(
            o.type_.as_str(),
            "note" | "appointment" | "commitment" | "evidence" | "consent" | "lead" | "person"
        ) || (MANAGED.contains(&o.type_.as_str())
            && !is_final(o)
            && matches!(o.state.as_deref(), Some("draft") | Some("discarded")));
        if only_theirs {
            erase(tx, &o.id)?;
            gone.push(o.id.clone());
        }
    }
    let mut stubs = Vec::new();
    let mut issued = 0;
    for id in &ids {
        let Ok(o) = objects::load(tx, ws, id) else { continue };
        // An issued document needs its own billing record. Other records of the same person,
        // including the service desk file, can go even when an invoice was issued.
        let needed: Vec<&str> = related
            .iter()
            .filter(|doc| billed_customer(doc) == Some(id.as_str()))
            .map(|doc| doc.id.as_str())
            .collect();
        if needed.is_empty() {
            erase(tx, id)?;
            gone.push(id.clone());
            continue;
        }
        // What issued invoices must show: who they were for, their tax registration and state.
        let mut fields = serde_json::Map::new();
        for k in ["name", "tax_id", "region"] {
            if let Some(v) = o.fields.get(k).filter(|v| !v.is_null()) {
                fields.insert(k.into(), v.clone());
            }
        }
        tx.execute(
            "UPDATE objects SET fields=?1, lineage='{}', origin=NULL, archived_at=coalesce(archived_at, ?2), version=version+1, updated_at=?2 WHERE id=?3",
            params![Value::Object(fields).to_string(), tx.now, id],
        )?;
        tx.execute("DELETE FROM object_changes WHERE object_id=?", [id])?;
        tx.execute(
            "INSERT INTO object_changes(object_id,workspace_id,version,kind,changes,source,actor,at) VALUES(?,?,?,?,?,?,?,?)",
            params![id, ws, o.version + 1, "forgotten", "{}", "privacy.forget", tx.actor(), tx.now],
        )?;
        // Only the money documents still point at it, and it is no longer found by search.
        let money = serde_json::to_string(&needed)?;
        tx.execute(
            "DELETE FROM object_links WHERE workspace_id=?3 AND (from_id=?1 OR to_id=?1)
             AND NOT (from_id IN (SELECT value FROM json_each(?2)) OR to_id IN (SELECT value FROM json_each(?2)))",
            params![id, money, ws],
        )?;
        objects::unindex(tx, id)?;
        stubs.push(id.clone());
        issued += needed.len();
    }
    if !stubs.is_empty() {
        kept.push(money_kept(tx, ws, issued)?);
        // An unrelated Desk file can still have an old, unreviewed billing link. Its editable
        // relation must go along with the link row, even though Money still needs the buyer id.
        tx.execute(
            "UPDATE objects SET fields=json_remove(fields,'$.customer') WHERE workspace_id=?1
             AND type='js_client' AND fields ->> '$.customer' IN (SELECT value FROM json_each(?2))",
            params![ws, serde_json::to_string(&stubs)?],
        )?;
    }
    // Other records lose their pointers to what was deleted.
    let all_gone = serde_json::to_string(&gone)?;
    tx.execute(
        "DELETE FROM object_links WHERE workspace_id=?1 AND (from_id IN (SELECT value FROM json_each(?2)) OR to_id IN (SELECT value FROM json_each(?2)))",
        params![ws, all_gone],
    )?;
    let mut touched: Vec<String> = Vec::new();
    {
        let mut q = tx.prepare(
            "SELECT DISTINCT o.id FROM objects o, json_tree(o.fields) j
             WHERE o.workspace_id=?1 AND j.type='text' AND j.value IN (SELECT value FROM json_each(?2))",
        )?;
        touched.extend(
            q.query_map(params![ws, all_gone], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?,
        );
    }
    for id in &touched {
        let mut o = objects::load(tx, ws, id)?;
        for v in o.fields.values_mut() {
            unpoint(v, &gone);
        }
        tx.execute(
            "UPDATE objects SET fields=? WHERE id=?",
            params![Value::Object(o.fields.clone()).to_string(), id],
        )?;
    }
    // Their values leave every other record, its history and the search index. Records linked to
    // them also lose a first name alone, outside final money documents.
    let linked: Vec<String> = related.iter().map(|o| o.id.clone()).chain(touched).collect();
    let rows: Vec<Row> = {
        let mut q = tx.prepare(
            "SELECT id, type, state, title, fields, lineage FROM objects WHERE workspace_id=?1 AND id NOT IN (SELECT value FROM json_each(?2))",
        )?;
        q.query_map(params![ws, serde_json::to_string(&stubs)?], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
        })?
        .collect::<rusqlite::Result<_>>()?
    };
    for (id, ty, state, title, fields, lineage) in rows {
        let final_doc = matches!(ty.as_str(), "invoice" | "credit_note" | "payment" | "refund")
            && !matches!(state.as_deref(), Some("draft") | Some("discarded"));
        let m = if final_doc && ty != "payment" { &reach } else { &who };
        let close = linked.contains(&id) && !final_doc;
        let clear = |t: &str| if close { m.text_linked(t) } else { m.text(t) };
        let mut hit = false;
        let title2 = clear(&title).inspect(|_| hit = true).unwrap_or(title);
        let mut fields: Value = serde_json::from_str(fields.as_deref().unwrap_or("{}")).unwrap_or(json!({}));
        let mut lineage: Value =
            serde_json::from_str(lineage.as_deref().unwrap_or("{}")).unwrap_or(json!({}));
        hit |= walk(&mut fields, &clear);
        hit |= walk(&mut lineage, &clear);
        if hit {
            tx.execute(
                "UPDATE objects SET title=?1, fields=?2, lineage=?3 WHERE id=?4",
                params![title2, fields.to_string(), lineage.to_string(), id],
            )?;
            objects::reindex(tx, ws, &id)?;
        }
    }
    let finals = "object_id IN (SELECT id FROM objects WHERE type IN ('invoice','credit_note','refund') AND coalesce(state,'') NOT IN ('draft','discarded'))";
    scrub_table_where(tx, "object_changes", "id", &["changes", "source"], Some(ws), &reach, finals)?;
    scrub_table_where(
        tx,
        "object_changes",
        "id",
        &["changes", "source"],
        Some(ws),
        &who,
        &format!("NOT {finals}"),
    )?;
    tx.execute(
        "DELETE FROM insights WHERE workspace_id=?1 AND EXISTS (SELECT 1 FROM json_each(evidence) e WHERE e.value IN (SELECT value FROM json_each(?2)))",
        params![ws, serde_json::to_string(&ids)?],
    )?;
    let insight = ["title", "body", "evidence", "suggestion", "reasoning", "result"];
    scrub_table_with(tx, "insights", "id", &insight, Some(ws), &who)?;
    tx.execute(
        "DELETE FROM insight_threads WHERE workspace_id=? AND about IN (SELECT value FROM json_each(?))",
        params![ws, serde_json::to_string(&ids)?],
    )?;
    scrub_table_with(tx, "insight_threads", "thread_id", &["title"], Some(ws), &who)?;
    scrub_table_with(tx, "briefing_notes", "rowid", &["summary"], Some(ws), &who)?;
    scrub_table_with(tx, "briefing_sends", "id", &["summary"], Some(ws), &who)?;
    scrub_table_with(tx, "watches", "id", &["subject", "query", "last_text", "last_note"], Some(ws), &who)?;
    scrub_table_with(tx, "bank_lines", "id", &["description", "reference"], Some(ws), &who)?;
    // Files read in for them go; their words leave other files' rows as they leave records.
    crate::intake::store::forget(tx, ws, &ids)?;
    scrub_table_with(tx, "objects_import_lines", "rowid", &["cells", "fields"], Some(ws), &who)?;
    // Rebuild the search index so deleted words do not linger in it.
    tx.execute("INSERT INTO objects_fts(objects_fts) VALUES('optimize')", [])?;
    kept.extend(chausar_files::forget::drafts::erase(tx, ws, drafts)?);
    Ok(kept)
}

/// Clear every string and key in a JSON value with `clear`. True when something changed.
fn walk(v: &mut Value, clear: &dyn Fn(&str) -> Option<String>) -> bool {
    match v {
        Value::String(s) => match clear(s) {
            Some(n) => {
                *s = n;
                true
            }
            None => false,
        },
        Value::Array(a) => a.iter_mut().fold(false, |hit, x| walk(x, clear) | hit),
        Value::Object(o) => {
            let named: Vec<(String, String)> =
                o.keys().filter_map(|k| clear(k).map(|n| (k.clone(), n))).collect();
            for (k, n) in &named {
                if let Some(x) = o.remove(k) {
                    o.insert(n.clone(), x);
                }
            }
            o.values_mut().fold(!named.is_empty(), |hit, x| walk(x, clear) | hit)
        }
        _ => false,
    }
}

/// Remove ids from a relation value: a single id becomes null, a list loses them.
fn unpoint(v: &mut Value, ids: &[String]) {
    match v {
        Value::String(s) if ids.contains(s) => *v = Value::Null,
        Value::Array(a) => a.retain(|x| !x.as_str().is_some_and(|s| ids.iter().any(|i| i == s))),
        Value::Object(m) => m.values_mut().for_each(|x| unpoint(x, ids)),
        _ => {}
    }
}

/// Delete one record completely: its links, history, search entry and the row.
pub fn erase(tx: &Tx, id: &str) -> Result<()> {
    objects::unindex(tx, id)?;
    tx.execute("DELETE FROM object_links WHERE from_id=?1 OR to_id=?1", [id])?;
    tx.execute("DELETE FROM object_changes WHERE object_id=?", [id])?;
    tx.execute("DELETE FROM objects WHERE id=?", [id])?;
    Ok(())
}
