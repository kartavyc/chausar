//! A one-shot native picker. The originating local window receives only the reviewed data.
use serde_json::Value;

#[tauri::command]
pub async fn pick_element(window: tauri::WebviewWindow) -> Result<Value, ()> {
    #[cfg(target_os = "macos")]
    {
        mac::pick(window).await
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = window;
        Err(())
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::{CStr, c_char, c_void};

    use serde_json::Value;
    use tauri::{WebviewWindow, async_runtime};

    type Sender = async_runtime::Sender<Result<Value, ()>>;

    unsafe extern "C" {
        fn chausar_pick_element(
            window: *mut c_void,
            context: *mut c_void,
            done: extern "C" fn(*mut c_void, *const c_char),
        );
    }

    extern "C" fn finished(context: *mut c_void, json: *const c_char) {
        // The native picker calls this once, on every completion path. The JSON
        // belongs to that callback, so deserialize it before returning.
        let send = unsafe { Box::from_raw(context.cast::<Sender>()) };
        let result = if json.is_null() {
            Err(())
        } else {
            let data = unsafe { CStr::from_ptr(json) };
            serde_json::from_slice(data.to_bytes()).map_err(|_| ())
        };
        let _ = send.try_send(result);
    }

    pub async fn pick(window: WebviewWindow) -> Result<Value, ()> {
        let (send, mut receive) = async_runtime::channel(1);
        let source = window.clone();
        window
            .run_on_main_thread(move || {
                let local = source.url().is_ok_and(|url| crate::permissions::local(source.label(), &url));
                if !local || !source.is_focused().unwrap_or(false) || !source.is_visible().unwrap_or(false) {
                    return;
                }
                if let Ok(native) = source.ns_window() {
                    // Only AppKit receives the native window handle, on its main thread.
                    unsafe { chausar_pick_element(native, Box::into_raw(Box::new(send)).cast(), finished) };
                }
            })
            .map_err(|_| ())?;
        let result = receive.recv().await.ok_or(())?;
        if !window.url().is_ok_and(|url| crate::permissions::local(window.label(), &url)) {
            return Err(());
        }
        result
    }
}
