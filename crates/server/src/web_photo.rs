//! An explicitly requested web photo. Never give the webview a remote image URL.

use base64::{Engine as _, engine::general_purpose::STANDARD};
use chausar_kernel::{Error, Result};
use chausar_net::{Guard, Request, Url};
use std::time::Duration;

pub fn public_https(raw: &str) -> Option<Url> {
    if !raw.starts_with("https://")
        || raw.len() > 2048
        || raw.chars().any(|c| c.is_whitespace() || c.is_control() || c == '\\')
        || raw[8..].split(['/', '?', '#']).next()?.contains('@')
    {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    let host = url.domain()?;
    let suffix = host.rsplit_once('.')?.1;
    if url.as_str().len() > 2048
        || url.port().is_some()
        || matches!(
            suffix,
            "" | "alt"
                | "arpa"
                | "corp"
                | "home"
                | "internal"
                | "intranet"
                | "lan"
                | "local"
                | "localdomain"
                | "localhost"
                | "onion"
                | "private"
        )
    {
        return None;
    }
    Some(url)
}

/// Return only a small raster image. DNS results are checked and pinned by net.
/// Same-origin redirects keep the request on the site the reader chose.
pub async fn load(url: Url) -> Result<String> {
    const LIMIT: Duration = Duration::from_secs(12);
    let unavailable = || Error::unavailable("Could not load this product photo.");
    let mut req = Request::get(public_https(url.as_str()).ok_or_else(unavailable)?);
    req.timeout = LIMIT;
    req.max_bytes = 1024 * 1024;
    let response = tokio::time::timeout(LIMIT, chausar_net::send_same_origin(req, &Guard::default()))
        .await
        .map_err(|_| unavailable())?
        .map_err(|_| unavailable())?;
    let mime = response.header("content-type").and_then(|s| s.split(';').next());
    let data = response.body.as_slice();
    let mime =
        raster(mime, data).filter(|_| (200..300).contains(&response.status)).ok_or_else(unavailable)?;
    Ok(format!("data:{mime};base64,{}", STANDARD.encode(data)))
}

fn raster(mime: Option<&str>, data: &[u8]) -> Option<&'static str> {
    match mime {
        Some("image/png") if data.starts_with(b"\x89PNG\r\n\x1a\n") => Some("image/png"),
        Some("image/jpeg") if data.starts_with(b"\xff\xd8\xff") => Some("image/jpeg"),
        Some("image/webp") if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") => {
            Some("image/webp")
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn photo_sources_exclude_local_names_literal_addresses_and_credentials() {
        for address in [
            "http://photos.example/a.png",
            "https://localhost/a.png",
            "https://files.local/a.png",
            "https://127.0.0.1/a.png",
            "https://2130706433/a.png",
            "https://[::ffff:127.0.0.1]/a.png",
            "https://@photos.example/a.png",
            "https://user@photos.example/a.png",
            "https://photos.example:8080/a.png",
        ] {
            assert!(public_https(address).is_none(), "{address}");
        }
        assert_eq!(public_https("https://photos.example/a.png").unwrap().host_str(), Some("photos.example"));
    }

    #[test]
    fn only_a_raster_matching_its_content_type_can_be_displayed() {
        assert_eq!(raster(Some("image/png"), b"\x89PNG\r\n\x1a\n"), Some("image/png"));
        assert_eq!(raster(Some("image/webp"), b"RIFF\0\0\0\0WEBP"), Some("image/webp"));
        assert_eq!(raster(Some("image/png"), b"<svg></svg>"), None);
        assert_eq!(raster(Some("image/svg+xml"), b"<svg></svg>"), None);
        assert_eq!(raster(Some("image/jpeg"), b"<html></html>"), None);
    }
}
