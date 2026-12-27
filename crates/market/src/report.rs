//! Problems found in a playbook or package, each pointing at a file and line a person can open.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// Must be fixed before it can be installed.
    Error,
    /// Should be fixed; it still installs.
    Warning,
    /// Could not be checked because this engine lacks something. Says what.
    Blocked,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Problem {
    pub level: Level,
    /// Stable short name, such as `unknown_tool`.
    pub code: String,
    pub file: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    /// Where in the file, such as `agents.2.tools`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub path: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
}

/// Collects problems and finds their lines.
#[derive(Debug, Default, Clone)]
pub struct Report {
    pub problems: Vec<Problem>,
}
impl Report {
    pub fn push(
        &mut self,
        level: Level,
        code: &str,
        file: &str,
        line: Option<usize>,
        path: &str,
        message: impl Into<String>,
    ) -> &mut Problem {
        self.problems.push(Problem {
            level,
            code: code.into(),
            file: file.into(),
            line,
            path: path.into(),
            message: message.into(),
            fix: None,
        });
        self.problems.last_mut().expect("just pushed")
    }
    pub fn errors(&self) -> usize {
        self.problems.iter().filter(|p| p.level == Level::Error).count()
    }
    pub fn count(&self, l: Level) -> usize {
        self.problems.iter().filter(|p| p.level == l).count()
    }
    pub fn sort(&mut self) {
        self.problems.sort_by(|a, b| {
            (a.level, &a.file, a.line.unwrap_or(0), &a.code).cmp(&(
                b.level,
                &b.file,
                b.line.unwrap_or(0),
                &b.code,
            ))
        });
    }
}
impl Problem {
    pub fn fix(&mut self, text: impl Into<String>) -> &mut Self {
        self.fix = Some(text.into());
        self
    }
}

/// Line of a dotted path (`agents.2.tools`) in block-style YAML, or in JSON as a best effort.
/// Returns the deepest line it could find, so a problem always points somewhere useful.
pub fn locate(text: &str, path: &str) -> Option<usize> {
    let lines: Vec<&str> = text.lines().collect();
    if path.is_empty() || path == "." {
        return Some(1);
    }
    let json = text.trim_start().starts_with('{') || text.trim_start().starts_with('[');
    let mut start = 0usize;
    let mut end = lines.len();
    let mut parent: i64 = -1;
    let mut found: Option<usize> = None;
    let key_at = |l: &str| -> Option<(usize, String)> {
        let ind = l.len() - l.trim_start().len();
        let t = l.trim_start();
        let (ind, t) = match t.strip_prefix("- ") {
            Some(r) => (ind + 2 + (r.len() - r.trim_start().len()), r.trim_start()),
            None => (ind, t),
        };
        let t = t.trim_start_matches('"');
        let k: String = t.chars().take_while(|c| *c != ':' && *c != '"').collect();
        let rest = &t[k.len()..];
        let rest = rest.trim_start_matches('"');
        (rest.starts_with(':') && !k.is_empty() && !k.starts_with('#')).then_some((ind, k))
    };
    for seg in path.trim_start_matches('.').split('.').filter(|s| !s.is_empty()) {
        if let Ok(n) = seg.parse::<usize>() {
            if json {
                continue;
            }
            // List items directly under the current node.
            let items: Vec<(usize, usize)> = (start + usize::from(found.is_some())..end)
                .filter_map(|i| {
                    let l = lines[i];
                    let ind = l.len() - l.trim_start().len();
                    (l.trim_start().starts_with("- ") || l.trim() == "-").then_some((i, ind))
                })
                .collect();
            let Some(min) = items.iter().map(|x| x.1).min() else { return found.map(|f| f + 1) };
            let level: Vec<usize> = items.iter().filter(|x| x.1 == min).map(|x| x.0).collect();
            let Some(&at) = level.get(n) else { return found.map(|f| f + 1) };
            end = level.get(n + 1).copied().unwrap_or(end);
            start = at;
            parent = min as i64;
            found = Some(at);
        } else {
            let hit = (start..end).find(|&i| {
                (found != Some(i) || lines[i].trim_start().starts_with("- "))
                    && key_at(lines[i]).is_some_and(|(ind, k)| k == seg && ind as i64 > parent)
            });
            let Some(i) = hit else { return found.map(|f| f + 1) };
            let (ind, _) = key_at(lines[i]).expect("matched");
            let stop = (i + 1..end)
                .find(|&j| {
                    let l = lines[j];
                    !l.trim().is_empty()
                        && !l.trim_start().starts_with('#')
                        && l.len() - l.trim_start().len() <= ind
                })
                .unwrap_or(end);
            start = i;
            end = stop;
            parent = ind as i64;
            found = Some(i);
        }
    }
    found.map(|f| f + 1)
}

#[cfg(test)]
mod t {
    use super::*;

    #[test]
    fn finds_lines() {
        let y =
            "agents:\n  - id: a\n    tools:\n      - x\n  - id: b\n    name: B\n    tools: [y]\nother: 1\n";
        assert_eq!(locate(y, "agents"), Some(1));
        assert_eq!(locate(y, "agents.1"), Some(5));
        assert_eq!(locate(y, "agents.1.name"), Some(6));
        assert_eq!(locate(y, "agents.0.tools.0"), Some(4));
        assert_eq!(locate(y, "agents.1.tools.0"), Some(7));
        assert_eq!(locate(y, "other"), Some(8));
        assert_eq!(locate(y, "agents.5"), Some(1));
        let j = "{\n  \"id\": \"w\",\n  \"definition\": {\n    \"nodes\": [\n      {\"id\": \"a\"}\n    ]\n  }\n}";
        assert_eq!(locate(j, "definition.nodes.0"), Some(4));
    }
}
