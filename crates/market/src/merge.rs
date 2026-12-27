//! Three-way merges for updates: the version installed (`base`), the owner's edited copy
//! (`mine`) and the new version (`theirs`). Files merge line by line; a region both sides
//! changed differently is a conflict and nothing is applied until the owner chooses.

use schemars::JsonSchema;
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, JsonSchema, PartialEq)]
pub struct Conflict {
    pub file: String,
    /// First line of the region in the owner's copy, from 1.
    pub line: usize,
    pub mine: String,
    pub theirs: String,
}

#[derive(Debug, Clone, Serialize, JsonSchema, Default)]
pub struct Merged {
    pub files: BTreeMap<String, String>,
    pub conflicts: Vec<Conflict>,
    /// Files the update changed that the owner had not touched.
    pub updated: Vec<String>,
    /// Files where both changes were combined.
    pub combined: Vec<String>,
    /// Files the owner changed that the update left alone, kept as the owner has them.
    pub kept: Vec<String>,
}

/// Matching line pairs (i in a, j in b), by longest common subsequence.
fn lcs(a: &[&str], b: &[&str]) -> Vec<(usize, usize)> {
    let (n, m) = (a.len(), b.len());
    let mut t = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            t[i][j] = if a[i] == b[j] { t[i + 1][j + 1] + 1 } else { t[i + 1][j].max(t[i][j + 1]) };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, vec![]);
    while i < n && j < m {
        if a[i] == b[j] {
            out.push((i, j));
            i += 1;
            j += 1;
        } else if t[i + 1][j] >= t[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

/// Line merge. Returns the text, or conflicts with their line in `mine`.
pub fn lines(base: &str, mine: &str, theirs: &str) -> Result<String, Vec<(usize, String, String)>> {
    let o: Vec<&str> = base.split_inclusive('\n').collect();
    let a: Vec<&str> = mine.split_inclusive('\n').collect();
    let b: Vec<&str> = theirs.split_inclusive('\n').collect();
    let ma: BTreeMap<usize, usize> = lcs(&o, &a).into_iter().collect();
    let mb: BTreeMap<usize, usize> = lcs(&o, &b).into_iter().collect();
    // Base lines kept unchanged by both sides anchor the merge.
    let anchors: Vec<(usize, usize, usize)> =
        (0..o.len()).filter_map(|i| Some((i, *ma.get(&i)?, *mb.get(&i)?))).collect();
    let (mut out, mut conflicts) = (String::new(), vec![]);
    let (mut po, mut pa, mut pb) = (0, 0, 0);
    let ends = anchors.iter().copied().chain(std::iter::once((o.len(), a.len(), b.len())));
    for (io, ia, ib) in ends {
        let so = o[po..io].concat();
        let sa = a[pa..ia].concat();
        let sb = b[pb..ib].concat();
        if sa == sb || so == sb {
            out.push_str(&sa);
        } else if so == sa {
            out.push_str(&sb);
        } else {
            conflicts.push((pa + 1, sa, sb));
        }
        if io < o.len() {
            out.push_str(o[io]);
        }
        (po, pa, pb) = (io + 1, ia + 1, ib + 1);
    }
    if conflicts.is_empty() { Ok(out) } else { Err(conflicts) }
}

/// Merge whole playbooks. A file deleted on one side and unchanged on the other is deleted.
pub fn files(
    base: &BTreeMap<String, String>,
    mine: &BTreeMap<String, String>,
    theirs: &BTreeMap<String, String>,
) -> Merged {
    let mut m = Merged::default();
    let names: std::collections::BTreeSet<&String> =
        base.keys().chain(mine.keys()).chain(theirs.keys()).collect();
    for name in names {
        let (o, a, b) = (base.get(name), mine.get(name), theirs.get(name));
        let pick = match (o, a, b) {
            (_, a, b) if a == b => a.cloned(),
            (o, a, b) if o == a => {
                m.updated.push(name.clone());
                b.cloned()
            }
            (o, a, b) if o == b => {
                m.kept.push(name.clone());
                a.cloned()
            }
            (o, Some(a), Some(b)) => match lines(o.map(String::as_str).unwrap_or(""), a, b) {
                Ok(t) => {
                    m.combined.push(name.clone());
                    Some(t)
                }
                Err(cs) => {
                    for (line, mine, theirs) in cs {
                        m.conflicts.push(Conflict { file: name.clone(), line, mine, theirs });
                    }
                    a.clone().into()
                }
            },
            // Deleted on one side, changed on the other.
            (_, a, b) => {
                m.conflicts.push(Conflict {
                    file: name.clone(),
                    line: 1,
                    mine: a.cloned().unwrap_or_else(|| "(deleted)".into()),
                    theirs: b.cloned().unwrap_or_else(|| "(deleted)".into()),
                });
                a.cloned()
            }
        };
        if let Some(t) = pick {
            m.files.insert(name.clone(), t);
        }
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separate_changes_combine() {
        let o = "a\nb\nc\nd\ne\n";
        let mine = "a\nB\nc\nd\ne\n";
        let theirs = "a\nb\nc\nd\nE\nf\n";
        assert_eq!(lines(o, mine, theirs).unwrap(), "a\nB\nc\nd\nE\nf\n");
    }

    #[test]
    fn same_region_conflicts() {
        let o = "price: 1\nx\n";
        let e = lines(o, "price: 2\nx\n", "price: 3\nx\n").unwrap_err();
        assert_eq!(e, vec![(1, "price: 2\n".into(), "price: 3\n".into())]);
    }

    #[test]
    fn identical_changes_are_not_conflicts() {
        assert_eq!(lines("a\n", "b\n", "b\n").unwrap(), "b\n");
    }

    #[test]
    fn file_level() {
        let f = |pairs: &[(&str, &str)]| {
            pairs.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<BTreeMap<_, _>>()
        };
        let base = f(&[("a.md", "1\n"), ("b.md", "1\n"), ("gone.md", "x\n")]);
        let mine = f(&[("a.md", "mine\n"), ("b.md", "1\n"), ("gone.md", "x\n"), ("new-mine.md", "m\n")]);
        let theirs = f(&[("a.md", "1\n"), ("b.md", "2\n"), ("new.md", "n\n")]);
        let m = files(&base, &mine, &theirs);
        assert!(m.conflicts.is_empty());
        assert_eq!(m.files["a.md"], "mine\n");
        assert_eq!(m.files["b.md"], "2\n");
        assert_eq!(m.files["new.md"], "n\n");
        assert_eq!(m.files["new-mine.md"], "m\n");
        assert!(!m.files.contains_key("gone.md"));
    }
}
