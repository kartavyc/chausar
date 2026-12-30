//! A record action is a button: pressing it runs an operation as whoever presses it. So an agent
//! adding or changing one asks the owner, with what it runs in words; some operations may never be
//! a button; and pressing one that does more than change its own record says so first.

use crate::objects::{self, Object};
use crate::types::{self, ActionDef, TypeDef, TypeSave};
use chausar_kernel::{Actor, Code, Ctx, Effect, Error, Facts, Result};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// Operations no button may run, by name or `area.` prefix: they change who may do what, or run
/// another operation chosen by name. Anything with the admin effect is refused as well.
const NEVER: &[&str] = &[
    "permissions.",
    "approvals.",
    "agents.",
    "devices.",
    "routines.",
    "secrets.",
    "vault.",
    "workspace.",
    "members.",
    "tools.call",
    "objects.act",
    "objects.type_save",
];

// Record buttons cannot stand in for a direct review of page grants or table settings.
const DIRECT_REVIEW: &[&str] = &[
    "objects.preview_table_archive",
    "objects.set_table_archive",
    "dashboards.page_fields",
    "dashboards.set_page_field",
    "dashboards.shared_fields",
    "dashboards.submit_page_field",
];

/// Operations that change only the record they are pressed on, when their `id` is that record.
const PLAIN: &[&str] = &["objects.update", "objects.move", "objects.archive", "objects.restore"];

pub fn never(op: &str, effect: Effect) -> bool {
    effect == Effect::Admin
        || DIRECT_REVIEW.contains(&op)
        || NEVER.iter().any(|p| if p.ends_with('.') { op.starts_with(p) } else { op == *p })
}

/// Actions that are new or differ in any way (title included) from what the type had.
pub fn changed<'a>(old: Option<&TypeDef>, new: &'a [ActionDef]) -> Vec<&'a ActionDef> {
    new.iter().filter(|a| !old.is_some_and(|t| t.actions.iter().any(|b| b == *a))).collect()
}

fn existing(c: &Ctx, name: &str) -> Option<TypeDef> {
    let ws = c.workspace().ok()?.to_string();
    c.read(|db| types::get(db, &ws, name)).ok()
}

/// What pressing it will do, in words: the operation's own summary, else its title.
async fn words(c: &Ctx, op: &str, input: &Value) -> Result<(Effect, String)> {
    let (spec, f) = c.facts(op, input).await?;
    Ok((spec.effect, f.summary.unwrap_or(spec.title)))
}

/// Refuse buttons that may never be, before anyone is asked about them.
pub async fn check(c: &Ctx, i: &TypeSave) -> Result<()> {
    let old = existing(c, &i.name);
    types::schema_agent(&c.actor, i, old.as_ref())?;
    for a in changed(old.as_ref(), &i.actions) {
        let spec = c.tool(&a.op).await.map_err(|_| {
            Error::invalid(format!("\"{}\" runs {}, which is not an operation here.", a.title, a.op))
        })?;
        if never(&a.op, spec.effect) {
            return Err(Error::new(
                Code::Denied,
                format!(
                    "\"{}\" cannot be a button: {} changes what people or agents may do, so it is only done on its own screen.",
                    a.title, a.op
                ),
            ));
        }
        // What it would send must fit the operation; the refusal says which field does not.
        words(c, &a.op, &a.input).await?;
    }
    Ok(())
}

/// Facts for `objects.type_save`: adding or changing a button is an admin change, so agents ask
/// the owner at every level, and the question says what each button will run.
pub async fn type_save_facts(c: Ctx, v: Value) -> Facts {
    let mut f = crate::says::of("objects.type_save")(c.clone(), v.clone()).await;
    let Ok(i) = serde_json::from_value::<TypeSave>(v) else { return f };
    let old = existing(&c, &i.name);
    let new = changed(old.as_ref(), &i.actions);
    let guards = guards_changed(old.as_ref(), &i);
    if !guards.is_empty() {
        f.summary = Some(format!("Change who may write {} on {}", guards.join(", "), i.plural));
        f.effect = Some(Effect::Admin);
    }
    if new.is_empty() {
        return f;
    }
    let mut said = vec![];
    for a in new {
        let w = words(&c, &a.op, &a.input).await.map(|(_, w)| w).unwrap_or_else(|_| a.op.clone());
        said.push(format!("\"{}\" will {}", a.title, lower_first(&w)));
    }
    f.summary = Some(format!(
        "Add buttons to {}: {}. Whoever presses one does it as themselves.",
        i.plural,
        said.join("; ")
    ));
    f.effect = Some(Effect::Admin);
    f
}

/// Removing a protected field disables its guard just as changing the
/// permission does. Omitted built-ins are restored by types::save.
fn guards_changed(old: Option<&TypeDef>, i: &TypeSave) -> Vec<String> {
    let mut changes = Vec::new();
    for n in &i.fields {
        let o = old.and_then(|t| t.fields.iter().find(|o| o.key == n.key));
        let guard = o.map_or((None, false), |o| (o.written_by.as_ref(), o.required_unless_owner));
        if guard != (n.written_by.as_ref(), n.required_unless_owner)
            || o.is_some_and(|o| {
                ((o.written_by.is_some() || o.required_unless_owner) && n.removed != o.removed)
                    || (o.written_by.is_some()
                        && (n.default != o.default || n.kind != o.kind || n.required != o.required))
            })
        {
            changes.push(format!("\"{}\"", n.title));
        }
    }
    if let Some(old) = old {
        let base = types::builtin(&old.name);
        for o in old.live_fields() {
            if (o.written_by.is_some() || o.required_unless_owner)
                && !i.fields.iter().any(|n| n.key == o.key)
                && base.as_ref().and_then(|b| b.field(&o.key)).is_none_or(|b| {
                    b.written_by != o.written_by || b.required_unless_owner != o.required_unless_owner
                })
            {
                changes.push(format!("\"{}\"", o.title));
            }
        }
        if let Some(module) = &old.managed_by
            && base.as_ref().and_then(|b| b.managed_by.as_ref()).is_none()
            && i.managed_by.as_ref() != Some(module)
        {
            changes.push(format!("\"{}\"", old.title));
        }
    }
    changes
}

