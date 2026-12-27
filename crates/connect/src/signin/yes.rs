//! What the owner reads before an agent starts connecting an account (docs/design/what-a-yes-covers.md):
//! the service by name, what it lets Chausar and its agents do, what it is granted, what it costs,
//! where its key or sign-in goes (an address other than the service's own first), every value
//! filled in with secrets never repeated, whose account it becomes, and what happens next.

use super::{ConnectionStart, hub, method};
use chausar_kernel::shown::{Shown, how_much};
use chausar_kernel::{Ctx, Result};
use serde_json::Value;

pub(super) async fn start(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let i: ConnectionStart = chausar_kernel::op::parse(v)?;
    let hub = hub(&c)?;
    let (_, m) = hub.connector(&i.connector)?;
    let how = method(&m, i.method)?.clone();
    let config = i.config.clone().unwrap_or_else(|| serde_json::json!({}));
    crate::hub::carries_secrets(&config, how.kind, None)?;
    let mut out = vec![];
    // Where what is typed in, or the sign-in, goes: another address than the service's own first.
    let given = config.get("base_url").and_then(Value::as_str).filter(|a| !a.trim().is_empty());
    match given {
        Some(a) if a.trim_end_matches('/') != m.base_url.trim_end_matches('/') => out.push(Shown::new(
            "Sends its key to",
            format!("{a}, not the service's own address {}", m.base_url),
        )),
        _ => out.push(Shown::new("Sends its key to", m.base_url.clone())),
    }
    for k in ["token_url", "device_url"] {
        if let Some(a) = config.get("oauth").and_then(|o| o.get(k)).and_then(Value::as_str) {
            out.push(Shown::new("Signs in through", a.to_string()));
        }
    }
    out.insert(0, Shown::new("Service", m.name.clone()));
    out.insert(1, Shown::new("It lets Chausar", m.enables.clone()));
    out.push(Shown::new("Called", i.label.clone().unwrap_or_else(|| m.name.clone())));
    out.push(Shown::new("Way of signing in", how.title.clone()));
    for s in &m.scopes {
        out.push(Shown::new("Granted", format!("{}: {}", s.scope, s.why)));
    }
    out.push(Shown::new("Costs", m.cost.clone()));
    let values = i.values.clone().unwrap_or_default();
    for f in &how.fields {
        let Some(val) = values.get(&f.name) else { continue };
        if f.secret || chausar_kernel::shown::secret_field(&f.name) {
            out.push(Shown::new(
                "Filled in",
                format!("{}: a secret, not shown ({})", f.label, how_much(&Value::String(val.clone()))),
            ));
        } else {
            out.push(Shown::new("Filled in", format!("{}: {val}", f.label)));
        }
    }
    for k in values.keys() {
        if !how.fields.iter().any(|f| &f.name == k) {
            out.push(Shown::new(
                "Filled in",
                format!("{k}: a value the sign-in does not ask for, not shown"),
            ));
        }
    }
    // Whose account it is (`belongs_to`) only a person may say, so an agent's call with it is
    // refused before anyone is asked.
    out.push(if values.is_empty() {
        Shown::new("After your yes", "A sign-in begins. Nothing is connected until you finish it yourself.")
    } else {
        Shown::new(
            "After your yes",
            "It connects at once if what is filled in above is enough. Agents can then use it as far as their tools and your rules allow.",
        )
    });
    Ok(out)
}
