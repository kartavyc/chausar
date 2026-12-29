//! An owner can paste one API key into a native Mac field. No clipboard
//! access, vault enumerations, command-line tools or credentials in Tauri replies.
use tauri::WebviewWindow;

#[tauri::command]
pub async fn enter_connection_key(
    window: WebviewWindow,
    server: String,
    workspace: String,
    connection: String,
    connector: String,
) -> Result<bool, &'static str> {
    #[cfg(target_os = "macos")]
    {
        tauri::async_runtime::spawn_blocking(move || {
            mac::enter(window, server, workspace, connection, connector)
        })
        .await
        .map_err(|_| "unknown")?
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (window, server, workspace, connection, connector);
        Err("unsupported")
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use super::WebviewWindow;
    use crate::engine::Engine;
    use objc2::{MainThreadMarker, MainThreadOnly};
    use objc2_app_kit::{NSAlert, NSAlertSecondButtonReturn, NSSecureTextField};
    use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
    use serde_json::{Value, json};
    use std::{
        sync::{Arc, Mutex, mpsc},
        time::Duration,
    };
    use tauri::Manager;

    static DIALOG: Mutex<()> = Mutex::new(());
    struct Target<'a> {
        service: &'static str,
        origin: &'static str,
        name: &'a str,
        revision: i64,
    }
    fn local(url: &str) -> bool {
        url.strip_prefix("http://127.0.0.1:").and_then(|p| p.parse::<u16>().ok()).is_some_and(|port| port > 0)
    }
    fn focused(w: &WebviewWindow) -> bool {
        w.url().is_ok_and(|u| u.scheme() == "tauri" && u.host_str() == Some("localhost"))
            && w.is_focused().unwrap_or(false)
    }
    fn target<'a>(
        space: &'a Value,
        row: &Value,
        workspace: &str,
        connection: &str,
        connector: &str,
    ) -> Option<Target<'a>> {
        let (service, origin) = match connector {
            "exa" => ("Exa", "https://api.exa.ai"),
            "openai" => ("OpenAI", "https://api.openai.com"),
            "gemini" => ("Google Gemini", "https://generativelanguage.googleapis.com"),
            "monid" => ("Monid", "https://api.monid.ai"),
            "firecrawl" => ("Firecrawl", "https://api.firecrawl.dev"),
            _ => return None,
        };
        let name = space["name"].as_str()?;
        if space["id"] != workspace
            || space["state"] != "active"
            || row["id"] != connection
            || row["workspace_id"] != workspace
            || row["connector"] != connector
            || row["state"] != "signing_in"
            || row["method"] != "api_key"
            || row["config"] != json!({})
            || !row["account"].is_null()
            || !row["belongs_to"].is_null()
            || row["orphaned"] != false
            || name.trim().is_empty()
            || name.chars().count() > 100
            || name
                .chars()
                .any(|c| c.is_control() || matches!(c,'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        {
            return None;
        }
        Some(Target { service, origin, name, revision: row["updated_at"].as_i64()? })
    }

    // Only the fixed prompt and validated workspace name appear in the alert.
    fn ask(mtm: MainThreadMarker, title: String, note: String, hindi: bool) -> Option<String> {
        let dialog = NSAlert::new(mtm);
        dialog.setMessageText(&NSString::from_str(&title));
        dialog.setInformativeText(&NSString::from_str(&note));
        let field = NSSecureTextField::initWithFrame(
            NSSecureTextField::alloc(mtm),
            NSRect::new(NSPoint::new(0., 0.), NSSize::new(320., 26.)),
        );
        field.setPlaceholderString(Some(&NSString::from_str(if hindi {
            "API कुंजी"
        } else {
            "API key"
        })));
        dialog.setAccessoryView(Some(&field));
        dialog.window().setInitialFirstResponder(Some(&field));
        let cancel = dialog.addButtonWithTitle(&NSString::from_str(crate::locale::cancel(hindi)));
        cancel.setKeyEquivalent(&NSString::from_str("\x1b"));
        let connect = dialog.addButtonWithTitle(&NSString::from_str(crate::locale::text(
            hindi,
            "Check and connect",
            "जाँचकर कनेक्ट करें",
        )));
        connect.setKeyEquivalent(&NSString::from_str(""));
        let answer =
            (dialog.runModal() == NSAlertSecondButtonReturn).then(|| field.stringValue().to_string());
        field.setStringValue(&NSString::from_str(""));
        answer
    }

    fn idle(engine: &Engine) -> bool {
        engine
            .call("computer.sessions", json!({}))
            .is_some_and(|v| v["active"].as_array().is_some_and(Vec::is_empty))
    }

    pub fn enter(
        w: WebviewWindow,
        server: String,
        workspace: String,
        connection: String,
        connector: String,
    ) -> Result<bool, &'static str> {
        let _lock = DIALOG.try_lock().map_err(|_| "busy")?;
        let engine = w.state::<Arc<Engine>>();
        let conn = engine.conn().ok_or("local")?;
        if !focused(&w) || !local(&server) || server != conn.url {
            return Err("local");
        }
        if !idle(&engine) {
            return Err("busy");
        }
        let spaces = engine.call("workspaces.list", json!({})).ok_or("local")?;
        let space =
            spaces.as_array().and_then(|a| a.iter().find(|s| s["id"] == workspace)).ok_or("changed")?;
        let row =
            engine.call_in("connections.get", json!({"id":connection}), Some(&workspace)).ok_or("changed")?;
        let t = target(space, &row, &workspace, &connection, &connector).ok_or("changed")?;
        let hindi = crate::locale::hindi(w.app_handle());
        let (title, note) = if hindi {
            (
                format!("“{}” में {} को कनेक्ट करें?", t.name, t.service),
                format!(
                    "पासवर्ड मैनेजर से सिर्फ़ {} की API कुंजी यहाँ चिपकाएँ। मास्टर पासवर्ड कभी न डालें।\n\nचौसर इसे {} पर जाँचेगा और इस Mac पर इसकी एन्क्रिप्ट की हुई कॉपी सहेजेगा। इस कार्यस्थान के एजेंट आपके नियमों के अनुसार खाते का इस्तेमाल कर सकेंगे। कॉपी हटाने के लिए कनेक्शन हटाएँ। आपका क्लिपबोर्ड नहीं बदलेगा।",
                    t.service, t.origin
                ),
            )
        } else {
            (
                format!("Connect {} in “{}”?", t.service, t.name),
                format!(
                    "Paste only the {} API key from your password manager. Never enter your master password.\n\nChausar checks it at {} and saves an encrypted copy on this Mac. Agents in this workspace can use the account under your rules. Disconnect to remove the copy. Your clipboard stays unchanged.",
                    t.service, t.origin
                ),
            )
        };
        let (tx, rx) = mpsc::sync_channel(1);
        let source = w.clone();
        w.run_on_main_thread(move || {
            let answer = MainThreadMarker::new()
                .filter(|_| focused(&source))
                .and_then(|mtm| ask(mtm, title, note, hindi));
            let _ = tx.send(answer);
        })
        .map_err(|_| "local")?;
        let Some(raw) = rx.recv().map_err(|_| "local")? else {
            return Ok(false);
        };
        let key = raw.trim();
        if key.is_empty() || key.len() > 4096 || !key.bytes().all(|b| b.is_ascii_graphic()) {
            return Err("invalid");
        }
        if !idle(&engine) || engine.conn().as_ref() != Some(&conn) || !focused(&w) {
            return Err("changed");
        }
        // No redirects or environment proxies on the loopback request. Do not
        // pass through transport errors, arbitrary response bodies or headers.
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(18)))
            .max_redirects(0)
            .proxy(None)
            .http_status_as_error(false)
            .build()
            .new_agent();
        let mut res=agent.post(format!("{server}/api/op/connections.native_key"))
            .header("authorization",format!("Bearer {}",conn.token))
            .header("x-chausar-workspace",&workspace)
            .send_json(json!({"connection_id":connection,"connector":connector,"workspace_name":t.name,"revision":t.revision,"origin":t.origin,"key":key}))
            .map_err(|_|"unknown")?;
        if res.status().is_redirection() {
            return Err("unknown");
        }
        let body: Value = res.body_mut().read_json().map_err(|_| "unknown")?;
        if body["ok"]["ok"] == true && res.status().is_success() {
            Ok(true)
        } else if body["error"]["code"] == "auth_required" {
            Err("invalid")
        } else if body["error"]["code"] == "conflict" {
            Err("changed")
        } else {
            Err("unknown")
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn secure_key_only_offers_a_fresh_local_service_in_the_selected_workspace() {
            assert!(local("http://127.0.0.1:7123"));
            for bad in [
                "http://127.0.0.1:7123@outside.test",
                "https://example.test",
                "http://localhost:1234",
                "http://127.0.0.1:11/redirect",
            ] {
                assert!(!local(bad));
            }
            let space = json!({"id":"ws","name":"Studio","state":"active"});
            let row = json!({"id":"c","workspace_id":"ws","connector":"exa","method":"api_key","config":{},"state":"signing_in","updated_at":123,"orphaned":false});
            assert_eq!(target(&space, &row, "ws", "c", "exa").unwrap().origin, "https://api.exa.ai");
            assert!(target(&space, &row, "ws", "c", "monid").is_none());
            for (id, origin) in [
                ("openai", "https://api.openai.com"),
                ("gemini", "https://generativelanguage.googleapis.com"),
            ] {
                let mut studio = row.clone();
                studio["connector"] = json!(id);
                assert_eq!(target(&space, &studio, "ws", "c", id).unwrap().origin, origin);
                studio["config"] = json!({"base_url":"https://example.invalid"});
                assert!(target(&space, &studio, "ws", "c", id).is_none());
            }
            for (k, v) in [
                ("config", json!({"base_url":"https://example.test"})),
                ("workspace_id", json!("other")),
                ("state", json!("ready")),
                ("belongs_to", json!({"id":"client"})),
                ("account", json!({})),
            ] {
                let mut bad = row.clone();
                bad[k] = v;
                assert!(target(&space, &bad, "ws", "c", "exa").is_none());
            }
        }
    }
}
