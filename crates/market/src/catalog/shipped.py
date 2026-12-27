"""Writes shipped.rs: every file under catalog/, built into the program.

Run from the repository root: python3 crates/market/src/catalog/shipped.py
"""
import os, sys
root = sys.argv[1] if len(sys.argv) > 1 else "."
out = sys.argv[2] if len(sys.argv) > 2 else os.path.join(root, "crates/market/src/catalog/shipped.rs")
files = []
for d, _, fs in os.walk(os.path.join(root, "catalog")):
    for f in fs:
        if f.startswith('.'): continue
        p = os.path.relpath(os.path.join(d, f), os.path.join(root, "catalog"))
        files.append(p)
files.sort()
lines = ['//! The catalogue that ships with Chausar: every file under `catalog/`, built into the program so',
 '//! nothing has to be fetched. A test checks this list against the folder; regenerate it when you add',
 '//! a file (see `docs/handover/market-catalogue.md`).',
 '',
 'use super::package::{self, Package};',
 'use std::collections::BTreeMap;',
 '',
 'pub const FILES: &[(&str, &str)] = &[']
for p in files:
    lines.append(f'    ("{p}", include_str!("../../../../catalog/{p}")),')
lines += ['];', '',
 '/// Every shipped package. One that does not read is a bug caught by the tests, and left out here.',
 'pub fn packages() -> Vec<Package> {',
 '    let mut by: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();',
 '    for (path, text) in FILES {',
 '        let mut parts = path.splitn(3, \'/\');',
 '        let (Some(kind), Some(id), Some(rest)) = (parts.next(), parts.next(), parts.next()) else { continue };',
 '        by.entry(format!("{kind}/{id}")).or_default().insert(rest.to_string(), text.to_string());',
 '    }',
 '    by.into_values().filter_map(|f| package::parse(f).ok()).collect()',
 '}', '']
lines += ['#[cfg(test)]', 'mod tests {', '    /// Says which package does not read, and why.', '    #[test]', '    fn every_shipped_package_reads() {',
 '        let mut by: std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>> = Default::default();',
 '        for (path, text) in super::FILES {',
 "            let mut parts = path.splitn(3, '/');",
 '            let (Some(kind), Some(id), Some(rest)) = (parts.next(), parts.next(), parts.next()) else { continue };',
 '            by.entry(format!("{kind}/{id}")).or_default().insert(rest.to_string(), text.to_string());',
 '        }',
 '        for (name, files) in by {',
 '            if let Err(e) = super::package::parse(files) {',
 '                panic!("{name}: {} {:?}", e.message, e.detail);',
 '            }',
 '        }',
 '    }', '}', '']
open(out, 'w').write('\n'.join(lines))
