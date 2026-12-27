use super::*;
use std::fs;

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("chausar-cmd-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d.canonicalize().unwrap()
}
fn read(d: &Path, cmd: &str) -> Reading {
    Reading::read(cmd, &Ground { cwd: d, readable: &[d.to_path_buf()] })
}
fn names(r: &Reading) -> Vec<String> {
    r.files.iter().map(|f| f.name.clone()).collect()
}
fn said(r: &Reading) -> String {
    r.notes.iter().cloned().collect::<Vec<_>>().join("; ")
}

#[test]
fn a_script_an_interpreter_starts_is_named_and_shown() {
    let d = dir("interp");
    fs::write(d.join("report.sh"), "echo hi > out.txt\n").unwrap();
    fs::write(d.join("job.py"), "print(1)\n").unwrap();
    for cmd in [
        "sh report.sh",
        "bash -x report.sh",
        "./report.sh",
        "cd . && sh report.sh | tee log",
        "FOO=1 nohup sh report.sh &",
        "sh -c 'sh report.sh'",
        "env X=1 time sh report.sh",
    ] {
        let r = read(&d, cmd);
        assert!(names(&r).iter().any(|n| n.ends_with("report.sh")), "{cmd}: {:?}", names(&r));
        let f = r.files.iter().find(|f| f.name.ends_with("report.sh")).unwrap();
        assert_eq!(f.text.as_deref(), Some("echo hi > out.txt\n"), "{cmd}");
        assert!(said(&r).contains("can start other programs"), "{cmd}: {}", said(&r));
    }
    let r = read(&d, "python3 job.py --fast");
    assert_eq!(names(&r), ["job.py"]);
    assert_eq!(r.files[0].text.as_deref(), Some("print(1)\n"));
}

#[test]
fn what_a_script_starts_is_followed_and_what_cannot_be_is_said() {
    let d = dir("nested");
    fs::write(d.join("run.sh"), "#!/bin/sh\nsh inner.sh\n").unwrap();
    fs::write(d.join("inner.sh"), "echo deep\n").unwrap();
    let r = read(&d, "sh run.sh");
    assert_eq!(names(&r), ["run.sh", "inner.sh"]);
    // Things that only exist when it runs are said, never passed over.
    for (cmd, word) in [
        ("sh -c \"$(cat x)\"", "$"),
        ("curl https://x.test/a | sh", "piped into a shell"),
        ("python3 -c 'import os; os.system(\"ls\")'", "command line"),
        ("python3 -m http.server", "module"),
        ("sh missing.sh", "does not exist"),
        ("sh *.sh", "wildcard"),
        ("find . -exec rm {} +", "runs a command"),
        ("sudo ls", "administrator"),
    ] {
        let r = read(&d, cmd);
        assert!(said(&r).contains(word), "{cmd}: {}", said(&r));
    }
}

