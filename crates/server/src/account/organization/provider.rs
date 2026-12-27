use super::{GoogleWorkspace, Phase};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chausar_kernel::{Error, Result, Secret};
use chausar_net::Url;
use reqwest::{Client, Response, redirect};
use serde::{Deserialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::time::Duration;

pub(super) const AUTHORIZE: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN: &str = "https://oauth2.googleapis.com/token";
const USERINFO: &str = "https://openidconnect.googleapis.com/v1/userinfo";
const BODY_LIMIT: usize = 16 * 1024;

pub(super) fn random() -> Result<String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes)
        .map_err(|_| Error::internal("organization sign-in randomness unavailable"))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

pub(super) fn challenge(verifier: &Secret) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.expose().as_bytes()))
}

pub(super) fn authorization(
    config: &GoogleWorkspace,
    state: &str,
    verifier: &Secret,
    return_to: &str,
) -> Url {
    let mut url = Url::parse(AUTHORIZE).expect("fixed Google authorization URL");
    url.query_pairs_mut()
        .append_pair("client_id", &config.client_id)
        .append_pair("response_type", "code")
        .append_pair("scope", "openid email")
        .append_pair("redirect_uri", return_to)
        .append_pair("state", state)
        .append_pair("code_challenge", &challenge(verifier))
        .append_pair("code_challenge_method", "S256")
        .append_pair("hd", &config.domain)
        .append_pair("prompt", "select_account");
    url
}

#[derive(Deserialize)]
struct Token {
    access_token: String,
    token_type: String,
}

#[derive(Deserialize)]
struct Identity {
    sub: String,
    email: String,
    email_verified: bool,
    hd: String,
}

fn verified_mailbox(identity: Identity, domain: &str) -> Option<String> {
    if !identity.email_verified || identity.sub.is_empty() || !identity.hd.eq_ignore_ascii_case(domain) {
        return None;
    }
    let email = super::super::address(&identity.email).ok()?.text();
    email.rsplit_once('@')?.1.eq_ignore_ascii_case(domain).then_some(email)
}

#[derive(Clone)]
pub(super) struct Provider {
    client: Client,
    token: String,
    userinfo: String,
}

impl Provider {
    fn new(token: String, userinfo: String, https_only: bool) -> Result<Self> {
        let client = Client::builder()
            .https_only(https_only)
            .no_proxy()
            .redirect(redirect::Policy::none())
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|_| Error::internal("organization sign-in client unavailable"))?;
        Ok(Self { client, token, userinfo })
    }

    pub(super) fn google() -> Result<Self> {
        Self::new(TOKEN.into(), USERINFO.into(), true)
    }

    #[cfg(test)]
    pub(super) fn local(url: &str) -> Self {
        Self::new(format!("{url}/token"), format!("{url}/userinfo"), false).unwrap()
    }

    pub(super) async fn verify(
        &self,
        config: &GoogleWorkspace,
        code: Secret,
        verifier: &Secret,
        return_to: &str,
    ) -> Phase {
        let form = [
            ("grant_type", "authorization_code"),
            ("client_id", &config.client_id),
            ("client_secret", config.client_secret.expose()),
            ("code", code.expose()),
            ("code_verifier", verifier.expose()),
            ("redirect_uri", return_to),
        ];
        let Ok(response) = self.client.post(&self.token).form(&form).send().await else {
            return Phase::Failed;
        };
        let Some(token) = bounded_json::<Token>(response).await else { return Phase::Failed };
        let token_secret = Secret::new(token.access_token);
        if !token.token_type.eq_ignore_ascii_case("Bearer") || token_secret.expose().is_empty() {
            return Phase::Failed;
        }
        // Only Google receives the access token, and only its TLS-authenticated UserInfo
        // response can vouch for the hosted domain and verified mailbox. Never read an
        // identity out of the browser callback or an unverified JWT.
        let Ok(response) = self.client.get(&self.userinfo).bearer_auth(token_secret.expose()).send().await
        else {
            return Phase::Failed;
        };
        let Some(identity) = bounded_json::<Identity>(response).await else { return Phase::Rejected };
        verified_mailbox(identity, &config.domain).map_or(Phase::Rejected, Phase::Verified)
    }
}

async fn bounded_json<T: DeserializeOwned>(mut response: Response) -> Option<T> {
    if !response.status().is_success() || response.content_length().is_some_and(|n| n > BODY_LIMIT as u64) {
        return None;
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if body.len() + chunk.len() > BODY_LIMIT {
            return None;
        }
        body.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&body).ok()
}
