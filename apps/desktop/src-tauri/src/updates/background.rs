//! Optional staging only. Keep the same updater object for signature checks and install.
use futures_util::future::{Either, select};
use reqwest::{Client, Response, StatusCode, redirect};
use std::future::Future;
use std::pin::pin;
use std::time::Duration;
use tauri_plugin_updater::Update;

const MAX_BYTES: usize = 256 * 1024 * 1024;

pub(super) async fn download(package: &Update, stop: impl Future<Output = ()>) -> Option<Vec<u8>> {
    let request = async {
        let response = Client::builder()
            .https_only(true)
            .redirect(redirect::Policy::custom(|attempt| {
                if attempt.previous().len() < 5 && super::safe_url(attempt.url()) {
                    attempt.follow()
                } else {
                    attempt.stop()
                }
            }))
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(180))
            .build()
            .ok()?
            .get(package.download_url.clone())
            .header(reqwest::header::ACCEPT, "application/octet-stream")
            .header(reqwest::header::USER_AGENT, concat!("Chausar/", env!("CARGO_PKG_VERSION")))
            .send()
            .await
            .ok()?;
        let bytes = bounded(response).await?;
        package.verify(&bytes).ok()?;
        Some(bytes)
    };
    until_stopped(stop, request).await
}

async fn until_stopped<T>(
    stop: impl Future<Output = ()>,
    request: impl Future<Output = Option<T>>,
) -> Option<T> {
    match select(pin!(stop), pin!(request)).await {
        Either::Left(_) => None,
        Either::Right((result, _)) => result,
    }
}

fn allowed_size(length: Option<u64>) -> Option<usize> {
    usize::try_from(length?).ok().filter(|n| (1..=MAX_BYTES).contains(n))
}

async fn bounded(mut response: Response) -> Option<Vec<u8>> {
    if response.status() != StatusCode::OK {
        return None;
    }
    let size = allowed_size(response.content_length())?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(size).ok()?;
    while let Some(chunk) = response.chunk().await.ok()? {
        if chunk.len() > size - bytes.len() {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    (bytes.len() == size).then_some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::{pending, ready};
    use tokio::runtime::Builder;
    use tokio::sync::Notify;

    #[test]
    fn reject_unknown_or_excessive_lengths_before_allocating() {
        for length in [None, Some(0), Some(MAX_BYTES as u64 + 1), Some(u64::MAX)] {
            assert_eq!(allowed_size(length), None);
        }
        assert_eq!(allowed_size(Some(1)), Some(1));
        assert_eq!(allowed_size(Some(MAX_BYTES as u64)), Some(MAX_BYTES));
    }

    #[test]
    fn only_a_complete_bounded_release_can_reach_verification() {
        let rt = Builder::new_current_thread().build().unwrap();
        let response = |status, body: &'static str| {
            let raw = tauri::http::Response::builder().status(status).body(body).unwrap();
            Response::from(raw)
        };
        assert_eq!(rt.block_on(bounded(response(200, "abc"))), Some(b"abc".to_vec()));
        assert!(rt.block_on(bounded(response(200, ""))).is_none());
        assert!(rt.block_on(bounded(response(206, "abc"))).is_none());
        assert!(rt.block_on(bounded(response(302, "abc"))).is_none());
    }

    #[test]
    fn withdrawal_before_or_during_download_drops_unfinished_work() {
        let rt = Builder::new_current_thread().build().unwrap();
        let cancel = Notify::new();
        let stopped = cancel.notified();
        cancel.notify_waiters();
        assert_eq!(rt.block_on(until_stopped(stopped, ready(Some(1)))), None);
        assert_eq!(
            rt.block_on(until_stopped(cancel.notified(), async {
                cancel.notify_waiters();
                pending::<Option<u8>>().await
            })),
            None
        );
        assert_eq!(rt.block_on(until_stopped(cancel.notified(), ready(Some(1)))), Some(1));
    }
}
