//! Who may write a field: `written_by` keeps a module's totals its own, and
//! `required_unless_owner` lets only the owner leave out evidence on their own word.

use crate::objects::Fields;
use crate::types::TypeDef;
use chausar_kernel::{Actor, Code, Error, Result};
use serde_json::Value;

fn empty(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => true,
        Some(Value::String(s)) => s.trim().is_empty(),
        Some(Value::Array(a)) => a.is_empty(),
        _ => false,
    }
}

/// Check the fields a caller sends. `whole` is true for a new record, whose missing fields count
/// as empty; for a change only the fields sent are looked at.
pub fn check(actor: &Actor, t: &TypeDef, fields: &Fields, whole: bool) -> Result<()> {
    let who = actor.to_string();
    for f in t.fields.iter().filter(|f| !f.removed) {
        let sent = fields.get(&f.key);
        if let Some(w) = &f.written_by
            // A null on update clears the saved value. On create it simply omits it.
            && sent.is_some_and(|v| !whole || !v.is_null())
            && who != *w
        {
            return Err(Error::new(
                Code::Denied,
                format!(
                    "\"{}\" is kept by Chausar ({w}); change the records it is worked out from instead.",
                    f.title
                ),
            ));
        }
        if f.required_unless_owner
            && !matches!(actor, Actor::Owner)
            && (whole || fields.contains_key(&f.key))
            && empty(sent)
        {
            return Err(Error::invalid(format!(
                "\"{}\" is needed. Only the owner can record it without one.",
                f.title
            )));
        }
    }
    Ok(())
}
