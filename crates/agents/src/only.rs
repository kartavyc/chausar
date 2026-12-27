//! Work that may use fewer tools than its agent has. A list can only take away: it is checked on top
//! of what the agent may do, it follows the work to whoever it is passed on to, and while there is
//! one, the runtime's own tools are off as well.

use crate::types::needed;
use chausar_kernel::{Error, Result};

/// `files.read` names one tool, `files.*` a whole area.
pub fn fits(pattern: &str, name: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(p) => name.starts_with(p),
        None => pattern == name,
    }
}
/// `None` is no limit, an empty list is no tools.
pub fn within(only: Option<&[String]>, name: &str) -> bool {
    only.is_none_or(|l| l.iter().any(|p| fits(p, name)))
}
/// What both allow.
pub fn narrow(a: Option<Vec<String>>, b: Option<&[String]>) -> Option<Vec<String>> {
    let (a, b) = match (a, b) {
        (a, None) => return a,
        (None, Some(b)) => return Some(b.to_vec()),
        (Some(a), Some(b)) => (a, b),
    };
    let mut out: Vec<String> = vec![];
    for x in &a {
        // Of two patterns, one contains the other or they share nothing.
        out.extend(
            b.iter().filter_map(|y| if fits(x, y) { Some(y) } else { fits(y, x).then_some(x) }).cloned(),
        );
    }
    out.sort();
    out.dedup();
    Some(out)
}
/// A list as a caller wrote it. Left out means no tools, so that forgetting it never hands tools to
/// a model along with words from outside. `*` alone asks for everything the agent has. A pattern
/// that could mean something else than it says is refused.
pub fn checked(list: Option<Vec<String>>) -> Result<Option<Vec<String>>> {
    let Some(list) = list else { return Ok(Some(vec![])) };
    if list.iter().any(|t| t.trim() == "*") {
        return if list.len() == 1 {
            Ok(None)
        } else {
            Err(Error::invalid("\"*\" already means everything the agent has, so it stands alone."))
        };
    }
    let mut out = vec![];
    for t in &list {
        let t = needed(t, "A tool in the list has no name.")?;
        if t.chars().any(char::is_whitespace) || t.chars().count() > 120 {
            return Err(Error::invalid("A tool in the list is not a tool's name."));
        }
        if t.strip_suffix('*').unwrap_or(&t).contains('*') {
            return Err(Error::invalid(format!("\"{t}\" is not a tool. The star can only come last.")));
        }
        out.push(t);
    }
    out.sort();
    out.dedup();
    Ok(Some(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn l(s: &str) -> Option<Vec<String>> {
        Some(s.split_whitespace().map(str::to_string).collect())
    }
    #[test]
    fn two_lists_together_allow_only_what_both_do() {
        for (a, b, both) in [
            ("files.*", "files.read memory.save", "files.read"),
            ("files.read memory.save", "files.*", "files.read"),
            ("files.*", "files.re*", "files.re*"),
            ("*", "files.read objects.*", "files.read objects.*"),
            ("files.read", "files.write", ""),
            ("files.read", "", ""),
            ("", "*", ""),
        ] {
            assert_eq!(narrow(l(a), l(b).as_deref()), l(both), "{a} with {b}");
        }
        assert_eq!(narrow(None, l("files.read").as_deref()), l("files.read"));
        assert_eq!(narrow(l("files.read"), None), l("files.read"));
        assert_eq!(narrow(None, None), None);
        assert!(within(None, "files.read") && !within(Some(&[]), "files.read"));
    }
    #[test]
    fn unclear_names_are_refused() {
        for bad in ["", "  ", "files.read now", "*.send", "files.*.read", "**"] {
            assert!(checked(Some(vec![bad.into()])).is_err(), "{bad:?}");
        }
        assert_eq!(checked(Some(vec![])).unwrap(), Some(vec![]));
        assert_eq!(checked(None).unwrap(), Some(vec![]), "left out is none");
        assert_eq!(checked(Some(vec!["*".into()])).unwrap(), None);
        assert!(checked(Some(vec!["*".into(), "files.read".into()])).is_err());
    }
}