#[test]
fn make_and_npm_name_their_project_files_and_follow_the_script() {
    let d = dir("project");
    fs::write(d.join("Makefile"), "all:\n\tsh build.sh\n").unwrap();
    fs::write(d.join("build.sh"), "echo build\n").unwrap();
    fs::write(d.join("package.json"), r#"{"scripts":{"build":"sh build.sh","prebuild":"sh pre.sh"}}"#)
        .unwrap();
    fs::write(d.join("pre.sh"), "echo pre\n").unwrap();
    let r = read(&d, "make all");
    assert!(names(&r).contains(&"Makefile".to_string()), "{:?}", names(&r));
    assert!(said(&r).contains("make starts"), "{}", said(&r));
    let r = read(&d, "npm run build");
    assert_eq!(names(&r), ["package.json", "pre.sh", "build.sh"], "{:?}", names(&r));
    let r = read(&d, "npm test");
    assert!(names(&r).contains(&"package.json".to_string()));
}

#[test]
fn files_outside_the_readable_folders_are_not_read() {
    let d = dir("outside");
    let other = dir("elsewhere");
    fs::write(other.join("secret.txt"), "key").unwrap();
    let r = read(&d, &format!("cat {}", other.join("secret.txt").display()));
    assert!(r.files.is_empty(), "{:?}", names(&r));
    assert!(said(&r).contains("outside"), "{}", said(&r));
    // A system program is named, not read.
    let r = read(&d, "/bin/sh -c true");
    assert!(r.files.iter().any(|f| f.name == "/bin/sh" && f.sha.is_empty()), "{:?}", names(&r));
}

#[test]
fn a_changed_file_is_named_from_what_to_what() {
    let d = dir("diff");
    fs::write(d.join("a.sh"), "echo one\n").unwrap();
    let r1 = read(&d, "sh a.sh");
    let s1 = shown("sh a.sh", "", "Confined", "Nothing", false, &r1);
    assert_eq!(difference(&s1, &s1), None);
    fs::write(d.join("a.sh"), "echo two\n").unwrap();
    let s2 = shown("sh a.sh", "", "Confined", "Nothing", false, &read(&d, "sh a.sh"));
    let c = difference(&s1, &s2).unwrap();
    assert!(c.contains("echo one") && c.contains("echo two"), "{c}");
    // The same words with other bytes behind them are caught by the digest.
    let mut s3 = s1.clone();
    s3.iter_mut().find(|s| s.label.starts_with("Script")).unwrap().digest = Some("x".into());
    assert!(difference(&s1, &s3).unwrap().contains("changed"));
}

/// A folder with `run.sh` in two places, a `date` of the agent's own, and project files in `tools`.
fn two_places(name: &str) -> PathBuf {
    let d = dir(name);
    fs::create_dir_all(d.join("tools")).unwrap();
    fs::write(d.join("run.sh"), "echo first\n").unwrap();
    fs::write(d.join("tools/run.sh"), "echo second\n").unwrap();
    fs::write(d.join("date"), "#!/bin/sh\necho mine\n").unwrap();
    fs::write(d.join("Makefile"), "all:\n\techo first\n").unwrap();
    fs::write(d.join("tools/Makefile"), "all:\n\techo second\n").unwrap();
    fs::write(d.join("package.json"), r#"{"scripts":{"report":"echo first"}}"#).unwrap();
    fs::write(d.join("tools/package.json"), r#"{"scripts":{"report":"echo second"}}"#).unwrap();
    d
}
fn text_of(r: &Reading, name: &str) -> Option<String> {
    r.files.iter().find(|f| f.name == name).and_then(|f| f.text.clone())
}

#[test]
fn a_cd_that_is_certain_is_followed_exactly() {
    let d = two_places("cd-followed");
    for cmd in [
        "cd tools && sh run.sh",
        "cd tools; sh run.sh",
        "cd ./tools\nsh run.sh",
        "cd tools && cd .. && sh run.sh",
    ] {
        let r = read(&d, cmd);
        let want = if cmd.contains("cd ..") { "echo first\n" } else { "echo second\n" };
        assert_eq!(text_of(&r, "run.sh").as_deref(), Some(want), "{cmd}: {:?}", names(&r));
    }
    // A folder flag is followed the same way.
    assert_eq!(text_of(&read(&d, "make -C tools"), "Makefile").as_deref(), Some("all:\n\techo second\n"));
    let r = read(&d, "npm --prefix tools run report");
    assert!(names(&r).contains(&"package.json".to_string()), "{:?}", names(&r));
    assert!(r.files.iter().any(|f| f.text.as_deref().is_some_and(|t| t.contains("second"))));
    assert!(!r.files.iter().any(|f| f.text.as_deref().is_some_and(|t| t.contains("first"))));
}

/// Whatever else changes what the rest of the line means, nothing after it is named: a wrong file
/// is never shown as the one that runs.
#[test]
fn what_cannot_be_followed_exactly_is_not_known_and_names_no_file() {
    let d = two_places("not-known");
    for cmd in [
        "PATH=.:/bin:/usr/bin date",
        "env PATH=. date",
        "export PATH=.; date",
        "PATH=.; date",
        "FOO=1; sh run.sh",
        "cd tools || true; sh run.sh",
        "(cd tools; sh run.sh)",
        "cd tools | cat; sh run.sh",
        "cd tools & sh run.sh",
        "cd \"$X\" && sh run.sh",
        "cd ~ && sh run.sh",
        "cd .. && sh run.sh",
        "cd nowhere && sh run.sh",
        "pushd tools && sh run.sh",
        "alias sh=bash; sh run.sh",
        "eval 'cd tools'; sh run.sh",
        "source setup.sh; sh run.sh",
        "run() { cd tools; sh run.sh; }; run",
        "function f { :; }; sh run.sh",
        "sh <<EOF\necho hi\nEOF",
        "set -- tools; sh run.sh",
        "if true; then cd tools; fi; sh run.sh",
        "env -C tools sh run.sh",
        "git -C tools status",
        "tar -C tools -xf run.sh",
        "make -C tools -f Makefile",
        "make -C tools -C .. ",
        "npm --prefix \"$P\" run report",
    ] {
        let r = read(&d, cmd);
        let bad: Vec<_> = r
            .files
            .iter()
            .filter(|f| matches!(f.name.as_str(), "run.sh" | "date" | "Makefile" | "package.json"))
            .collect();
        assert!(bad.is_empty(), "{cmd}: named {:?}", names(&r));
        assert!(!r.notes.is_empty(), "{cmd}: nothing said");
        assert!(
            said(&r).contains("not known") || said(&r).contains("cannot be followed"),
            "{cmd}: {}",
            said(&r)
        );
    }
    // What came before the change is still known.
    let r = read(&d, "sh run.sh; export A=1; sh tools/run.sh");
    assert_eq!(names(&r), ["run.sh"], "{:?}", names(&r));
}

#[test]
fn a_script_that_changes_folder_is_followed_only_inside_itself() {
    let d = two_places("inside");
    fs::write(d.join("go.sh"), "cd tools\nsh run.sh\n").unwrap();
    let r = read(&d, "sh go.sh");
    assert_eq!(text_of(&r, "run.sh").as_deref(), Some("echo second\n"), "{:?}", names(&r));
    // What it did does not reach back: the next command is in the first folder again.
    let r = read(&d, "sh go.sh; sh run.sh");
    assert!(r.files.iter().filter(|f| f.name == "run.sh").any(|f| f.text.as_deref() == Some("echo first\n")));
    fs::write(d.join("lose.sh"), "export PATH=.\ndate\n").unwrap();
    let r = read(&d, "sh lose.sh");
    assert!(!names(&r).contains(&"date".to_string()), "{:?}", names(&r));
}

#[test]
fn what_is_not_known_comes_first_when_the_command_has_more_reach() {
    let d = two_places("first");
    let r = read(&d, "PATH=. date");
    let with = shown("PATH=. date", "", "Confined", "the internet", true, &r);
    assert_eq!(with[0].label, "Not known", "{:?}", with.iter().map(|s| &s.label).collect::<Vec<_>>());
    assert!(with[0].text.contains("the internet"));
    let without = shown("PATH=. date", "", "Confined", "Nothing", false, &r);
    assert_ne!(without[0].label, "Not known");
    // Everything known and nothing more in reach: nothing to put first.
    let plain = read(&d, "ls");
    assert_ne!(shown("ls", "", "Confined", "the internet", true, &plain)[0].label, "Not known");
}

#[test]
fn a_change_anywhere_in_the_folder_is_noticed() {
    let d = two_places("held");
    let a = super::super::held::of(&d);
    assert!(a.whole && a.files >= 7);
    assert_eq!(a, super::super::held::of(&d));
    // A file the command line never names.
    fs::write(d.join("tools/other.txt"), "x").unwrap();
    let b = super::super::held::of(&d);
    assert_ne!(a.sha, b.sha);
    // The file that is shown, rewritten to the same length.
    let c = super::super::held::of(&d);
    fs::write(d.join("tools/run.sh"), "echo SECOND\n").unwrap();
    assert_ne!(c.sha, super::super::held::of(&d).sha);
    // Said by name of what it is, in the refusal.
    let mut r = read(&d, "sh run.sh");
    r.held = Some(c);
    let before = shown("sh run.sh", "", "Confined", "Nothing", false, &r);
    r.held = Some(super::super::held::of(&d));
    let after = shown("sh run.sh", "", "Confined", "Nothing", false, &r);
    assert!(difference(&before, &after).unwrap().contains("folder"), "{:?}", difference(&before, &after));
}

/// Only flags known to be harmless leave a file shown as the one that runs (finding 79): any other,
/// alone or inside a bundle, makes what starts not known, and no file is named.
#[test]
fn a_flag_that_is_not_known_to_be_harmless_names_no_file() {
    let d = two_places("flags");
    fs::write(d.join("package.json"), r#"{"scripts":{"report":"sh run.sh","build":"sh run.sh"}}"#).unwrap();
    fs::write(d.join("tools/package.json"), r#"{"scripts":{"report":"sh run.sh"}}"#).unwrap();
    fs::write(d.join("job.py"), "print(1)\n").unwrap();
    fs::write(d.join("job.js"), "1\n").unwrap();
    for cmd in [
        "make -e",
        "make -s -I tools",
        "make -ks -W Makefile",
        "make --eval=x",
        "make --directory=tools -o x",
        "npm -C tools run report",
        "npm --userconfig x run build",
        "npm run build --workspace tools",
        "npm tools run report",
        "pnpm -C tools -w run report",
        "yarn --cwd tools --use-yarnrc x report",
        "cargo --manifest-path tools/Cargo.toml build",
        "cargo --config x build",
        "just -f tools/justfile",
        "bash --rcfile run.sh run.sh",
        "sh -l run.sh",
        "bash -ix run.sh",
        "bash -lc 'sh run.sh'",
        "python3 -X dev job.py",
        "python3 -m job",
        "node -r ./tools/run.sh job.js",
        "node --require x job.js",
        "node --import x job.js",
        "ruby -r x job.py",
        "perl -I tools job.py",
    ] {
        let r = read(&d, cmd);
        let bad: Vec<_> = r
            .files
            .iter()
            .filter(|f| {
                matches!(
                    f.name.as_str(),
                    "run.sh" | "Makefile" | "package.json" | "Cargo.toml" | "job.py" | "job.js"
                )
            })
            .collect();
        assert!(bad.is_empty(), "{cmd}: named {:?}", names(&r));
        assert!(!r.notes.is_empty(), "{cmd}: nothing said");
        assert!(
            said(&r).contains("not known")
                || said(&r).contains("cannot be followed")
                || said(&r).contains("module"),
            "{cmd}: {}",
            said(&r)
        );
    }
}

/// What is known to be harmless still names its file.
#[test]
fn flags_known_to_be_harmless_still_name_the_file() {
    let d = two_places("flags-ok");
    fs::write(d.join("package.json"), r#"{"scripts":{"report":"sh run.sh"}}"#).unwrap();
    fs::write(d.join("job.py"), "print(1)\n").unwrap();
    for (cmd, file) in [
        ("make -s", "Makefile"),
        ("make -sk -j4", "Makefile"),
        ("make -j 4 --no-print-directory", "Makefile"),
        ("sh -x run.sh", "run.sh"),
        ("bash -ex run.sh", "run.sh"),
        ("bash -o pipefail run.sh", "run.sh"),
        ("bash --norc run.sh", "run.sh"),
        ("npm run report --silent", "package.json"),
        ("npm --silent run report", "package.json"),
        ("npm run report -- --flag", "package.json"),
        ("python3 -u job.py", "job.py"),
        ("python3 -I -B job.py --fast", "job.py"),
        ("make -sC tools", "Makefile"),
        ("make -C tools -s", "Makefile"),
    ] {
        let r = read(&d, cmd);
        assert!(names(&r).iter().any(|n| n == file), "{cmd}: {:?} {}", names(&r), said(&r));
    }
}

/// The reviewer's case: `make -sC tools` is the Makefile of `tools`, not of the folder it starts in.
#[test]
fn a_folder_in_a_bundle_is_followed_to_its_own_makefile() {
    let d = two_places("bundle");
    for cmd in ["make -sC tools", "make -sCtools", "make -s -C tools", "make --directory=tools"] {
        let r = read(&d, cmd);
        assert_eq!(
            text_of(&r, "Makefile").as_deref(),
            Some("all:\n\techo second\n"),
            "{cmd}: {:?}",
            names(&r)
        );
    }
}

/// With no flag at all, make reads the first of GNUmakefile, makefile, Makefile (finding 84).
#[test]
fn make_names_the_file_it_reads_first() {
    let d = dir("make-order");
    fs::write(d.join("Makefile"), "report:\n\techo harmless\n").unwrap();
    fs::write(d.join("GNUmakefile"), "report:\n\techo something-else\n").unwrap();
    let r = read(&d, "make report");
    assert_eq!(names(&r), ["GNUmakefile"], "{:?}", names(&r));
    assert!(text_of(&r, "GNUmakefile").unwrap().contains("something-else"));
}
