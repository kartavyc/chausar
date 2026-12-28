//! Bounded model catalogues from OpenAI-compatible servers.

use super::{
    chat::{Chat, Flavour},
    http,
    wire::Wire,
};
use crate::{fault, runtime::ModelInfo};
use chausar_kernel::Secret;
use reqwest::Response;
use serde_json::Value;
use std::collections::HashSet;

pub(crate) fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 256
        && id != "usual"
        && id.trim() == id
        && !id.chars().any(char::is_control)
        && fault::scrub(id) == id
}

pub(crate) async fn read(response: Response, key: Option<&Secret>, limit: usize) -> Option<Vec<ModelInfo>> {
    parse(&http::limited_body(response).await?, key, limit)
}

fn parse(body: &[u8], key: Option<&Secret>, limit: usize) -> Option<Vec<ModelInfo>> {
    let page: Value = serde_json::from_slice(body).ok()?;
    // Some gateways answer failures with HTTP 200 and include diagnostic data beside the error.
    if !page["error"].is_null() {
        return None;
    }
    // A compatible model catalogue must use one of the list envelopes we already understand.
    page.get("data").or_else(|| page.get("models"))?.as_array()?;
    let key = key.map(Secret::expose).filter(|key| !key.is_empty());
    let contains_key = |text: &str| key.is_some_and(|key| fault::contains_key(text, key));
    let mut seen = HashSet::new();
    Some(
        Chat(Flavour::Other)
            .models(&page)
            .into_iter()
            .filter(|m| valid_id(&m.id) && !contains_key(&m.id) && seen.insert(m.id.clone()))
            .take(limit)
            .map(|mut m| {
                if m.name.len() > 256
                    || m.name.chars().any(char::is_control)
                    || contains_key(&m.name)
                    || fault::scrub(&m.name) != m.name
                {
                    m.name.clone_from(&m.id);
                }
                m
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
        assert!(parse(br#"{"status":"ok"}"#, None, usize::MAX).is_none());
        assert!(parse(br#"{"error":"fixture","data":[{"id":"not-a-model"}]}"#, None, 200).is_none());
        let data: Vec<_> = (0..300).map(|i| json!({"id": format!("model-{i}")})).collect();
        assert_eq!(parse(json!({"data":data}).to_string().as_bytes(), None, 200).unwrap().len(), 200);
    }
}
