//! Local owner management of explicitly entered site sign-ins. The only read of
//! sealed data is for canonical origins. Nothing here reads the credential body.

mod store;
#[cfg(test)]
mod tests;

use chausar_kernel::saved_signins::{Session, denied};
use chausar_kernel::{Code, Ctx, DONE, Done, Effect, Error, Op, Result, Secret, Setup, Tx};
use rusqlite::params;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use store::{Entry, Scope};

pub use store::{remove_profile, remove_workspace};

const IDLE: Duration = Duration::from_secs(5 * 60);

#[derive(Default)]
struct Unlocks(Mutex<HashMap<Scope, Unlock>>);

struct Unlock {
    session: Session,
    until: Instant,
}

fn deadline(unlock: Option<&Unlock>, session: &Session) -> Option<Instant> {
    unlock.filter(|unlock| unlock.session.same(session)).map(|unlock| unlock.until)
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "SavedSigninsProfile")]
struct Profile {
    profile: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "SavedSigninCreate")]
struct Create {
    profile: String,
    origin: String,
    username: String,
    password: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "SavedSigninUpdate")]
struct Update {
    profile: String,
    id: String,
    revision: String,
    origin: String,
    username: String,
    password: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "SavedSigninDelete")]
struct Delete {
    profile: String,
    id: String,
    revision: String,
}

#[derive(Serialize, JsonSchema)]
#[schemars(rename = "SavedSigninList")]
struct List {
    locked: bool,
    entries: Vec<Entry>,
}

fn admitted(c: &Ctx) -> bool {
    c.is_host_owner() && c.is_direct_saved_signins() && c.approval().is_none()
}

fn unavailable() -> Error {
    Error::unavailable("Saved sign-ins are unavailable. Lock and open them again.")
}

fn missing() -> Error {
    Error::new(Code::NotFound, "That browser profile is unavailable in this workspace.")
}

fn locked() -> Error {
    Error::new(Code::NotAllowedNow, "Unlock saved sign-ins for this browser profile first.")
}

fn active(c: &Ctx, tx: &Tx, scope: &Scope) -> Result<()> {
    if c.cancel.is_cancelled() || c.k.stopping().is_cancelled() {
        return Err(unavailable());
    }
    let present = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM browser_profiles p JOIN workspaces w ON w.id=p.workspace_id
         WHERE p.workspace_id=?1 AND p.id=?2 AND p.kind IN ('shared','agent','named') AND w.state='active')",
            params![scope.workspace, scope.profile],
            |row| row.get::<_, bool>(0),
        )
        .map_err(|_| unavailable())?;
    if !present || chausar_kernel::hold::is_held(tx, &scope.workspace).map_err(|_| unavailable())? {
        return Err(missing());
    }
    Ok(())
}

fn with_unlocks<T>(c: &Ctx, f: impl FnOnce(&mut HashMap<Scope, Unlock>) -> Result<T>) -> Result<T> {
    let state = c.k.ext::<Unlocks>().ok_or_else(unavailable)?;
    let mut deadlines = state.0.lock().map_err(|_| unavailable())?;
    let now = Instant::now();
    deadlines.retain(|_, unlock| unlock.until > now && unlock.session.live());
    f(&mut deadlines)
}

fn scoped<T>(
    c: &Ctx,
    profile: String,
    f: impl FnOnce(&mut HashMap<Scope, Unlock>, Scope, &Session) -> Result<T>,
) -> Result<T> {
    if !admitted(c) {
        return Err(denied());
    }
    let session = c.saved_signins_session().ok_or_else(denied)?;
    let scope = Scope { workspace: c.workspace()?.into(), profile };
    with_unlocks(c, |unlocks| f(unlocks, scope, session))
}

fn checked<T>(c: &Ctx, scope: &Scope, f: impl FnOnce(&Tx) -> Result<T>) -> Result<T> {
    // Checking membership and reading sealed data share a transaction with profile cleanup.
    c.write(|tx| {
        c.saved_signins_session().ok_or_else(denied)?;
        active(c, tx, scope)?;
        let value = f(tx)?;
        c.saved_signins_session().ok_or_else(denied)?;
        Ok(value)
    })
    .map_err(|mut error| {
        error.detail = None;
        error
    })
}

