//! Splitting a shell command line into the commands on it and their words, as far as it can be read.

#[derive(Debug, Clone)]
pub(super) struct Word {
    pub text: String,
    /// Written with `$`, backticks or a wildcard: what it means is only known when it runs.
    pub dynamic: bool,
}

enum Piece {
    Word(Word),
    /// `;`, `&&`, `|` and the like, which end a command; `>` and `<` start a redirection.
    Sep(String),
}

#[allow(unused_assignments)]
fn pieces(line: &str) -> Vec<Piece> {
    let mut out = vec![];
    let (mut cur, mut dyn_, mut has) = (String::new(), false, false);
    let mut chars = line.chars().peekable();
    macro_rules! flush {
        () => {
            if has {
                out.push(Piece::Word(Word { text: std::mem::take(&mut cur), dynamic: dyn_ }));
                (dyn_, has) = (false, false);
            }
        };
    }
    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                has = true;
                for d in chars.by_ref() {
                    if d == '\'' {
                        break;
                    }
                    cur.push(d);
                }
            }
            '"' => {
                has = true;
                while let Some(d) = chars.next() {
                    match d {
                        '"' => break,
                        '\\' => {
                            if let Some(e) = chars.next() {
                                cur.push(e)
                            }
                        }
                        '$' | '`' => {
                            dyn_ = true;
                            cur.push(d)
                        }
                        _ => cur.push(d),
                    }
                }
            }
            '\\' => {
                has = true;
                if let Some(e) = chars.next() {
                    cur.push(e)
                }
            }
            '$' | '`' => {
                has = true;
                dyn_ = true;
                cur.push(c)
            }
            '*' | '?' | '[' => {
                has = true;
                dyn_ = true;
                cur.push(c)
            }
            c if c.is_whitespace() && c != '\n' => flush!(),
            '\n' | ';' | '(' | ')' | '{' | '}' => {
                flush!();
                out.push(Piece::Sep(c.to_string()));
            }
            '&' | '|' => {
                flush!();
                let mut s = c.to_string();
                if chars.peek() == Some(&c) {
                    s.push(c);
                    chars.next();
                }
                out.push(Piece::Sep(s));
            }
            '>' | '<' => {
                flush!();
                let mut s = c.to_string();
                if chars.peek() == Some(&'>') {
                    s.push('>');
                    chars.next();
                }
                out.push(Piece::Sep(s));
            }
            _ => {
                has = true;
                cur.push(c)
            }
        }
    }
    flush!();
    out
}

/// One command on a line, with how it is joined to the ones around it.
#[derive(Debug, Clone)]
pub(super) struct Cmd {
    pub words: Vec<Word>,
    /// A pipe leads into it.
    pub piped: bool,
    /// What stood before it (`&&`, `;`, `|`, `(` ...), empty at the start of the line.
    pub before: String,
    /// What stands after it, empty at the end.
    pub after: String,
}

/// The commands on a line, each with its words and how it is joined to the others.
pub(super) fn commands(line: &str) -> Vec<Cmd> {
    let mut out: Vec<Cmd> = vec![];
    let (mut cur, mut piped, mut skip) = (vec![], false, false);
    let mut before = String::new();
    for p in pieces(line) {
        match p {
            Piece::Word(w) => {
                if skip {
                    skip = false; // the target of `>`: written, not read
                } else {
                    cur.push(w)
                }
            }
            Piece::Sep(s) if s == ">" || s == ">>" => skip = true,
            Piece::Sep(s) if s == "<" => {}
            Piece::Sep(s) => {
                if !cur.is_empty() {
                    out.push(Cmd {
                        words: std::mem::take(&mut cur),
                        piped,
                        before: before.clone(),
                        after: s.clone(),
                    });
                }
                piped = s == "|";
                before = s;
            }
        }
    }
    if !cur.is_empty() {
        out.push(Cmd { words: cur, piped, before, after: String::new() });
    }
    out
}
