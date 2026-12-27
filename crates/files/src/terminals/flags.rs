//! The flags of a program that are known to be harmless, and nothing else (safety finding 79). A
//! line is read as the file it names only when every word on it was understood: a flag that is not
//! on the list, alone or inside a bundle like `-sC`, may change which file runs (`make -sC tools`),
//! so what starts is then said not to be known. The list names what is harmless, never what is
//! dangerous.

use super::words::Word;

/// What a flag does to the rest of the line.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Changes nothing about which file runs.
    Plain,
    /// Takes a value that changes nothing about which file runs.
    Value,
    /// A number that may follow, as in `-j4` or `-j 4`.
    Number,
    /// A folder the program works in.
    Dir,
    /// A file the program reads in place of its usual one.
    File,
}

struct Spec {
    short: &'static [(char, Kind)],
    long: &'static [(&'static str, Kind)],
}

use Kind::*;

const MAKE: Spec = Spec {
    short: &[
        ('s', Plain),
        ('k', Plain),
        ('n', Plain),
        ('B', Plain),
        ('w', Plain),
        ('j', Number),
        ('C', Dir),
        ('f', File),
    ],
    long: &[
        ("--silent", Plain),
        ("--quiet", Plain),
        ("--keep-going", Plain),
        ("--dry-run", Plain),
        ("--no-print-directory", Plain),
        ("--print-directory", Plain),
        ("--always-make", Plain),
        ("--jobs", Number),
        ("--directory", Dir),
        ("--file", File),
        ("--makefile", File),
    ],
};
const NPM: Spec = Spec {
    short: &[('s', Plain), ('q', Plain)],
    long: &[
        ("--silent", Plain),
        ("--quiet", Plain),
        ("--no-color", Plain),
        ("--color", Plain),
        ("--if-present", Plain),
        ("--ignore-scripts", Plain),
        ("--no-progress", Plain),
        ("--no-audit", Plain),
        ("--no-fund", Plain),
        ("--loglevel", Value),
        ("--prefix", Dir),
    ],
};
const PNPM: Spec = Spec {
    short: &[('s', Plain), ('C', Dir)],
    long: &[
        ("--silent", Plain),
        ("--reporter", Value),
        ("--if-present", Plain),
        ("--no-color", Plain),
        ("--dir", Dir),
        ("--prefix", Dir),
    ],
};
const YARN: Spec = Spec {
    short: &[('s', Plain), ('q', Plain)],
    long: &[("--silent", Plain), ("--quiet", Plain), ("--no-progress", Plain), ("--cwd", Dir)],
};
const CARGO: Spec = Spec {
    short: &[('q', Plain), ('v', Plain), ('r', Plain), ('p', Value)],
    long: &[
        ("--quiet", Plain),
        ("--verbose", Plain),
        ("--release", Plain),
        ("--locked", Plain),
        ("--offline", Plain),
        ("--frozen", Plain),
        ("--workspace", Plain),
        ("--all-targets", Plain),
        ("--package", Value),
        ("--color", Value),
    ],
};
const JUST: Spec = Spec {
    short: &[('q', Plain), ('n', Plain), ('v', Plain)],
    long: &[("--quiet", Plain), ("--dry-run", Plain), ("--verbose", Plain), ("--unstable", Plain)],
};
const RAKE: Spec = Spec {
    short: &[('q', Plain), ('s', Plain), ('t', Plain)],
    long: &[("--quiet", Plain), ("--silent", Plain)],
};
const SHELL: Spec = Spec {
    short: &[
        ('x', Plain),
        ('e', Plain),
        ('u', Plain),
        ('v', Plain),
        ('n', Plain),
        ('f', Plain),
        ('o', Value),
    ],
    long: &[("--norc", Plain), ("--noprofile", Plain), ("--posix", Plain)],
};
const PYTHON: Spec = Spec {
    short: &[
        ('u', Plain),
        ('B', Plain),
        ('O', Plain),
        ('q', Plain),
        ('s', Plain),
        ('S', Plain),
        ('E', Plain),
        ('I', Plain),
        ('b', Plain),
        ('d', Plain),
        ('v', Plain),
        ('W', Value),
    ],
    long: &[],
};
const NODE: Spec = Spec {
    short: &[],
    long: &[
        ("--no-warnings", Plain),
        ("--trace-warnings", Plain),
        ("--no-deprecation", Plain),
        ("--enable-source-maps", Plain),
        ("--max-old-space-size", Value),
    ],
};
const SED: Spec = Spec {
    short: &[('n', Plain), ('E', Plain), ('r', Plain), ('u', Plain)],
    long: &[("--quiet", Plain), ("--silent", Plain)],
};
const AWK: Spec = Spec { short: &[('F', Value), ('v', Value)], long: &[] };
const SCRIPTING: Spec = Spec { short: &[('w', Plain), ('W', Plain)], long: &[] };

