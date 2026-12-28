//! Bounded model catalogues from OpenAI-compatible servers.

use super::{
    chat::{Chat, Flavour},
    http,
    wire::{Complaint, Wire, complaint},
};
use crate::{fault, runtime::ModelInfo};
use chausar_kernel::Secret;
use reqwest::Response;
use serde_json::Value;
use std::collections::HashMap;

pub(crate) fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 256
        && id != "usual"
        && id.trim() == id
        && !id.chars().any(char::is_control)
        && fault::scrub(id) == id
}

#[derive(Debug)]
pub(crate) enum CatalogueError {
    Invalid,
    Provider(Complaint),
}

pub(crate) async fn read(
    response: Response,
    key: Option<&Secret>,
    limit: usize,
) -> Result<Vec<ModelInfo>, CatalogueError> {
    let body = http::limited_body(response).await.ok_or(CatalogueError::Invalid)?;
    parse(&body, key, limit)
}

fn parse(body: &[u8], key: Option<&Secret>, limit: usize) -> Result<Vec<ModelInfo>, CatalogueError> {
    let page: Value = serde_json::from_slice(body).map_err(|_| CatalogueError::Invalid)?;
    // Some gateways answer failures with HTTP 200 and include diagnostic data beside the error.
    if !page["error"].is_null() {
        return Err(CatalogueError::Provider(complaint(&page)));
    }
    // A compatible model catalogue must use one of the list envelopes we already understand.
    if !page.get("data").or_else(|| page.get("models")).is_some_and(Value::is_array) {
        return Err(CatalogueError::Invalid);
    }
    let key = key.map(Secret::expose).filter(|key| !key.is_empty());
    let contains_key = |text: &str| key.is_some_and(|key| fault::contains_key(text, key));
    // Deduplication must not hide a conflicting audio declaration, even past the display limit.
    let mut seen = HashMap::<String, usize>::new();
    let mut out = Vec::<ModelInfo>::new();
    for mut m in Chat(Flavour::Other).models(&page) {
        if let Some(&index) = seen.get(&m.id) {
            out[index].capabilities.audio = false;
        } else if out.len() < limit && valid_id(&m.id) && !contains_key(&m.id) {
            seen.insert(m.id.clone(), out.len());
            if m.name.len() > 256
                || m.name.chars().any(char::is_control)
                || contains_key(&m.name)
                || fault::scrub(&m.name) != m.name
            {
                m.name.clone_from(&m.id);
            }
            out.push(m);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_duplicate_route_never_inherits_audio_from_the_first_listing() {
        let body = json!({"data":[
            {"id":"ambiguous","input_modalities":["audio"]},
            {"id":"clear","input_modalities":["text","audio"]},
            {"id":"ambiguous","input_modalities":["text"]}
        ]});
        let listed = parse(body.to_string().as_bytes(), None, 2).unwrap();
        assert!(!listed[0].capabilities.audio);
        assert!(listed[1].capabilities.audio);
    }

    #[test]
    fn accepts_only_a_bounded_catalogue_and_omits_echoed_credentials() {
        let key = Secret::new("fixture-unprefixed-key");
        let body = json!({"data":[
            {"id": "preferred", "name": key.expose()},
            {"id": "preferred"},
            {"id": key.expose()},
            {"id": "fixture%2dunprefixed%2Dkey"},
            {"id": "other", "name": "fixture%2Dunprefixed-key"},
            {"id": "bad\nname"},
            {"id": "usual"}
        ]});
        let list = parse(body.to_string().as_bytes(), Some(&key), usize::MAX).unwrap();
        assert_eq!(list.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["preferred", "other"]);
        assert_eq!(list[0].name, "preferred");
        assert_eq!(list[1].name, "other");
        assert!(parse(br#"{"status":"ok"}"#, None, usize::MAX).is_err());
        assert!(parse(br#"{"error":"fixture","data":[{"id":"not-a-model"}]}"#, None, 200).is_err());
        let data: Vec<_> = (0..300).map(|i| json!({"id": format!("model-{i}")})).collect();
        assert_eq!(parse(json!({"data":data}).to_string().as_bytes(), None, 200).unwrap().len(), 200);
    }
}
