//! Drive the real supervisor gate, engine command line and dialog routing.
//! Only the native button clicks and the bundled executable are stand-ins.
use super::dialog::{Prompt, review};
use super::*;
use crate::startup::Launch;
use Answer::{Cancel, First, Second};
use std::fs;
use std::os::unix::fs::PermissionsExt;

struct Fixture(Engine);

impl Fixture {
    fn new() -> Self {
        let mut e = Engine::new();
        e.home = std::env::temp_dir().join(format!("recovery fixture {}", uuid::Uuid::new_v4()));
        fs::create_dir(&e.home).unwrap();
        e.bin = e.home.join("sidecar");
        fs::write(e.home.join("chausar.sqlite"), "private damaged content").unwrap();
        fs::write(
            &e.bin,
            r#"#!/bin/sh
if [ "$1" = --version ]; then echo "chausar test"; exit 0; fi
[ "$1" = --home ] && [ "$2/sidecar" = "$0" ] && cd "$2" || exit 1
shift 2
echo "$*" >> commands
echo 'private diagnostic' >&2
case "$1" in
  status)
    if [ -f foreign ]; then
      echo '{"running":true,"engine":{"home":"foreign","url":"private","pid":12,"version":"test"}}'
    else
      echo '{"running":false}'
    fi ;;
  start) if [ -f other ]; then exit 1; fi; exit 4 ;;
  database-check)
    if [ -f busy ]; then exit 3; fi
    if [ -f healthy ]; then exit 0; fi
    exit 4 ;;
  database-review)
    if [ -f invalid ]; then echo '{"when":"private"}'; exit 0; fi
    if [ -f wrong ]; then exit 12; fi
    tag=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
    case "$2" in
      --fresh) echo '{"review":"'"$tag"'"}' ;;
      --before) [ "$3" = 200 ] || exit 8
        echo '{"at":100,"when":"2026-06-01 15:30:00","files":2,"skipped":false,"review":"'"$tag"'"}' ;;
      *) echo '{"at":200,"when":"2026-06-02 09:00:00","files":3,"skipped":true,"review":"'"$tag"'"}' ;;
    esac ;;
  database-replace)
    if [ -f fail ]; then exit 9; fi
    [ "$2" = --review ] || exit 1
    [ "$4 $5" = "--backup 100" ] || [ "$4" = --fresh ] || exit 1
    echo 'restored' > chausar.sqlite ;;
  *) exit 1 ;;
esac
"#,
        )
        .unwrap();
        fs::set_permissions(&e.bin, fs::Permissions::from_mode(0o700)).unwrap();
        Self(e)
    }

    fn commands(&self) -> String {
        fs::read_to_string(self.0.home.join("commands")).unwrap_or_default()
    }

    fn run(&self, answers: &[Answer], act: impl Fn(usize)) -> (Option<bool>, Vec<String>) {
        let mut shown = vec![];
        let result = review(&self.0, Snapshot::read(&self.0.home), false, false, |prompt| {
            let index = shown.len();
            let message = match prompt {
                Prompt::Choose(d) => d.message.to_string(),
                Prompt::Copy(_, message) => message,
                Prompt::Retry(_, message) | Prompt::Error(_, message) => message.to_string(),
            };
            assert!(!message.contains("private"));
            shown.push(message);
            act(index);
            answers[index]
        });
        assert_eq!(answers.len(), shown.len());
        (result, shown)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0.home).unwrap();
    }
}

#[test]
fn mac_choices_preserve_the_target_through_retry_another_failure_and_older_backup() {
    let f = Fixture::new();
    let phase = Mutex::new(Phase::default());
    let mut launch = Launch::Open(Some("intended-page".into()));
    let ensure = || f.0.ensure();
    assert!(matches!(launch.route(poll(&phase, ensure)), Err(Problem::Damaged)));
    assert!(phase.lock().unwrap().begin(false).is_some());
    let (retry, messages) = f.run(&[Second, First], |_| {});
    assert_eq!(retry, Some(true));
    assert!(messages[1].contains("खराबी"));
    *phase.lock().unwrap() = Phase::Retrying(retry.unwrap());
    fs::write(f.0.home.join("other"), "").unwrap();
    assert!(matches!(launch.route(poll(&phase, ensure)), Err(Problem::Damaged)));
    let Some(Phase::Retrying(preferred)) = phase.lock().unwrap().begin(false) else { panic!() };
    let mut answers = [First, Second, First, Second, First, Second].into_iter();
    let mut messages = vec![];
    let result = review(&f.0, Snapshot::read(&f.0.home), preferred, true, |prompt| {
        assert!(matches!(poll(&phase, || panic!("services paused")), Ok(None)));
        match prompt {
            Prompt::Choose(d) => messages.push(d.message.to_string()),
            Prompt::Copy(d, message) => {
                if messages.len() == 5 {
                    assert_eq!(d.second, "अब बहाल करें");
                }
                messages.push(message);
            }
            _ => panic!("unexpected prompt"),
        }
        answers.next().unwrap()
    });
    assert_eq!(result, Some(true));
    assert!(messages[0].contains("अभी भी"));
    assert!(messages[3].contains("2026-06-02") && messages[3].contains("पुष्टि"));
    for message in &messages[4..] {
        assert!(message.contains("2026-06-01") && message.contains("(2)"));
    }
    assert!(messages[5].contains("सभी स्थानीय"));
    let commands = f.commands();
    assert!(commands.contains("database-review --before 200"));
    assert!(commands.ends_with("--backup 100\n"));
    assert_eq!(commands.matches("database-replace").count(), 1);
    assert!(!commands.contains("--latest"));
    *phase.lock().unwrap() = Phase::Retrying(true);
    let attached =
        || Ok(Some(Conn { url: String::new(), token: String::new(), version: "test".into(), pid: 1 }));
    let Ok(Some((target, _))) = launch.route(poll(&phase, attached)) else { panic!() };
    assert!(matches!(*phase.lock().unwrap(), Phase::Running));
    assert_eq!(target, Launch::Open(Some("intended-page".into())));
    assert_eq!(launch, Launch::Relink);
}

