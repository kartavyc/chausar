//! Saved browser sign-ins have a single interactive ingress. Operation names
//! remain registered for the desktop contract, but never become tools.

use crate::{Code, Error, Result};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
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

    pub fn renew(&self) -> bool {
        let Ok(mut deadline) = self.0.lock() else { return false };
        let now = Instant::now();
        if !deadline.is_some_and(|until| now < until) {
            return false;
        }
        *deadline = Some(now + LEASE);
        true
    }

    pub fn live(&self) -> bool {
        self.at_commit(|| Ok(())).is_ok()
    }

    /// Keep detach, replacement and renewal on one side of the SQLite commit.
    /// Take this guard after the rollback marks have reached disk.
    pub(crate) fn at_commit(
        &self,
        check: impl FnOnce() -> Result<()>,
    ) -> Result<MutexGuard<'_, Option<Instant>>> {
        let deadline = self.0.lock().map_err(|_| denied())?;
        check()?;
        if deadline.is_some_and(|until| Instant::now() < until) { Ok(deadline) } else { Err(denied()) }
    }

    pub fn close(&self) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    pub fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    #[cfg(test)]
    pub(crate) fn expire(&self) {
        *self.0.lock().unwrap() = Some(Instant::now());
    }
}

type Profile = (String, String);

pub(crate) enum Reset {
    Host,
    Profile(Profile),
}

#[derive(Default)]
struct Revisions {
    host: Arc<()>,
    profiles: HashMap<Profile, Weak<()>>,
}

#[derive(Clone, Default)]
pub(crate) struct Accesses(Arc<Mutex<Revisions>>);

/// A request or unlock belongs to the host and profile lifetimes it started in.
/// The registry retains only weak references to profiles held by live users.
#[derive(Clone)]
pub struct Access {
    accesses: Accesses,
    host: Arc<()>,
    profile: Option<(Profile, Arc<()>)>,
}

impl Accesses {
    pub(crate) fn capture(&self, profile: Option<(&str, &str)>) -> Access {
        let mut revisions = self.0.lock().unwrap_or_else(|e| e.into_inner());
        revisions.profiles.retain(|_, revision| revision.strong_count() > 0);
        let profile = profile.map(|(workspace, profile)| {
            let scope = (workspace.into(), profile.into());
            let current = revisions.profiles.entry(scope.clone()).or_default();
            let revision = current.upgrade().unwrap_or_else(|| {
                let revision = Arc::new(());
                *current = Arc::downgrade(&revision);
                revision
            });
            (scope, revision)
        });
        Access { accesses: self.clone(), host: revisions.host.clone(), profile }
    }

    pub(crate) fn commit(&self, resets: Vec<Reset>, commit: impl FnOnce() -> Result<()>) -> Result<()> {
        if resets.is_empty() {
            return commit();
        }
        // Make the SQLite commit and access revocation indivisible to requests
        // checking their previous access or capturing it for a new operation.
        let mut revisions = self.0.lock().unwrap_or_else(|e| e.into_inner());
        commit()?;
        for reset in resets {
            match reset {
                Reset::Host => {
                    revisions.host = Arc::new(());
                    revisions.profiles.clear();
                }
                Reset::Profile(scope) => {
                    revisions.profiles.remove(&scope);
                }
            }
        }
        Ok(())
    }
}

impl Access {
    pub fn current(&self) -> bool {
        let revisions = self.accesses.0.lock().unwrap_or_else(|e| e.into_inner());
        Arc::ptr_eq(&self.host, &revisions.host)
            && self.profile.as_ref().is_none_or(|(scope, revision)| {
                revisions
                    .profiles
                    .get(scope)
                    .is_some_and(|current| Weak::as_ptr(current) == Arc::as_ptr(revision))
            })
    }
}

#[derive(Clone)]
pub(crate) struct Direct {
    pub session: Session,
    pub access: Access,
}

pub(crate) const NAMES: &[&str] = &[
    "browser.saved_signins_fill",
    "browser.saved_signins_list",
    "browser.saved_signins_unlock",
    "browser.saved_signins_lock",
    "browser.saved_signins_create",
    "browser.saved_signins_update",
    "browser.saved_signins_delete",
    "browser.saved_signins_contacts_list",
    "browser.saved_signins_contacts_unlock",
    "browser.saved_signins_contacts_lock",
    "browser.saved_signins_contacts_create",
    "browser.saved_signins_contacts_update",
    "browser.saved_signins_contacts_delete",
    "browser.saved_signins_contacts_fill",
    "browser.saved_signins_prepare_import",
    "browser.saved_signins_import",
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
    NAMES.iter().any(|name| name.strip_prefix("browser.saved_signins_") == Some(action))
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
    use crate::{Actor, Ctx, Module, Op, Role, Secret, Setup, testkit};
    use serde_json::json;
    use tokio::sync::Notify;

    const MARKER: &str = "synthetic marker for saved sign-in";
    const QUEUED_WRITE: &str = "browser-saved-signin:00:01:fixture";

    #[derive(Default)]
    struct Pause {
        entered: Notify,
        resume: Notify,
    }

    struct Fixture;
    #[async_trait::async_trait]
    impl Module for Fixture {
        fn name(&self) -> &'static str {
            "signins_ingress_test"
        }

        fn register(&self, setup: &mut Setup) {
            setup.provide(Arc::new(Pause::default()));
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
                        if input["queued_write"] == true {
                            let pause = ctx.k.ext::<Pause>().unwrap();
                            pause.entered.notify_one();
                            pause.resume.notified().await;
                            ctx.write_saved_signins(None, |tx| {
                                ctx.k.vault().put(tx, QUEUED_WRITE, &Secret::new(MARKER))
                            })?;
                        }
                        Ok(json!({"ok": true}))
                    },
                );
            }
        }
    }

    #[tokio::test]
    async fn a_write_queued_before_host_erasure_cannot_create_a_saved_signin_afterward() {
        let k = testkit::kernel(vec![Box::new(Fixture)]).await;
        let owner = testkit::owner(&k);
        let session = Session::new(Instant::now());
        let pause = k.ext::<Pause>().unwrap();
        let queued =
            owner.call_saved_signins(&session, NAMES[3], json!({"profile":"fixture","queued_write":true}));
        let erase = async {
            pause.entered.notified().await;
            owner
                .write(|tx| {
                    crate::vault::clear_browser_saved_signins(tx)?;
                    tx.invalidate_host_saved_signins();
                    Ok(())
                })
                .unwrap();
            pause.resume.notify_one();
        };
        let (result, ()) =
            tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(queued, erase) })
                .await
                .unwrap();
        assert_eq!(result.unwrap_err().code, Code::NotAllowedNow);
        assert!(k.vault().get(QUEUED_WRITE).unwrap().is_none());
        assert!(session.live());
        k.shutdown().await;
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
