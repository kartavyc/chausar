//! Recovery is a single fresh launch with --software-rendering. Never take
//! switches from deep links, a running instance, web content or a saved file.
use std::ffi::OsStr;
#[cfg(any(windows, target_os = "linux", test))]
use std::ffi::OsString;
use std::process::Command;

pub fn external(program: impl AsRef<OsStr>) -> Command {
    let command = Command::new(program);
    #[cfg(target_os = "linux")]
    let command =
        linux::outside_session(command, std::env::args_os().skip(1), std::env::var_os(linux::COMPOSITING));
    command
}

#[cfg(any(windows, target_os = "linux", test))]
const REQUEST: &str = "--software-rendering";

#[cfg(any(windows, target_os = "linux", test))]
fn requested(mut args: impl Iterator<Item = OsString>) -> bool {
    args.next().is_some_and(|arg| arg == REQUEST) && args.next().is_none()
}

#[cfg(any(windows, test))]
pub fn webview2(args: impl Iterator<Item = OsString>) -> Option<&'static str> {
    // additional_browser_args replaces Wry 0.58's defaults, including the
    // autoplay policy. Keep them identical for every view sharing a profile.
    requested(args).then_some(concat!(
        "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection ",
        "--autoplay-policy=no-user-gesture-required --disable-gpu"
    ))
}

// This reports what the shell requested, never a claim about the actual GPU.
// The page receives just a boolean so recovery can stay still from first paint.
pub fn recovery() -> bool {
    #[cfg(windows)]
    {
        webview2(std::env::args_os().skip(1)).is_some()
    }
    #[cfg(target_os = "linux")]
    {
        linux::session(std::env::args_os().skip(1), std::env::var_os(linux::COMPOSITING).as_deref())
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    false
}

#[cfg(any(windows, target_os = "linux"))]
pub fn help() -> &'static str {
    if recovery() {
        return "Chausar requested software rendering for this session. Quit Chausar from the tray and open it normally to undo this.\n\nचौसर ने इस बार सॉफ़्टवेयर रेंडरिंग का अनुरोध किया है। इसे हटाने के लिए ट्रे से चौसर बंद करें और फिर सामान्य रूप से खोलें।";
    }
    #[cfg(target_os = "linux")]
    if let Some(reason) =
        linux::unavailable(std::env::args_os().skip(1), std::env::var_os(linux::COMPOSITING).is_some())
    {
        return reason;
    }
    "If the window is blank or flickers, quit Chausar from the tray. In a terminal, run the desktop app with --software-rendering as its only argument. Open normally next time to undo this.\n\nअगर विंडो खाली है या झिलमिलाती है, तो ट्रे से चौसर बंद करें। टर्मिनल में डेस्कटॉप ऐप को सिर्फ़ --software-rendering विकल्प के साथ चलाएँ। इसे हटाने के लिए अगली बार सामान्य रूप से खोलें।"
}

#[cfg(any(target_os = "linux", test))]
pub mod linux {
    use super::*;

    pub(super) const COMPOSITING: &str = "WEBKIT_DISABLE_COMPOSITING_MODE";
    const SESSION: &str = "--chausar-webkit-software-session";

    // WebKitGTK reads this before any window can intervene. Replace this
    // process once, without mutating the environment of a threaded program.
    // /proc/self/exe pins the running executable even during an update.
    fn relaunch(args: impl Iterator<Item = OsString>, existing: Option<OsString>) -> Option<Command> {
        if !requested(args) || existing.is_some() {
            return None;
        }
        let mut command = Command::new("/proc/self/exe");
        command.arg(SESSION).env(COMPOSITING, "1");
        Some(command)
    }

    #[cfg(target_os = "linux")]
    pub fn prepare() {
        use std::io::Write;
        use std::os::unix::process::CommandExt;
        if let Some(mut command) = relaunch(std::env::args_os().skip(1), std::env::var_os(COMPOSITING)) {
            let _ = command.exec();
            let _ = writeln!(std::io::stderr(), "desktop_startup webkit_reexec=failed");
        }
    }

    pub(super) fn session(args: impl Iterator<Item = OsString>, value: Option<&OsStr>) -> bool {
        args.eq([SESSION]) && value == Some(OsStr::new("1"))
    }

