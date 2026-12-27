//! A named key uses the native adapter for its service, never the default account's address,
//! vault entry or usage history. An owner-supplied server is a separate kind of connection.
use crate::{fault, models::Kind};
use chausar_kernel::{Error, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum AccountService {
    OpenAI,
    Anthropic,
    Gemini,
    OpenRouter,
}

impl AccountService {
    pub fn kind(self) -> Kind {
        match self {
            Self::OpenAI => Kind::OpenAi,
            Self::Anthropic => Kind::Anthropic,
            Self::Gemini => Kind::Gemini,
            Self::OpenRouter => Kind::OpenRouter,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::OpenAI => "OpenAI",
            Self::Anthropic => "Anthropic",
            Self::Gemini => "Google Gemini",
            Self::OpenRouter => "OpenRouter",
        }
    }
}

pub fn model_id(value: &str) -> Result<Option<String>> {
    let m = value.trim();
    if m.is_empty() {
        return Ok(None);
    }
    if m.len() > 256 || m == "usual" || m.chars().any(char::is_control) || fault::scrub(m) != m {
        return Err(Error::invalid("Enter a model name of up to 256 characters without a key or password."));
    }
    Ok(Some(m.into()))
}

/// Catch keys pasted into the wrong field before a label or a server address is persisted.
pub fn safe_label(key: Option<&str>, fields: &[&str]) -> Result<()> {
    if let Some(k) = key.map(str::trim).filter(|k| k.len() >= 6)
        && fields.iter().any(|v| v.contains(k))
    {
        return Err(Error::invalid("Put the key only in the key field."));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manage::{
        roster::Listed,
        store::{ProviderKind, Reach},
    };

    #[test]
    fn a_named_account_reopens_with_the_same_native_protocol_as_the_builtin() {
        for (service, native) in [
            (AccountService::OpenAI, Kind::OpenAi),
            (AccountService::Anthropic, Kind::Anthropic),
            (AccountService::Gemini, Kind::Gemini),
            (AccountService::OpenRouter, Kind::OpenRouter),
        ] {
            let reach = Reach { service: Some(service), scoped: true, custom: true, ..Reach::default() };
            let reopened: Reach = serde_json::from_value(serde_json::to_value(&reach).unwrap()).unwrap();
            let account = Listed::custom("provider_fixture", service.label(), &reopened);
            assert_eq!(account.kind, ProviderKind::Api);
            assert_eq!(account.api(), Some(native));
            assert!(reopened.scoped && reopened.base_url.is_empty());
        }
    }
}