/// The list for a program; `None` when there is none, which is how it was read before.
fn spec(tool: &str) -> Option<&'static Spec> {
    Some(match tool {
        "make" | "gmake" => &MAKE,
        "npm" => &NPM,
        "pnpm" => &PNPM,
        "yarn" => &YARN,
        "cargo" => &CARGO,
        "just" => &JUST,
        "rake" => &RAKE,
        "sh" | "bash" | "zsh" | "dash" | "ksh" => &SHELL,
        "node" | "deno" | "bun" => &NODE,
        "sed" => &SED,
        "awk" | "gawk" => &AWK,
        "ruby" | "perl" | "php" | "lua" => &SCRIPTING,
        t if t.starts_with("python") => &PYTHON,
        _ => return None,
    })
}

/// A line read flag by flag.
#[derive(Default)]
pub(super) struct Parsed {
    pub dirs: Vec<Word>,
    pub files: Vec<Word>,
    /// What is left: the words that are not flags.
    pub rest: Vec<Word>,
    /// The first flag that is not known to be harmless.
    pub unknown: Option<String>,
}

fn is_number(w: &Word) -> bool {
    !w.dynamic && !w.text.is_empty() && w.text.chars().all(|c| c.is_ascii_digit())
}

/// Reads the flags of a program's arguments. A program without a list is left as it was.
pub(super) fn parse(tool: &str, args: &[Word]) -> Option<Parsed> {
    let spec = spec(tool)?;
    let mut out = Parsed::default();
    let mut i = 0;
    while i < args.len() {
        let t = args[i].text.as_str();
        // What follows `--` is for the program the line starts, not for this one.
        if t == "--" {
            out.rest.extend(args[i..].iter().cloned());
            break;
        }
        if !t.starts_with('-') || t == "-" {
            out.rest.push(args[i].clone());
            i += 1;
        } else {
            i = flag_at(spec, args, i, &mut out);
        }
    }
    Some(out)
}

/// One flag, or a bundle of them, at `i`: what it does to `out`, and where the next word is.
fn flag_at(spec: &Spec, args: &[Word], mut i: usize, out: &mut Parsed) -> usize {
    let a = &args[i];
    let t = a.text.as_str();
    let bad = |out: &mut Parsed, f: String| {
        if out.unknown.is_none() {
            out.unknown = Some(f);
        }
    };
    if a.dynamic {
        bad(out, t.to_string());
        return i + 1;
    }
    let take = |out: &mut Parsed, kind: Kind, inline: Option<String>, i: &mut usize| {
        let value = match inline {
            Some(v) => Some(Word { text: v, dynamic: false }),
            None if kind == Number => args.get(*i + 1).filter(|n| is_number(n)).cloned().inspect(|_| *i += 1),
            None => args.get(*i + 1).cloned().inspect(|_| *i += 1),
        };
        match (kind, value) {
            (Dir, Some(v)) => out.dirs.push(v),
            (File, Some(v)) => out.files.push(v),
            (Dir | File | Value, None) => bad(out, t.to_string()),
            (_, Some(v)) if v.dynamic => bad(out, t.to_string()),
            _ => {}
        }
    };
    if let Some(long) = t.strip_prefix("--") {
        let (name, inline) = match long.split_once('=') {
            Some((n, v)) => (format!("--{n}"), Some(v.to_string())),
            None => (t.to_string(), None),
        };
        match spec.long.iter().find(|(n, _)| *n == name) {
            Some((_, Plain)) if inline.is_none() => {}
            Some((_, k)) if *k != Plain => take(out, *k, inline, &mut i),
            _ => bad(out, name),
        }
    } else {
        // A bundle: `-sC tools`, `-j4`, `-xe`.
        let chars: Vec<char> = t[1..].chars().collect();
        for (k, ch) in chars.iter().enumerate() {
            match spec.short.iter().find(|(c, _)| c == ch) {
                Some((_, Plain)) => {}
                Some((_, kind)) => {
                    let rest: String = chars[k + 1..].iter().collect();
                    take(out, *kind, (!rest.is_empty()).then_some(rest), &mut i);
                    break;
                }
                None => {
                    bad(out, format!("-{ch}"));
                    break;
                }
            }
        }
    }
    i + 1
}

/// One flag of a shell or an interpreter, for the places that read their flags by hand: where the
/// next word is, or the flag that is not known to be harmless.
pub(super) fn step(tool: &str, args: &[Word], at: usize) -> Result<usize, String> {
    let Some(spec) = spec(tool) else { return Err(args[at].text.clone()) };
    let mut out = Parsed::default();
    let next = flag_at(spec, args, at, &mut out);
    match out.unknown {
        Some(u) => Err(u),
        None => Ok(next),
    }
}
