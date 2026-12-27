//! How the shells, the interpreters and the package runners are read: which file or code they start.

use super::command::{Ground, Reading, Role};
use super::flags;
use super::words::Word;

impl Reading {
    /// Whether every word was understood.
    pub(super) fn shell(&mut self, base: &str, args: &[Word], g: &Ground) -> bool {
        let mut i = 0;
        while i < args.len() {
            let a = &args[i].text;
            if a == "-c" || (a.starts_with('-') && !a.starts_with("--") && a.contains('c')) {
                // The flags beside `c` in a bundle (`-lc`) are held to the same list.
                let other = a.chars().skip(1).filter(|c| *c != 'c').find(|c| {
                    flags::step(base, &[Word { text: format!("-{c}"), dynamic: false }], 0).is_err()
                });
                let before = (0..i).find_map(|k| flags::step(base, args, k).err());
                let bad = other.map(|c| format!("-{c}")).or(before);
                if let Some(code) = args.get(i + 1) {
                    self.child(|r| {
                        if let Some(f) = &bad {
                            r.lose(format!("`{f}`, which is not known to be harmless"));
                        }
                        r.scan(&code.text, g)
                    });
                }
                return true;
            }
            if a.starts_with('-') {
                match flags::step(base, args, i) {
                    Ok(next) => i = next,
                    Err(f) => {
                        self.note(format!(
                            "what `{base}` starts is not known: `{f}` is not a flag known to be harmless"
                        ));
                        return false;
                    }
                }
                continue;
            }
            self.name(Role::Script, a, g);
            return true;
        }
        true
    }

    /// Whether every word was understood.
    pub(super) fn interpreter(&mut self, base: &str, args: &[Word], g: &Ground) -> bool {
        let mut i = 0;
        while i < args.len() {
            let a = args[i].text.as_str();
            match a {
                "-c" | "-e" | "-E" | "-p" | "--eval" | "--print" => {
                    if let Some(code) = args.get(i + 1) {
                        self.code(&code.text);
                    }
                    self.note(format!("{base} runs code written on the command line"));
                    return true;
                }
                "-r" if matches!(base, "php") => {
                    if let Some(code) = args.get(i + 1) {
                        self.code(&code.text);
                    }
                    self.note(format!("{base} runs code written on the command line"));
                    return true;
                }
                "-m" => {
                    self.note(format!(
                        "{base} runs the module {}",
                        args.get(i + 1).map_or("", |w| w.text.as_str())
                    ));
                    return true;
                }
                "-f" | "--file" if matches!(base, "awk" | "gawk" | "sed") => {
                    if let Some(f) = args.get(i + 1) {
                        self.name(Role::Script, &f.text, g);
                    }
                    return true;
                }
                _ if a.starts_with('-') => match flags::step(base, args, i) {
                    Ok(next) => i = next,
                    Err(f) => {
                        self.note(format!(
                            "what `{base}` starts is not known: `{f}` is not a flag known to be harmless"
                        ));
                        return false;
                    }
                },
                _ if matches!(base, "awk" | "gawk" | "sed") => {
                    // The program text is the first word that is not a flag.
                    self.code(a);
                    return true;
                }
                _ => {
                    self.name(Role::Script, a, g);
                    return true;
                }
            }
        }
        true
    }

    pub(super) fn package(&mut self, base: &str, args: &[Word], g: &Ground) {
        let sub: Vec<&str> = args.iter().map(|a| a.text.as_str()).filter(|a| !a.starts_with('-')).collect();
        let name = match sub.as_slice() {
            ["run" | "run-script", n, ..] => Some(*n),
            [n @ ("test" | "start" | "stop" | "build" | "restart" | "t"), ..] => {
                Some(if *n == "t" { "test" } else { *n })
            }
            [n, ..] if base != "npm" && !matches!(*n, "install" | "add" | "i" | "ci" | "remove" | "init") => {
                Some(*n)
            }
            _ => None,
        };
        if matches!(sub.first(), Some(&"install" | &"i" | &"ci" | &"add")) {
            self.note(format!("{base} install can run the install scripts of what it brings in"));
        }
        let Some(name) = name else {
            if let Some(first) = sub.first()
                && !matches!(
                    *first,
                    "install"
                        | "i"
                        | "ci"
                        | "add"
                        | "ls"
                        | "list"
                        | "help"
                        | "view"
                        | "info"
                        | "outdated"
                        | "audit"
                        | "version"
                )
            {
                self.note(format!("what `{base} {first}` starts is not known"));
            }
            return;
        };
        let Some(pj) = self.name(Role::Script, "package.json", g) else { return };
        let Some(text) = pj.text else { return };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { return };
        for n in [format!("pre{name}"), name.to_string(), format!("post{name}")] {
            if let Some(line) = v["scripts"][n.as_str()].as_str() {
                self.child(|r| r.scan(line, g));
            }
        }
    }
}
