//! Run only through scripts/dev-profile.mjs. No system-wide shortcuts, desktop commands,
//! deep links, notifications or tray. This example is not a shipping app entry point.
use serde::Deserialize;
use serde_json::json;
use std::io::{self, Read};
use tauri::utils::config::Csp;
use tauri::webview::{NewWindowResponse, PermissionResponse};
use tauri::{Url, WebviewUrl, WebviewWindowBuilder};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Session {
    id: String,
    url: String,
    token: String,
    workspace: String,
}

fn own_page(url: &Url) -> bool {
    matches!(
        (url.scheme(), url.host_str()),
        ("tauri", Some("localhost")) | ("http" | "https", Some("tauri.localhost"))
    ) && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
}

impl Session {
    fn valid(&self, identifier: &str) -> bool {
        self.id.len() == 20
            && self.id.bytes().all(|b| b.is_ascii_hexdigit())
            && identifier == format!("dev.chausar.worktree.p{}", self.id)
            && self
                .url
                .strip_prefix("http://127.0.0.1:")
                .is_some_and(|s| s.parse::<u16>().is_ok_and(|p| p > 0 && p.to_string() == s))
            && !self.token.trim().is_empty()
            && !self.workspace.trim().is_empty()
    }
}

fn restrict(policy: &mut Csp, url: &str) -> Result<(), &'static str> {
    let Csp::Policy(policy) = policy else {
        return Err("Missing development window policy.");
    };
    if !policy.contains("connect-src 'none'") {
        return Err("Build the development window through scripts/dev-profile.mjs.");
    }
    let socket = url.replacen("http://", "ws://", 1);
    *policy = policy.replace("connect-src 'none'", &format!("connect-src 'self' {url} {socket}"));
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut context = tauri::generate_context!();
    // The launcher writes a single message, then closes the pipe. No owner key in
    // launch arguments, environment, build settings or page URLs.
    let session: Session = serde_json::from_reader(io::stdin().lock().take(4096))
        .map_err(|_| "Start the development window with node scripts/dev-profile.mjs.")?;
    if !session.valid(&context.config().identifier) {
        return Err("The window and the development profile do not match.".into());
    }
    if context.assets().get(&"index.html".into()).is_none() {
        return Err("The development window is missing its own interface.".into());
    }
    // Permit only the engine spawned for this window, even with several
    // checkouts running on this computer at once.
    let security = &mut context.config_mut().app.security;
    restrict(security.csp.as_mut().ok_or("Missing development policy.")?, &session.url)?;
    security.dev_csp = security.csp.clone();
    if std::env::args().nth(1).as_deref() == Some("--check") {
        return Ok(());
    }
    let name = format!("Chausar Dev · {}", &session.id[..8]);
    let link = json!({"url": session.url, "token": session.token, "platform":"desktop", "name":name});
    let workspace = json!(session.workspace);
    let init = format!(
        r#"
            if (window.top === window &&
                ['tauri://localhost', 'https://tauri.localhost', 'http://tauri.localhost']
                  .includes(location.protocol + '//' + location.host)) {{
              const link = {link};
              window.__CHAUSAR__ = link;
              if (!localStorage.getItem('chausar.workspace')) {{
                localStorage.setItem('chausar.workspace', JSON.stringify({{ [new URL(link.url).host]: {workspace} }}));
              }}
            }}
        "#
    );
    tauri::Builder::default()
        .setup(move |app| {
            WebviewWindowBuilder::new(app, "development", WebviewUrl::App("index.html".into()))
                .title(name)
                .inner_size(1200., 800.)
                .incognito(true)
                .initialization_script(init)
                .on_navigation(own_page)
                .on_new_window(|_, _| NewWindowResponse::Deny)
                .on_permission_request(|_, _| PermissionResponse::Deny)
                .build()?;
            Ok(())
        })
        .run(context)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_this_build_and_local_engine() {
        let id = "a0123456789abcdef000";
        let app = format!("dev.chausar.worktree.p{id}");
        let mut s = Session {
            id: id.into(),
            token: "test".into(),
            workspace: "ws_test".into(),
            url: "http://127.0.0.1:43888".into(),
        };
        assert!(s.valid(&app));
        assert!(!s.valid("dev.chausar.desktop"));
        assert!(!s.valid("dev.chausar.worktree.p0123456789abcdef0000"));
        for bad in ["http://127.0.0.1:0", "http://127.0.0.1:123@other.invalid", "https://other.invalid"] {
            s.url = bad.into();
            assert!(!s.valid(&app));
        }
    }

    #[test]
    fn allow_only_one_local_port() {
        let mut policy = Csp::Policy("default-src 'none'; connect-src 'none'".into());
        restrict(&mut policy, "http://127.0.0.1:4567").unwrap();
        assert_eq!(
            policy.to_string(),
            "default-src 'none'; connect-src 'self' http://127.0.0.1:4567 ws://127.0.0.1:4567"
        );
        assert!(restrict(&mut policy, "http://127.0.0.1:4568").is_err());
    }

    #[test]
    fn allow_only_bundled_screens() {
        assert!(own_page(&Url::parse("tauri://localhost/files").unwrap()));
        assert!(own_page(&Url::parse("http://tauri.localhost/").unwrap()));
        for bad in ["https://tauri.localhost.invalid", "tauri://other", "http://tauri.localhost:4680"] {
            assert!(!own_page(&Url::parse(bad).unwrap()));
        }
    }
}
