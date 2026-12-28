//! Saved browser sign-ins have a single interactive ingress. Operation names
//! remain registered for the desktop contract, but never become tools.

use crate::{Code, Error, Result};
use serde_json::Value;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const LEASE: Duration = Duration::from_secs(15);

/// In-memory authority created by the authenticated desktop transport. An
/// expired or closed session can never be renewed.
#[derive(Clone)]
pub struct Session(Arc<Mutex<Option<Instant>>>);

impl Session {
    pub fn new(now: Instant) -> Self {
        Self(Arc::new(Mutex::new(Some(now + LEASE))))
    }

    pub fn renew(&self, now: Instant) -> bool {
        let Ok(mut deadline) = self.0.lock() else { return false };
        if !deadline.is_some_and(|until| now < until) {
            return false;
        }
        *deadline = Some(now + LEASE);
        true
    }

    pub fn live(&self) -> bool {
        self.0.lock().is_ok_and(|deadline| deadline.is_some_and(|until| Instant::now() < until))
    }

    pub fn close(&self) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    pub fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

pub(crate) const NAMES: [&str; 6] = [
    "browser.saved_signins_list",
    "browser.saved_signins_unlock",
    "browser.saved_signins_lock",
    "browser.saved_signins_create",
    "browser.saved_signins_update",
    "browser.saved_signins_delete",
];

/// Includes the aliases used by model tool transports.
pub fn is_operation(name: &str) -> bool {
    let name = name.trim().strip_suffix(" (chausar mcp server)").unwrap_or(name.trim());
    let name = name.rsplit("__").next().unwrap_or_default();
    let name = name.strip_prefix("chausar_").unwrap_or(name);
    let Some(action) = name
        .strip_prefix("browser.saved_signins_")
        .or_else(|| name.strip_prefix("browser_saved_signins_"))
        .or_else(|| name.strip_prefix("browser-saved_signins_"))
    else {
        return false;
    };
    matches!(action, "list" | "unlock" | "lock" | "create" | "update" | "delete")
}

pub fn denied() -> Error {
    Error::new(Code::Denied, "Manage saved browser sign-ins in the desktop app on this computer.")
}

/// Reject known operation envelopes before their inputs can be previewed or
/// retained. Only look inside entry points that take commands or definitions.
pub fn check_indirect(name: &str, input: &Value) -> Result<()> {
    if is_operation(name) {
        return Err(denied());
    }
    let name = name.trim().strip_suffix(" (chausar mcp server)").unwrap_or(name.trim());
    let name = name.rsplit("__").next().unwrap_or_default();
    let name = name.strip_prefix("chausar_").unwrap_or(name);
    let Some((module, op)) = name.split_once(['.', '_', '-']) else { return Ok(()) };
    if matches!((module, op), ("tools" | "servers", "call")) {
        let field = if module == "tools" { "name" } else { "op" };
        let forbidden = with_input(input, |v| {
            v.get(field).and_then(Value::as_str).is_some_and(is_operation) || contains_command(v)
        });
        return if forbidden { Err(denied()) } else { Ok(()) };
    }
    if matches!(module, "workflows" | "routines")
        || matches!((module, op), ("objects", "type_save") | ("insights", "raise"))
    {
        return check_embedded(input);
    }
    Ok(())
}

/// Refuse a structured invocation before it is recorded as workflow or webhook
/// data. Ordinary text and references to operation names are still just data.
pub fn check_embedded(input: &Value) -> Result<()> {
    if with_input(input, contains_command) { Err(denied()) } else { Ok(()) }
}

fn with_input(input: &Value, matches: impl FnOnce(&Value) -> bool) -> bool {
    match input {
        // Some model runtimes supply the whole argument object as JSON text.
        Value::String(text) => {
            serde_json::from_str::<Value>(text).is_ok_and(|v| v.is_object() && matches(&v))
        }
        _ => matches(input),
    }
}

fn contains_command(input: &Value) -> bool {
    match input {
        Value::Object(m) => {
            (m.contains_key("input") || m.contains_key("arguments"))
                && ["op", "tool", "operation", "name"]
                    .iter()
                    .any(|key| m.get(*key).and_then(Value::as_str).is_some_and(is_operation))
                || m.values().any(contains_command)
        }
        Value::Array(items) => items.iter().any(contains_command),
        _ => false,
    }
}

/// Parse errors, constraint diagnostics and OS errors can all include input.
/// Only a fixed message and the error code can cross this boundary.
pub(crate) fn private_error(code: Code) -> Error {
    let message = match code {
        Code::InvalidInput => "Check the saved sign-in fields and try again.",
        Code::NotFound => "This browser profile or saved sign-in is no longer available.",
        Code::Conflict => "This saved sign-in changed. Open it again before editing.",
        Code::NotAllowedNow | Code::AuthRequired => "Unlock saved browser sign-ins and try again.",
        Code::Denied => return denied(),
        Code::Cancelled => "Stopped.",
        _ => "Chausar could not complete the saved sign-in request.",
    };
    Error::new(code, message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Actor, Ctx, Module, Op, Role, Setup, testkit};
    use serde_json::json;

    const MARKER: &str = "synthetic marker for saved sign-in";

    struct Fixture;
    #[async_trait::async_trait]
    impl Module for Fixture {
        fn name(&self) -> &'static str {
            "signins_ingress_test"
        }

        fn register(&self, setup: &mut Setup) {
            for name in NAMES {
                setup.ops.add(
                    Op::write(name, "Fixture sign-in")
                        .owner_only()
                        .facts(|_| panic!("saved sign-in arguments reached facts")),
                    |ctx: Ctx, input: Value| async move {
                        assert!(ctx.is_direct_saved_signins());
                        if input["invalid"] == true {
                            return Err(Error::invalid(MARKER).detail(MARKER).recovery(MARKER).data(input));
                        }
                        Ok(json!({"ok": true}))
                    },
                );
            }
        }
    }