fn mutate<T>(c: &Ctx, profile: String, f: impl FnOnce(&Tx, &Scope) -> Result<T>) -> Result<T> {
    scoped(c, profile, |unlocks, scope, session| {
        let deadline = deadline(unlocks.get(&scope), session).ok_or_else(locked)?;
        let result = checked(c, &scope, |tx| {
            if Instant::now() >= deadline {
                return Err(locked());
            }
            let value = f(tx, &scope)?;
            if Instant::now() >= deadline {
                return Err(locked());
            }
            Ok(value)
        })?;
        unlocks.insert(scope, Unlock { session: session.clone(), until: Instant::now() + IDLE });
        Ok(result)
    })
}

pub(super) fn require_profile_reset_owner(c: &Ctx) -> Result<()> {
    // Keep the rule the same even if the profile holds no vault records.
    if !c.is_host_owner() {
        return Err(Error::new(Code::Denied, "Only the owner on this computer can erase a browser profile."));
    }
    Ok(())
}

pub(super) fn reset_profile<T>(
    c: &Ctx,
    workspace: &str,
    profile: &str,
    f: impl FnOnce(&Tx) -> Result<T>,
) -> Result<T> {
    require_profile_reset_owner(c)?;
    with_unlocks(c, |unlocks| {
        unlocks.remove(&Scope { workspace: workspace.into(), profile: profile.into() });
        c.write(|tx| {
            remove_profile(tx, workspace, profile)?;
            f(tx)
        })
    })
}

async fn list(c: Ctx, input: Profile) -> Result<List> {
    scoped(&c, input.profile, |unlocks, scope, session| {
        let deadline = deadline(unlocks.get(&scope), session);
        checked(&c, &scope, |tx| {
            if let Some(until) = deadline
                && Instant::now() < until
            {
                let entries = store::entries(c.k.vault(), tx, &scope)?;
                if Instant::now() < until {
                    return Ok(List { locked: false, entries });
                }
            }
            Ok(List { locked: true, entries: Vec::new() })
        })
    })
}

async fn unlock(c: Ctx, input: Profile) -> Result<Done> {
    scoped(&c, input.profile, |unlocks, scope, session| {
        checked(&c, &scope, |_| Ok(()))?;
        unlocks.insert(scope, Unlock { session: session.clone(), until: Instant::now() + IDLE });
        Ok(DONE)
    })
}

async fn lock(c: Ctx, input: Profile) -> Result<Done> {
    scoped(&c, input.profile, |unlocks, scope, session| {
        if deadline(unlocks.get(&scope), session).is_some() {
            unlocks.remove(&scope);
        }
        checked(&c, &scope, |_| Ok(DONE))
    })
}

async fn create(c: Ctx, input: Create) -> Result<Entry> {
    let username = Secret::new(input.username);
    let password = Secret::new(input.password);
    mutate(&c, input.profile, |tx, scope| {
        store::save(c.k.vault(), tx, scope, None, &input.origin, &username, &password)
    })
}

async fn update(c: Ctx, input: Update) -> Result<Entry> {
    let username = Secret::new(input.username);
    let password = Secret::new(input.password);
    mutate(&c, input.profile, |tx, scope| {
        let target = store::Target::new(&input.id, &input.revision)?;
        store::save(c.k.vault(), tx, scope, Some(target), &input.origin, &username, &password)
    })
}

async fn delete(c: Ctx, input: Delete) -> Result<Done> {
    mutate(&c, input.profile, |tx, scope| {
        let target = store::Target::new(&input.id, &input.revision)?;
        store::remove(tx, scope, target)?;
        Ok(DONE)
    })
}

fn operation(effect: Effect, name: &str, title: &str) -> Op {
    Op::new(effect, name, title)
        .ui_only()
        .owner_only()
        .discover_when(admitted)
        // Both direct previews and tools.call must refuse instead of formatting the input.
        .shows_or(|_, _| async { Err(denied()) })
}

pub(crate) fn register(s: &mut Setup) {
    s.provide(Arc::new(Unlocks::default()));
    s.ops.add(operation(Effect::Read, "browser.saved_signins_list", "List saved sign-ins"), list);
    s.ops.add(operation(Effect::Write, "browser.saved_signins_unlock", "Unlock saved sign-ins"), unlock);
    s.ops.add(operation(Effect::Write, "browser.saved_signins_lock", "Lock saved sign-ins"), lock);
    s.ops.add(operation(Effect::Write, "browser.saved_signins_create", "Create a saved sign-in"), create);
    s.ops.add(operation(Effect::Write, "browser.saved_signins_update", "Update a saved sign-in"), update);
    s.ops.add(operation(Effect::Delete, "browser.saved_signins_delete", "Delete a saved sign-in"), delete);
}
