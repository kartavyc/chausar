//! What on a command line can change what a later part of it means: the folder, the search path,
//! variables, functions, aliases, or where a script is read from. After any of these, what the rest
//! of the line starts is not known unless it is followed exactly (finding 72). A file that is not
//! certain to be the one that runs is never shown as the one that runs.

use super::words::{Cmd, Word};

/// Shell words that change the shell itself, for everything after them.
pub(super) const CHANGES_SHELL: &[&str] = &[
    "cd", "pushd", "popd", "export", "declare", "typeset", "local", "readonly", "unset", "set", "alias",
    "unalias", "eval", "source", ".", "hash", "shopt", "trap", "enable", "builtin", "let", "wait",
];
/// Words that open a loop, a condition or a block: what is inside runs when it runs.
pub(super) const KEYWORDS: &[&str] = &[
    "if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case", "esac", "select",
    "function",
];

/// A variable that decides which file a name means, or what a program loads.
pub(super) fn risky_var(name: &str) -> bool {
    const NAMES: &[&str] = &[
        "PATH",
        "CDPATH",
        "BASH_ENV",
        "ENV",
        "IFS",
        "SHELLOPTS",
        "BASHOPTS",
        "PS4",
        "PROMPT_COMMAND",
        "HOME",
        "ZDOTDIR",
        "SHELL",
        "PWD",
        "OLDPWD",
        "TMPDIR",
        "MAKEFLAGS",
        "MAKEFILES",
        "MFLAGS",
        "GOFLAGS",
        "RUSTFLAGS",
        "RUSTC_WRAPPER",
        "NODE_OPTIONS",
        "NODE_PATH",
        "BUN_CONFIG",
        "DENO_DIR",
        "USERPROFILE",
    ];
    const PREFIXES: &[&str] = &[
        "LD_",
        "DYLD_",
        "PYTHON",
        "RUBY",
        "PERL",
        "GIT_",
        "NPM_",
        "npm_",
        "CARGO_",
        "BASH_FUNC_",
        "JAVA",
        "_JAVA",
    ];
    NAMES.contains(&name) || PREFIXES.iter().any(|p| name.starts_with(p))
}

/// A line that defines a function, or writes text into it for a command to read.
pub(super) fn rewrites_the_line(text: &str) -> Option<&'static str> {
    if text.contains("<<") {
        return Some("text written into the line for a command to read");
    }
    let b: Vec<char> = text.chars().collect();
    for (i, c) in b.iter().enumerate() {
        if *c == '(' {
            let mut j = i + 1;
            while b.get(j).is_some_and(|x| x.is_whitespace()) {
                j += 1;
            }
            let before = text.chars().take(i).collect::<String>();
            if b.get(j) == Some(&')')
                && !before.ends_with('$')
                && !before.ends_with('<')
                && !before.ends_with('>')
            {
                return Some("a function defined on the line");
            }
        }
    }
    text.split(|c: char| c.is_whitespace() || c == ';')
        .any(|w| w == "function")
        .then_some("a function defined on the line")
}

/// Whether a `cd` here is certain to happen and certain to apply to what follows: it stands in a
/// plain list (`;`, `&&` or a new line), not in a pipe, a group, a background job or an `||`.
pub(super) fn plain_list(c: &Cmd, text: &str) -> bool {
    let ok = |s: &str| matches!(s, "" | ";" | "&&" | "\n");
    ok(&c.before) && ok(&c.after) && !c.piped && !text.contains("||") && !text.contains(['`', '$'])
}

/// The folders a command is told to work in, by the flags that say so.
pub(super) fn dir_values(tool: &str, args: &[Word]) -> (Vec<Word>, Vec<Word>) {
    let flags: &[&str] = match tool {
        "make" | "gmake" => &["-C", "--directory"],
        "npm" => &["--prefix", "--workspace-root"],
        "pnpm" => &["-C", "--dir", "--prefix"],
        "yarn" => &["--cwd"],
        "cargo" => &["-C", "--manifest-path"],
        "just" => &["-d", "--working-directory", "--justfile", "-f"],
        "git" => &["-C", "--git-dir", "--work-tree"],
        "tar" | "patch" | "cmake" => &["-C", "-d", "--directory", "--chdir", "--prefix"],
        _ => &[
            "--directory",
            "--prefix",
            "--cwd",
            "--chdir",
            "--dir",
            "--working-directory",
            "--manifest-path",
        ],
    };
    let (mut out, mut rest) = (vec![], vec![]);
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        let kept = out.len();
        for f in flags {
            if a.text == *f {
                if let Some(v) = args.get(i + 1) {
                    out.push(v.clone());
                    i += 1;
                } else {
                    out.push(Word { text: String::new(), dynamic: true });
                }
                break;
            } else if let Some(v) = a.text.strip_prefix(&format!("{f}=")) {
                out.push(Word { text: v.to_string(), dynamic: a.dynamic });
                break;
            } else if f.len() == 2 && !f.starts_with("--") && a.text.starts_with(f) && a.text.len() > 2 {
                out.push(Word { text: a.text[2..].to_string(), dynamic: a.dynamic });
                break;
            }
        }
        if out.len() == kept {
            rest.push(a.clone());
        }
        i += 1;
    }
    (out, rest)
}
