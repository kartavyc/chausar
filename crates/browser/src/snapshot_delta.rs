//! Keep only the latest comparable outline for one reader of a live tab.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::hash::{BuildHasher, RandomState};

const MAX_LINES: usize = 2_048;
const MAX_BYTES: usize = 60_000;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SnapshotChanges {
    /// The snapshot_id of the outline this change applies to.
    pub since: String,
    /// The number of whole lines to keep before inserting snapshot.text.
    pub start_line: usize,
    /// The number of old lines to replace with snapshot.text.
    pub delete_lines: usize,
    /// Refs from the previous outline that are no longer available.
    pub removed_refs: Vec<String>,
}

pub(crate) struct Baseline {
    agent: String,
    run: String,
    id: String,
    fingerprints: RandomState,
    url: u64,
    lines: Vec<u64>,
    visible: HashSet<String>,
}

impl Baseline {
    pub(crate) fn update(
        slot: &mut Option<Self>,
        (agent, run): (&str, &str),
        id: &str,
        url: &str,
        text: &mut String,
        visible: HashSet<String>,
        since: Option<&str>,
    ) -> Option<SnapshotChanges> {
        let previous = slot.take();
        if text.len() > MAX_BYTES || visible.len() > MAX_LINES {
            return None;
        }
        let lines: Vec<&str> = text.split_inclusive('\n').take(MAX_LINES + 1).collect();
        if lines.len() > MAX_LINES {
            return None;
        }
        let previous = previous.filter(|p| {
            since == Some(p.id.as_str())
                && agent == p.agent
                && run == p.run
                && p.fingerprints.hash_one(url) == p.url
        });
        // Retain keyed fingerprints only. Page text, form values and addresses aren't
        // needed after the result leaves, including when reporting a removal.
        let fingerprints = previous.as_ref().map_or_else(RandomState::new, |p| p.fingerprints.clone());
        let next = Self {
            agent: agent.into(),
            run: run.into(),
            id: id.into(),
            url: fingerprints.hash_one(url),
            lines: lines.iter().map(|line| fingerprints.hash_one(line)).collect(),
            fingerprints,
            visible,
        };
        let delta = previous.and_then(|p| p.diff(&next, &lines, text));
        *slot = Some(next);
        if let Some((changes, replacement)) = delta {
            *text = replacement;
            return Some(changes);
        }
        None
    }

    fn diff(self, next: &Self, lines: &[&str], full: &str) -> Option<(SnapshotChanges, String)> {
        let start = self.lines.iter().zip(&next.lines).take_while(|(a, b)| a == b).count();
        let end = self.lines[start..]
            .iter()
            .rev()
            .zip(next.lines[start..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let mut removed_refs: Vec<_> = self.visible.difference(&next.visible).cloned().collect();
        removed_refs.sort_unstable();
        let changes = SnapshotChanges {
            since: self.id,
            start_line: start,
            delete_lines: self.lines.len() - start - end,
            removed_refs,
        };
        let replacement = lines[start..lines.len() - end].concat();
        let delta_bytes =
            serde_json::to_vec(&changes).ok()?.len() + serde_json::to_vec(&replacement).ok()?.len();
        // Leave room for the field name and separators in the result.
        (delta_bytes + 12 < serde_json::to_vec(full).ok()?.len()).then_some((changes, replacement))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unacknowledged_oversized_or_costly_base_produces_a_full_outline() {
        let mut baseline = None;
        let mut update = |id: &str, since: Option<&str>, text: &mut String| {
            Baseline::update(&mut baseline, ("sample", "run"), id, "about:blank", text, HashSet::new(), since)
        };
        let mut outline = "Stable line with enough characters to make a small delta worthwhile.\n".repeat(8);
        assert!(update("one", None, &mut outline).is_none());
        assert!(update("two", Some("unknown"), &mut outline).is_none());
        assert!(!outline.is_empty());
        assert!(update("three", Some("two"), &mut outline).is_some());
        assert!(outline.is_empty());

        let mut small = "A different line\n".to_owned();
        assert!(update("four", Some("three"), &mut small).is_none());
        assert_eq!(small, "A different line\n");

        let mut huge = "\n".repeat(MAX_LINES + 1);
        assert!(update("five", Some("four"), &mut huge).is_none());
        assert_eq!(huge.len(), MAX_LINES + 1);
        let mut outline = "Stable line with enough characters to make a small delta worthwhile.\n".repeat(8);
        assert!(update("six", Some("five"), &mut outline).is_none());
        assert!(!outline.is_empty());
    }
}