#[test]
fn cancelled_or_changed_choices_and_stop_never_replace_or_restart() {
    for (answers, change, stop) in [
        (vec![Cancel], false, false),
        (vec![First, Second, First, Cancel, Cancel], false, false),
        (vec![First, Second, First, First, Cancel, Cancel], false, false),
        (vec![First, Second, Second, First, Cancel], false, false),
        (vec![First, Second, First, First, Second, Cancel], true, false),
        (vec![First, Second, First, First, Second], false, true),
    ] {
        let f = Fixture::new();
        let (result, messages) = f.run(&answers, |i| {
            if i == 4 && change {
                fs::write(f.0.home.join("chausar.sqlite-wal"), "new changes").unwrap();
            }
            if i == 4 && stop {
                f.0.disconnect();
            }
        });
        assert_eq!(result, None);
        if change {
            assert!(messages.last().unwrap().contains("changed"));
        }
        assert_eq!(f.0.stopping.load(Ordering::SeqCst), stop);
        let phase = Mutex::new(Phase::Later(Snapshot::read(&f.0.home)));
        assert!(matches!(poll(&phase, || panic!("paused")), Ok(None)));
        assert!(phase.lock().unwrap().begin(true).is_some());
        assert!(phase.lock().unwrap().begin(true).is_none());
        assert!(!f.commands().contains("database-replace"));
        assert!(!f.commands().contains("start"));
        assert_eq!(fs::read(f.0.home.join("chausar.sqlite")).unwrap(), b"private damaged content");
    }
}

#[test]
fn busy_interrupted_and_wrong_profile_have_no_implicit_restore() {
    for (flag, answers, expected) in [
        ("busy", vec![First, First, Cancel], "in use"),
        ("restoring.json", vec![First, Cancel], "partway"),
        ("invalid", vec![First, Second, First, Cancel, Cancel], "disk space"),
        ("wrong", vec![First, Second, First, Cancel, Cancel], "profile"),
    ] {
        let f = Fixture::new();
        fs::write(f.0.home.join(flag), "").unwrap();
        if flag == "restoring.json" {
            fs::remove_file(f.0.home.join("chausar.sqlite")).unwrap();
        }
        let (result, messages) = f.run(&answers, |_| {});
        assert_eq!(result, None);
        assert!(messages.iter().any(|m| m.contains(expected)));
        assert!(!f.commands().contains("database-replace"));
        if flag == "restoring.json" {
            assert_eq!(f.run(&[First, First], |_| {}).0, Some(false));
            assert!(f.commands().is_empty());
        }
    }
}

#[test]
fn second_failed_restore_requires_another_confirmation_and_never_falls_back_to_empty() {
    let f = Fixture::new();
    fs::write(f.0.home.join("fail"), "").unwrap();
    let (result, messages) = f.run(
        &[First, Second, First, First, Second, Cancel, Second, First, First, Second, Cancel, Cancel],
        |_| {},
    );
    assert_eq!(result, None);
    assert_eq!(messages.iter().filter(|m| m.contains("disk space")).count(), 2);
    assert_eq!(messages.iter().filter(|m| m.contains("Replace all")).count(), 2);
    assert_eq!(f.commands().matches("database-replace").count(), 2);
    assert!(!f.commands().contains("--fresh"));
    assert!(f.0.connection().is_none());
}

#[test]
fn a_foreign_home_cannot_take_over_the_launch() {
    let f = Fixture::new();
    fs::write(f.0.home.join("foreign"), "").unwrap();
    fs::write(f.0.home.join("owner.token"), "fixture").unwrap();
    assert!(matches!(f.0.ensure(), Err(Problem::Damaged)));
    assert!(f.0.connection().is_none());
    assert!(!f.commands().contains("stop"));
}

#[test]
fn only_explicit_confirmation_can_request_empty_data() {
    let f = Fixture::new();
    let (result, messages) = f.run(&[First, Second, Second, Second], |_| {});
    assert_eq!(result, Some(false));
    assert!(messages.last().unwrap().contains("all local workspaces"));
    let commands = f.commands();
    assert!(commands.contains("database-review --fresh"));
    assert!(commands.ends_with("--fresh\n"));
    assert_eq!(commands.matches("database-replace").count(), 1);
    assert!(!commands.contains("--backup"));
}
