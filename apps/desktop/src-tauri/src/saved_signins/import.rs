mod file;

use super::{Call, MAX_REQUEST, Operation, allowed, denied, error, invalid, session::Session, unavailable};
use crate::engine::{Conn, Engine};
use serde_json::{Map, Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use tauri::Webview;

const PREPARE: &str = "browser.saved_signins_prepare_import";
const IMPORT: &str = "browser.saved_signins_import";
const MAX_IMPORT_REQUEST: usize = 2 * 1024 * 1024;

pub(super) fn run(
    call: &Call,
    view: &Webview,
    engine: &Arc<Engine>,
    conn: &Arc<Conn>,
    session: &Arc<Session>,
) -> Value {
    let Ok(_picker) = crate::local_picker::PICKER.try_lock() else { return unavailable() };
    let current = || admitted(view, engine, conn, session);
    perform(
        call,
        current,
        || choose_csv(view, engine, conn, session),
        |body| session.post(&engine.home, conn, body, current),
    )
    .unwrap_or_else(|failure| failure)
}

fn admitted(view: &Webview, engine: &Engine, conn: &Arc<Conn>, session: &Session) -> bool {
    session.current() && allowed(view, Operation::Import) && engine.while_connected(conn, || ()).is_some()
}

#[cfg(desktop)]
fn choose_csv(
    view: &Webview,
    engine: &Arc<Engine>,
    conn: &Arc<Conn>,
    session: &Arc<Session>,
) -> Result<Option<PathBuf>, Value> {
    use tauri::Manager;
    use tauri_plugin_dialog::{DialogExt, FilePath};

    let (sender, receiver) = std::sync::mpsc::channel();
    let (origin, engine, conn, session) = (view.clone(), engine.clone(), conn.clone(), session.clone());
    // Run the last check and create the parented dialog on the UI thread. The
    // blocking worker waits for the plugin's callback without holding an engine lock.
    view.run_on_main_thread(move || {
        if !admitted(&origin, &engine, &conn, &session) {
            let _ = sender.send(Err(denied()));
            return;
        }
        let window = origin.window();
        window
            .dialog()
            .file()
            .set_parent(&window)
            .set_title(crate::locale::text(
                crate::locale::hindi(window.app_handle()),
                "Choose a CSV file of saved sign-ins",
                "सहेजे गए साइन-इन की CSV फ़ाइल चुनें",
            ))
            .add_filter("CSV", &["csv"])
            .pick_file(move |selection| {
                let path = match selection {
                    Some(FilePath::Path(path)) => Ok(Some(path)),
                    None => Ok(None),
                    Some(_) => Err(invalid_file()),
                };
                let _ = sender.send(path);
            });
    })
    .map_err(|_| unavailable())?;
    receiver.recv().map_err(|_| unavailable())?
}

#[cfg(not(desktop))]
fn choose_csv(
    _: &Webview,
    _: &Arc<Engine>,
    _: &Arc<Conn>,
    _: &Arc<Session>,
) -> Result<Option<PathBuf>, Value> {
    Err(denied())
}

fn perform(
    call: &Call,
    current: impl Fn() -> bool,
    pick: impl FnOnce() -> Result<Option<PathBuf>, Value>,
    post: impl Fn(&[u8]) -> Option<Value>,
) -> Result<Value, Value> {
    let workspace = call.workspace.as_deref().ok_or_else(invalid)?;
    let profile = call.input["profile"].as_str().ok_or_else(invalid)?;
    let prepare = encode(PREPARE, workspace, json!({ "profile": profile }), MAX_REQUEST)?;
    if !current() {
        return Err(denied());
    }
    let prepared = post(&prepare).ok_or_else(unavailable)?;
    let ticket = ticket(&prepared)?;
    if !current() {
        return Err(denied());
    }
    // Dismissing the dialog can precede the parent window's focus event.
    let Some(path) = pick()? else { return Ok(json!({ "ok": { "cancelled": true } })) };
    if !current() {
        return Err(denied());
    }
    let csv = file::read(&path).ok_or_else(invalid_file)?;
    let body = commit_request(workspace, profile, ticket, &csv)?;
    if !current() {
        return Err(denied());
    }
    let response = post(&body).ok_or_else(unavailable)?;
    counts(response)
}

fn invalid_file() -> Value {
    error("invalid_input", "Choose a regular UTF-8 CSV file up to 256 KiB.")
}

fn encode(op: &str, workspace: &str, input: Value, limit: usize) -> Result<Vec<u8>, Value> {
    let body = serde_json::to_vec(&json!({ "op": op, "workspace": workspace, "input": input }))
        .map_err(|_| unavailable())?;
    if body.len() > limit {
        return Err(invalid());
    }
    Ok(body)
}

fn commit_request(workspace: &str, profile: &str, ticket: &str, csv: &str) -> Result<Vec<u8>, Value> {
    encode(IMPORT, workspace, json!({ "profile": profile, "ticket": ticket, "csv": csv }), MAX_IMPORT_REQUEST)
}

fn success(response: &Value) -> Result<&Map<String, Value>, Value> {
    let envelope = response.as_object().filter(|body| body.len() == 1).ok_or_else(unavailable)?;
    if let Some(ok) = envelope.get("ok").and_then(Value::as_object) {
        return Ok(ok);
    }
    // Keep errors actionable with fixed messages. Engine details are private.
    Err(match envelope.get("error").and_then(|failure| failure.get("code")).and_then(Value::as_str) {
        Some("denied") => denied(),
        Some("invalid_input") => invalid(),
        Some("not_allowed_now" | "auth_required") => {
            error("not_allowed_now", "Unlock saved browser sign-ins and try again.")
        }
        Some("not_found") => error("not_found", "This browser profile is no longer available."),
        _ => unavailable(),
    })
}

fn ticket(response: &Value) -> Result<&str, Value> {
    let ok = success(response)?;
    ok.get("ticket")
        .and_then(Value::as_str)
        .filter(|ticket| {
            ok.len() == 1
                && ticket.len() == 32
                && ticket.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
        .ok_or_else(unavailable)
}

fn counts(response: Value) -> Result<Value, Value> {
    let ok = success(&response)?;
    let fields = ["imported", "existing", "duplicate", "invalid", "full"];
    if ok.len() != fields.len() {
        return Err(unavailable());
    }
    let mut total = 0;
    for field in fields {
        let count = ok.get(field).and_then(Value::as_u64).ok_or_else(unavailable)?;
        total = count.checked_add(total).ok_or_else(unavailable)?;
    }
    if !(1..=2_000).contains(&total) || ok["imported"].as_u64().is_none_or(|n| n > 200) {
        return Err(unavailable());
    }
    Ok(response)
}

#[cfg(test)]
mod tests;