    // A successful prepare replaces REQUEST with SESSION. A remaining request
    // means the override was skipped or the process replacement failed.
    pub(super) fn unavailable(
        args: impl Iterator<Item = OsString>,
        configured: bool,
    ) -> Option<&'static str> {
        if configured {
            Some(
                "WEBKIT_DISABLE_COMPOSITING_MODE is already set. Chausar leaves that setting unchanged.\n\nWEBKIT_DISABLE_COMPOSITING_MODE पहले से सेट है। चौसर इस सेटिंग को नहीं बदलता।",
            )
        } else if requested(args) {
            Some(
                "Chausar could not apply the graphics option. Quit from the tray and open normally.\n\nचौसर ग्राफ़िक्स विकल्प लागू नहीं कर सका। ट्रे से बंद करें और सामान्य रूप से खोलें।",
            )
        } else {
            None
        }
    }

    // The engine can outlive this launch and start other apps. Keep our
    // WebKit override away from it and from external tools and URL handlers.
    pub(super) fn outside_session(
        mut command: Command,
        args: impl Iterator<Item = OsString>,
        value: Option<OsString>,
    ) -> Command {
        if session(args, value.as_deref()) {
            command.env_remove(COMPOSITING);
        }
        command
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn recovery_needs_both_the_private_session_and_the_webkit_override() {
            let args = |arg: &str| [OsString::from(arg)].into_iter();
            let enabled = Some(OsStr::new("1"));
            assert!(session(args(SESSION), enabled));
            assert!(!session(args(SESSION), None));
            assert!(!session(args(SESSION), Some(OsStr::new("0"))));
            assert!(!session(args(REQUEST), enabled));
            assert!(!session([SESSION, REQUEST].into_iter().map(OsString::from), enabled));
            assert!(unavailable(std::iter::empty(), false).is_none());
            assert!(unavailable(args(REQUEST), true).unwrap().contains(COMPOSITING));
            assert!(unavailable(args(REQUEST), false).unwrap().contains("could not apply"));
        }

        #[test]
        fn only_our_override_is_removed_from_external_commands() {
            for (arg, value, remove) in
                [(SESSION, "1", true), (SESSION, "0", false), (REQUEST, "1", false), ("other", "1", false)]
            {
                let mut command = Command::new("synthetic-engine");
                command.env("UNRELATED", "unchanged");
                let child = outside_session(command, [OsString::from(arg)].into_iter(), Some(value.into()));
                let vars: Vec<_> = child.get_envs().collect();
                assert!(vars.contains(&(OsStr::new("UNRELATED"), Some(OsStr::new("unchanged")))));
                assert_eq!(vars.contains(&(OsStr::new(COMPOSITING), None)), remove);
            }
        }

        #[test]
        fn webkit_reexec_is_bounded_and_preserves_an_existing_choice() {
            let request = || [OsString::from(REQUEST)].into_iter();
            for existing in ["", "0", "1"] {
                assert!(relaunch(request(), Some(existing.into())).is_none());
            }
            let command = relaunch(request(), None).unwrap();
            assert_eq!(command.get_program(), "/proc/self/exe");
            assert!(command.get_args().eq([SESSION]));
            assert!(command.get_envs().eq([(OsStr::new(COMPOSITING), Some(OsStr::new("1")))]));
            assert!(relaunch(command.get_args().map(OsString::from), None).is_none());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(any(windows, target_os = "linux")))]
    #[test]
    fn unsupported_platforms_never_advertise_a_recovery_session() {
        assert!(!recovery());
    }

    #[test]
    fn only_a_standalone_switch_can_request_recovery() {
        for args in [
            vec![],
            vec!["chausar://open/?--software-rendering"],
            vec!["--software-rendering=--no-sandbox"],
            vec![REQUEST, "--remote-debugging-port=9100"],
            vec![REQUEST, REQUEST],
            vec!["--", REQUEST],
        ] {
            assert!(!requested(args.into_iter().map(OsString::from)));
        }
    }

    #[test]
    fn recovery_adds_only_gpu_disable_to_the_bundled_webview2_defaults() {
        assert_eq!(webview2(std::iter::empty()), None);
        assert_eq!(
            webview2([OsString::from(REQUEST)].into_iter()),
            Some(
                "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --autoplay-policy=no-user-gesture-required --disable-gpu"
            )
        );
    }
}
