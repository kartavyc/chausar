use chausar_kernel::{Dispatch, Error, Result};
use chausar_net::{Guard, Url};
use reqwest::{Client, Method, StatusCode};
use serde_json::{Value, json};
use std::{net::IpAddr, time::Duration};

const COLLECTION: &str = "/v1/conversation-memory";
const TIMEOUT: Duration = Duration::from_secs(10);

pub(super) fn destination(input: &str, allow_local: bool) -> Result<String> {
    let invalid = || {
        Error::invalid("Enter the HTTPS origin of your memory service, without a path, query or credentials.")
    };
    let url = Url::parse(input.trim()).map_err(|_| invalid())?;
    if !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
        || url.host_str().is_none()
    {
        return Err(invalid());
    }
    if loopback(&url) {
        if !allow_local {
            return Err(Error::invalid("Choose a loopback memory service from the engine's own desktop."));
        }
    } else if url.scheme() != "https" || address(&url).is_some_and(chausar_net::blocked) {
        return Err(invalid());
    }
    if !matches!(url.scheme(), "https" | "http") {
        return Err(invalid());
    }
    Ok(url.origin().ascii_serialization())
}

pub(super) fn collection(origin: &str) -> String {
    format!("{origin}{COLLECTION}")
}

fn address(url: &Url) -> Option<IpAddr> {
    url.host_str()?.trim_matches(['[', ']']).parse().ok()
}

fn loopback(url: &Url) -> bool {
    address(url).is_some_and(|ip| ip.is_loopback())
}

pub(super) async fn prepare(origin: &str, id: &str) -> Result<(Client, Url)> {
    let url = Url::parse(&format!("{}/{id}", collection(origin))).map_err(Error::internal)?;
    let mut guard = Guard::default();
    if loopback(&url) {
        guard.allowed_hosts.extend(url.host_str().map(|host| host.trim_matches(['[', ']']).to_string()));
    }
    let addrs = tokio::time::timeout(TIMEOUT, chausar_net::resolve(&url, &guard))
        .await
        .map_err(|_| unreachable())??;
    Ok((chausar_net::pinned(&url, &addrs, TIMEOUT)?, url))
}

fn unreachable() -> Error {
    Error::unavailable("The memory service could not be reached.")
        .recovery("Check the service address and try again.")
}

fn unconfirmed() -> Error {
    Error::unavailable("The memory service did not confirm the request.")
}

pub(super) async fn request(client: Client, url: Url, body: Option<Value>) -> Dispatch {
    let request = match body {
        Some(body) => client.request(Method::PUT, url).json(&body),
        None => client.request(Method::DELETE, url),
    };
    match request.send().await.map(|response| response.status()) {
        Ok(StatusCode::OK | StatusCode::CREATED | StatusCode::NO_CONTENT) => Dispatch::Confirmed(json!({})),
        // The service protocol requires these responses to mean that nothing changed.
        Ok(
            StatusCode::BAD_REQUEST
            | StatusCode::UNAUTHORIZED
            | StatusCode::FORBIDDEN
            | StatusCode::NOT_FOUND
            | StatusCode::METHOD_NOT_ALLOWED
            | StatusCode::PAYLOAD_TOO_LARGE
            | StatusCode::UNSUPPORTED_MEDIA_TYPE
            | StatusCode::UNPROCESSABLE_ENTITY
            | StatusCode::TOO_MANY_REQUESTS,
        ) => Dispatch::Rejected(
            Error::unavailable("The memory service refused the request.")
                .recovery("Check the memory service and try again."),
        ),
        Err(e) if e.is_connect() => Dispatch::Rejected(unreachable()),
        _ => Dispatch::Unknown(unconfirmed().message),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn destinations_are_origins_without_credentials() {
        let origin = "https://memory.example/";
        assert_eq!(destination(origin, false).unwrap(), "https://memory.example");
        let loopback = "http://127.0.0.1:9090";
        assert_eq!(destination(loopback, true).unwrap(), loopback);
        assert!(destination(loopback, false).is_err());
        for refused in [
            "https://memory.example/inbox",
            "https://memory.example/?workspace=orchard",
            "https://memory.example/#garden",
            "https://orchard@memory.example",
            "http://memory.example",
            "https://10.0.0.1",
        ] {
            assert!(destination(refused, true).is_err(), "{refused}");
        }
    }
}
