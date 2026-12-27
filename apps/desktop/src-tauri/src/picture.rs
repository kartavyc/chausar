//! A view of one live browser tab. No new webview, login or direct access
//! to the engine. Only the window already watching the page can update it.
#[cfg(target_os = "macos")]
pub mod mac;

#[derive(serde::Deserialize, Copy, Clone, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Control {
    Agent,
    Asked,
    Person,
}

#[derive(serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Change {
    Start { hindi: bool },
    Update { state: Control, jpeg: Option<String> },
    Stop,
}

#[tauri::command]
pub async fn browser_picture(
    window: tauri::WebviewWindow,
    server: String,
    session: String,
    change: Change,
) -> Result<(), &'static str> {
    #[cfg(target_os = "macos")]
    {
        let (send, mut receive) = tauri::async_runtime::channel(1);
        let source = window.clone();
        window
            .run_on_main_thread(move || {
                let _ = send.try_send(mac::apply(source, server, session, change));
            })
            .map_err(|_| "closed")?;
        receive.recv().await.ok_or("closed")?
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (window, server, session, change);
        Err("unsupported")
    }
}