    #[tokio::test]
    async fn saved_signins_have_no_policy_preview_or_replay() {
        let k = testkit::kernel(vec![Box::new(Fixture)]).await;
        let owner = testkit::owner(&k);
        let session = Session::new(Instant::now());
        let role = Actor::Person { device_id: "test-person".into(), role: Role::Owner };
        let agent = testkit::agent(&k, "test-agent");
        let input = json!({"marker": MARKER});
        let refused = |err: Error| {
            assert_eq!(err.code, Code::Denied);
            assert!(!serde_json::to_string(&err).unwrap().contains(MARKER));
        };
        for op in NAMES {
            for ctx in [
                owner.clone(),
                owner.clone().with_paired(true),
                owner.clone().with_remote_origin(true),
                k.ctx(role.clone(), owner.workspace_opt().as_deref()),
                k.ctx(Actor::system("fixture"), owner.workspace_opt().as_deref()),
                agent.clone(),
            ] {
                refused(ctx.call(op, input.clone()).await.unwrap_err());
                refused(ctx.call_under(Some("test-approval"), op, input.clone()).await.unwrap_err());
                refused(ctx.call_unchecked(op, input.clone()).await.unwrap_err());
                refused(ctx.facts(op, &input).await.unwrap_err());
                refused(ctx.tool(op).await.unwrap_err());
                refused(ctx.call("tools.call", json!({"name":op,"input":input})).await.unwrap_err());
            }
            for ctx in
                [owner.clone().with_paired(true), owner.clone().with_remote_origin(true), agent.clone()]
            {
                refused(ctx.call_saved_signins(&session, op, input.clone()).await.unwrap_err());
            }
            assert_eq!(
                owner.call_saved_signins(&session, op, input.clone()).await.unwrap(),
                json!({"ok":true})
            );
        }
        assert!(k.tools(&agent).await.unwrap().iter().all(|t| !is_operation(&t.name)));
        let err = owner
            .call_saved_signins(&session, NAMES[3], json!({"invalid":true,"marker":MARKER}))
            .await
            .unwrap_err();
        assert_eq!(err.code, Code::InvalidInput);
        assert!(!serde_json::to_string(&err).unwrap().contains(MARKER));
        for table in ["approvals", "decisions"] {
            let count: i64 = owner
                .read(|db| Ok(db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))?))
                .unwrap();
            assert_eq!(count, 0, "{table}");
        }
    }

    #[test]
    fn saved_signins_cannot_be_embedded_in_stored_operations() {
        let args = json!({"password":MARKER});
        let target = "mcp__chausar__browser_saved_signins_update";
        for (name, input) in [
            ("tools.call", json!({"name":target,"input":args}).to_string().into()),
            ("servers.call", json!({"op":"tools.call","input":{"name":target,"input":args}})),
            ("routines.save", json!({"do":{"op":target,"input":args}})),
            ("workflows.save", json!({"definition":{"nodes":[{"config":{"tool":target,"input":args}}]}})),
            ("objects.type_save", json!({"actions":[{"op":target,"input":args}]})),
            ("insights.raise", json!({"suggestion":{"op":target,"input":args}})),
        ] {
            assert_eq!(check_indirect(name, &input).unwrap_err().code, Code::Denied);
        }
        assert!(check_indirect("objects.create", &json!({"fields":{"op":target}})).is_ok());
        assert!(check_indirect("tools.call", &json!({"name":"browser.profiles","input":{}})).is_ok());
    }
}