fn lower_first(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_lowercase().chain(c).collect()).unwrap_or_default()
}

/// One press, worked out: the record, the action and the input it will run with.
pub struct Press {
    pub object: Object,
    pub action: ActionDef,
    pub input: Value,
}
impl Press {
    pub fn plain(&self) -> bool {
        PLAIN.contains(&self.action.op.as_str())
            && self.input.get("id").and_then(Value::as_str) == Some(&self.object.id)
    }
    /// Fixes the operation and its input: a confirmed press runs exactly what was shown.
    pub fn seen(&self) -> String {
        let h = Sha256::digest(format!("{}\n{}", self.action.op, self.input).as_bytes());
        hex::encode(&h[..8])
    }
}

pub fn press(
    c: &Ctx,
    id: &str,
    action: &str,
    extra: Option<serde_json::Map<String, Value>>,
) -> Result<Press> {
    let ws = c.workspace()?.to_string();
    let now = c.k.now();
    let (object, t) = c.read(|db| {
        objects::read_record(db, &ws, id, c.bound(), |db| {
            let o = objects::get(db, &ws, id, false, false, now)?;
            let t = types::get(db, &ws, &o.type_)?;
            Ok((o, t))
        })
    })?;
    let a = t
        .actions
        .iter()
        .find(|a| a.name == action)
        .ok_or_else(|| Error::invalid(format!("{} have no action called \"{}\".", t.plural, action)))?
        .clone();
    // A saved or imported button cannot stand in for a direct review.
    if DIRECT_REVIEW.contains(&a.op.as_str()) {
        return Err(chausar_kernel::people::nothing_here());
    }
    if !a.states.is_empty() && !object.state.as_ref().is_some_and(|s| a.states.contains(s)) {
        return Err(Error::new(
            Code::NotAllowedNow,
            format!("\"{}\" is not possible in this state.", a.title),
        ));
    }
    let mut input = fill(&a.input, &object);
    if let (Value::Object(m), Some(extra)) = (&mut input, extra) {
        m.extend(extra);
    }
    Ok(Press { object, action: a, input })
}

/// Facts for `objects.act`: what the press will really do.
pub async fn act_facts(c: Ctx, v: Value) -> Facts {
    let id = v.get("id").and_then(Value::as_str).unwrap_or_default();
    let action = v.get("action").and_then(Value::as_str).unwrap_or_default();
    let extra = v.get("input").and_then(Value::as_object).cloned();
    let Ok(p) = press(&c, id, action, extra) else {
        return Facts {
            object_id: Some(id.into()),
            summary: Some(format!("Press \"{action}\"")),
            ..Default::default()
        };
    };
    let summary = match words(&c, &p.action.op, &p.input).await {
        Ok((_, w)) if !p.plain() => format!("\"{}\" on {}: {}", p.action.title, p.object.title, w),
        _ => format!("\"{}\" on {}", p.action.title, p.object.title),
    };
    // The exact operation and input: after a yes, it runs only if the action still does this.
    Facts {
        content: Some(p.seen()),
        object_id: Some(p.object.id),
        summary: Some(summary),
        ..Default::default()
    }
}

/// A press that does more than change its own record runs only once the person pressing has been
/// shown what it does: the first press answers with the words and a `seen` mark to send back.
pub async fn confirm(c: &Ctx, p: &Press, seen: Option<&str>) -> Result<()> {
    if p.plain() || matches!(c.actor, Actor::System { .. }) {
        return Ok(());
    }
    let mark = p.seen();
    if seen == Some(mark.as_str()) {
        return Ok(());
    }
    let (effect, w) = words(c, &p.action.op, &p.input).await?;
    Err(Error::new(
        Code::NotAllowedNow,
        format!("\"{}\" will {}. Press it again to go ahead.", p.action.title, lower_first(&w)),
    )
    .data(json!({"seen": mark, "op": p.action.op, "effect": effect, "summary": w})))
}

/// Fill `{{id}}` and `{{fields.key}}` in an action's input from the object.
fn fill(v: &Value, o: &Object) -> Value {
    match v {
        Value::String(s) if s.starts_with("{{") && s.ends_with("}}") => {
            let k = s.trim_matches(|c| c == '{' || c == '}').trim();
            if k == "id" {
                json!(o.id)
            } else if let Some(f) = k.strip_prefix("fields.") {
                o.fields.get(f).cloned().unwrap_or(Value::Null)
            } else {
                v.clone()
            }
        }
        Value::Array(a) => Value::Array(a.iter().map(|x| fill(x, o)).collect()),
        Value::Object(m) => Value::Object(m.iter().map(|(k, x)| (k.clone(), fill(x, o))).collect()),
        _ => v.clone(),
    }
}
