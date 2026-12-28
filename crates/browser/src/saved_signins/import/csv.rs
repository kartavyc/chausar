//! Strict comma-separated records. Reject ambiguous structure before any write.
//! Never put file text or field values in diagnostics.

use super::{Secret, store};
use std::iter::Peekable;
use std::str::Chars;

const MAX_BYTES: usize = 256 * 1024;
const MAX_ROWS: usize = 2_000;
const MAX_COLUMNS: usize = 64;

pub(super) struct Row {
    pub origin: Option<String>,
    pub username: Secret,
    pub password: Secret,
}

// A browser export commonly contains the whole login URL. Keep only the exact
// HTTPS origin. Validate the raw authority before any URL parser normalisation.
fn site(value: &str) -> Option<String> {
    if value.contains('\\') || value.chars().any(char::is_control) {
        return None;
    }
    let (scheme, rest) = value.split_at_checked(8)?;
    let authority = rest.split(['/', '?', '#']).next()?;
    store::canonical_origin(&format!("{scheme}{authority}"))
}

fn field(chars: &mut Peekable<Chars<'_>>) -> Option<Secret> {
    let mut text = String::new();
    if chars.next_if_eq(&'"').is_some() {
        loop {
            match chars.next()? {
                '"' if chars.next_if_eq(&'"').is_none() => break,
                ch => text.push(ch),
            }
        }
    } else {
        while let Some(ch) = chars.next_if(|ch| !matches!(ch, ',' | '\r' | '\n')) {
            if ch == '"' {
                return None;
            }
            text.push(ch);
        }
    }
    Some(Secret::new(text))
}

fn record(chars: &mut Peekable<Chars<'_>>) -> Option<Vec<Secret>> {
    let mut fields = Vec::new();
    while fields.len() < MAX_COLUMNS {
        fields.push(field(chars)?);
        match chars.next() {
            Some(',') => (),
            Some('\n') | None => return Some(fields),
            Some('\r') => {
                chars.next_if_eq(&'\n')?;
                return Some(fields);
            }
            _ => return None,
        }
    }
    None
}

pub(super) fn parse(file: &Secret) -> Option<Vec<Row>> {
    let raw = file.expose();
    if raw.len() > MAX_BYTES || raw.contains('\0') {
        return None;
    }
    let mut chars = raw.trim_start_matches('\u{feff}').chars().peekable();
    let header = record(&mut chars)?;
    let column = |names: &[&str]| {
        let mut indices = header.iter().enumerate().filter_map(|(i, label)| {
            names.iter().any(|name| name.eq_ignore_ascii_case(label.expose().trim())).then_some(i)
        });
        let first = indices.next()?;
        indices.next().is_none().then_some(first)
    };
    let url = column(&["url", "origin", "website"])?;
    let username = column(&["username"])?;
    let password = column(&["password"])?;
    let mut rows = Vec::new();
    while chars.peek().is_some() {
        let mut fields = record(&mut chars)?;
        if fields.len() == 1 && fields[0].expose().is_empty() {
            continue;
        }
        if fields.len() != header.len() || rows.len() >= MAX_ROWS {
            return None;
        }
        let mut take = |i| std::mem::replace(&mut fields[i], Secret::new(""));
        rows.push(Row {
            origin: site(take(url).expose()),
            username: take(username),
            password: take(password),
        });
    }
    (!rows.is_empty()).then_some(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoted_cells_and_ports_survive_while_login_paths_are_dropped() {
        let input = Secret::new(
            "\u{feff}name,URL,username,password,notes\r\nfixture,https://EXAMPLE.test:9443/p?q,\"a,b\",\"a\"\"b\r\nc\",\r\n",
        );
        let rows = parse(&input).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].origin.as_deref(), Some("https://example.test:9443"));
        assert_eq!(rows[0].username.expose(), "a,b");
        assert_eq!(rows[0].password.expose(), "a\"b\r\nc");
    }

    #[test]
    fn rejects_ambiguous_columns_malformed_records_and_unbounded_input() {
        for text in [
            "url,username,password",
            "url,website,username,password\nx,y,a,b",
            "url,user,password\nx,y,z",
            "url,username,password\nx,y,z\nx,more",
            "url,username,password\nx,y,\"z",
            "url,username,password\nx,y,\"z\"a",
            "url,username,password\nx,y,a\"b",
            "url,username,password\nx,y,z\0",
        ] {
            assert!(parse(&Secret::new(text)).is_none());
        }
        assert!(parse(&Secret::new("a".repeat(MAX_BYTES + 1))).is_none());
        assert!(
            parse(&Secret::new(format!("url,username,password\n{}", "x,y,z\n".repeat(MAX_ROWS + 1))))
                .is_none()
        );
        for raw in [
            "http://example.test",
            "https://user@example.test",
            "https://example.test\\@other.test",
            "https:///example.test",
            "https://*.test",
        ] {
            assert!(site(raw).is_none());
        }
    }
}
