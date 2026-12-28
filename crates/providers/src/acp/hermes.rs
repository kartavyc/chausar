//! Hermes supplies provider-qualified choices. Keep the complete wire ID, even
//! when two services offer the same model or a custom endpoint has its own slug.

use super::Acp;
use crate::{fault, models::compatible::valid_id, runtime::ModelInfo};
use std::collections::HashSet;

impl Acp {
    pub(super) fn is_hermes(&self) -> bool {
        self.about.id == "hermes"
    }
}

pub(super) fn clean(models: &mut Vec<ModelInfo>) {
    let mut seen = HashSet::new();
    models.retain_mut(|m| {
        let id = &m.id;
        if seen.len() >= 4096
            || !valid_id(id)
            || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-.:/+".contains(&b))
            || id.split([':', '/']).any(|part| part.is_empty() || fault::scrub(part) != part)
            || !seen.insert(id.clone())
        {
            return false;
        }
        // Labels and descriptions may contain private endpoint or account details.
        m.name.clone_from(id);
        m.description = None;
        true
    });
}
