//! Public, read-only marketplace previews. The marketplace owns the grants and rendering.
use crate::Routes;
use axum::{
    Router,
    http::{StatusCode, Uri, header},
    response::{Html, IntoResponse, Response},
    routing::get,
};
use chausar_kernel::Kernel;

pub struct MarketPreview(pub fn(&Kernel, &str) -> Option<String>);

impl Routes for MarketPreview {
    fn routes(&self, k: &Kernel) -> Router {
        let render = self.0;
        let k = k.clone();
        let page = get(move |uri: Uri| {
            let k = k.clone();
            async move {
                // No path decoding, redirection, query parameters or reflected errors.
                let token = uri.path().strip_prefix("/market-preview/").unwrap_or_default();
                let body = if uri.query().is_none() && token.len() == 64 {
                    let token = token.to_owned();
                    tokio::task::spawn_blocking(move || render(&k, &token)).await.ok().flatten()
                } else {
                    None
                };
                response(body)
            }
        });
        Router::new()
            .route("/market-preview", page.clone())
            .route("/market-preview/", page.clone())
            .route("/market-preview/{*token}", page)
    }
}

fn response(body: Option<String>) -> Response {
    let (status, html) = match body {
        Some(body) => (StatusCode::OK, body),
        None => (StatusCode::NOT_FOUND, "<!doctype html><html lang=en><meta charset=utf-8><title>Chausar</title><p>Preview unavailable. Ask for a new link.</p><p lang=hi>पूर्वावलोकन उपलब्ध नहीं है। नया लिंक माँगें।</p></html>".into()),
    };
    (status, [
        (header::CACHE_CONTROL, "no-store"),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::HeaderName::from_static("x-robots-tag"), "noindex, nofollow, noarchive"),
        (header::CONTENT_SECURITY_POLICY, "default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'"),
    ], Html(html)).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_missing_and_valid_pages_are_private_and_inert() {
        for body in [None, Some("Preview".into())] {
            let expected = if body.is_some() { StatusCode::OK } else { StatusCode::NOT_FOUND };
            let r = response(body);
            assert_eq!(r.status(), expected);
            let h = r.headers();
            assert_eq!(h[header::CACHE_CONTROL], "no-store");
            assert_eq!(h[header::REFERRER_POLICY], "no-referrer");
            assert!(h["x-robots-tag"].to_str().unwrap().contains("noindex"));
            let policy = h[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
            assert!(policy.contains("default-src 'none'") && !policy.contains("script-src"));
        }
    }
}
