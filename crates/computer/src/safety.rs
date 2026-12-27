//! Apps Chausar never controls, whatever the owner allows: password managers, banking and payment
//! apps, the system's security settings, Chausar itself, and web browsers (web pages go through
//! Chausar's own browser, which keeps its own protections).

use crate::platform::App;

const BLOCKED_IDS: &[&str] = &[
    "com.apple.systempreferences",
    "com.apple.Settings",
    "com.apple.keychainaccess",
    "com.apple.Passwords",
    "com.apple.SecurityAgent",
    "com.apple.Terminal",
    "com.googlecode.iterm2",
    "com.1password",
    "com.agilebits",
    "com.bitwarden",
    "com.lastpass",
    "com.dashlane",
    "com.keepersecurity",
    "org.keepassxc",
    "com.apple.Safari",
    "com.google.Chrome",
    "org.mozilla.firefox",
    "com.microsoft.edgemac",
    "com.brave.Browser",
    "company.thebrowser.Browser",
    "com.chausar",
];
const BLOCKED_WORDS: &[&str] = &[
    "1password",
    "bitwarden",
    "lastpass",
    "dashlane",
    "keeper",
    "keepass",
    "keychain",
    "passwords",
    "authenticator",
    "bank",
    "paypal",
    "wise",
    "revolut",
    "zerodha",
    "kite",
    "groww",
    "upstox",
    "coinbase",
    "binance",
    "wazirx",
    "phonepe",
    "paytm",
    "gpay",
    "hdfc",
    "icici",
    "sbi",
    "kotak",
    "axis",
    "system settings",
    "system preferences",
    "security",
    "terminal",
    "chausar",
];

/// Why this app may never be controlled, if it may not.
pub fn blocked(app: &App) -> Option<String> {
    let id = app.bundle_id.as_deref().unwrap_or("").to_lowercase();
    if BLOCKED_IDS.iter().any(|b| id == b.to_lowercase() || id.starts_with(&format!("{}.", b.to_lowercase())))
    {
        return Some(format!(
            "{} is never controlled by Chausar: it holds passwords, money, security settings or web sign-ins.",
            app.name
        ));
    }
    let name = app.name.to_lowercase();
    let path = app.path.as_deref().unwrap_or("").to_lowercase();
    BLOCKED_WORDS
        .iter()
        .find(|w| {
            words(&name).iter().any(|n| n == *w)
                || name.contains(&format!("{w} "))
                || name == **w
                || path.contains(&format!("/{w}"))
        })
        .map(|_| {
            format!(
                "{} is never controlled by Chausar: it looks like a password, banking or security app.",
                app.name
            )
        })
}
fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

/// The key apps are allowed by.
pub fn key(app: &App) -> String {
    app.bundle_id.clone().or_else(|| app.path.clone()).unwrap_or_else(|| app.name.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn app(name: &str, id: Option<&str>) -> App {
        App { pid: 1, name: name.into(), bundle_id: id.map(str::to_string), path: None }
    }
    #[test]
    fn sensitive_apps_are_blocked() {
        assert!(blocked(&app("1Password 7", Some("com.agilebits.onepassword7"))).is_some());
        assert!(blocked(&app("System Settings", Some("com.apple.systempreferences"))).is_some());
        assert!(blocked(&app("HDFC Bank", None)).is_some());
        assert!(blocked(&app("Google Chrome", Some("com.google.Chrome"))).is_some());
        assert!(blocked(&app("TextEdit", Some("com.apple.TextEdit"))).is_none());
        assert!(blocked(&app("Numbers", Some("com.apple.iWork.Numbers"))).is_none());
        assert!(blocked(&app("Chausar Fixture", None)).is_some(), "Chausar's own windows are not driven");
        assert!(blocked(&app("Fixture Notes", None)).is_none());
    }
}
