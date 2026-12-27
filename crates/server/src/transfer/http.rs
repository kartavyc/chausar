//! The file itself goes over plain HTTP, streamed, never through an operation's input:
//!
//! - `GET /transfer/out/{token}`: download a file `transfer.export` made. The token is a one-time
//!   capability; only its hash is kept.
//! - `POST /transfer/in` with header `x-chausar-size: <bytes>` starts an upload and returns its id;
//!   `PUT /transfer/in/{id}?offset=<n>` sends more from where it stopped; `GET /transfer/in/{id}`
//!   says how much has arrived. The owner only.

use crate::{ApiError, App};
use axum::Json;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Response};
use chausar_kernel::rusqlite::{OptionalExtension, params};
use chausar_kernel::{Actor, Code, Error, new_id};
use futures::StreamExt;
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

/// The largest file this engine takes.
pub const MAX_FILE: u64 = 1 << 40;

pub fn routes(app: App) -> axum::Router {
    use axum::routing::{get, post};
    axum::Router::new()
        .route("/transfer/out/{token}", get(download))
        .route("/transfer/in", post(start))
        .route("/transfer/in/{id}", get(status).put(more))
        .layer(axum::extract::DefaultBodyLimit::disable())
        .with_state(app)
}

fn only_owner(app: &App, headers: &HeaderMap) -> Result<(), ApiError> {
    match app.who(headers)? {
        Actor::Owner => Ok(()),
        _ => Err(ApiError(Error::new(Code::Denied, "Only the owner can bring a workspace in."))),
    }
}

async fn download(
    State(app): State<App>,
    Path(token): Path<String>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let hash = hex::encode(Sha256::digest(token.as_bytes()));
    let now = app.k.now();
    let found: Option<(String, i64)> = app.k.db().read(|c| {
        Ok(c.query_row(
            "SELECT id, size FROM transfer_files WHERE token_hash=? AND direction='out' AND done=1 AND expires_at>?",
            params![hash, now],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?)
    })?;
    let Some((id, size)) = found else {
        return Err(ApiError(
            Error::new(Code::NotFound, "This download link is no longer valid.")
                .recovery("Export the workspace again."),
        ));
    };
    let mut f = tokio::fs::File::open(super::path_of(&app.k, &id)?).await.map_err(Error::from)?;
    // `Range: bytes=<from>-` goes on from where a broken download stopped.
    let from = headers
        .get(header::RANGE)
        .and_then(|h| h.to_str().ok())
        .and_then(|r| r.strip_prefix("bytes="))
        .and_then(|r| r.strip_suffix('-'))
        .and_then(|n| n.parse::<u64>().ok())
        .filter(|n| *n <= size as u64);
    if let Some(n) = from {
        tokio::io::AsyncSeekExt::seek(&mut f, std::io::SeekFrom::Start(n)).await.map_err(Error::from)?;
    }
    let body = Body::from_stream(tokio_util::io::ReaderStream::with_capacity(f, 1 << 20));
    let start = from.unwrap_or(0);
    let mut res = (
        [
            (header::CONTENT_TYPE, "application/x-chausar-workspace".to_string()),
            (header::CONTENT_LENGTH, (size as u64 - start).to_string()),
            (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{id}.chausar\"")),
            (header::ACCEPT_RANGES, "bytes".to_string()),
        ],
        body,
    )
        .into_response();
    if from.is_some() {
        *res.status_mut() = axum::http::StatusCode::PARTIAL_CONTENT;
        res.headers_mut().insert(
            header::CONTENT_RANGE,
            axum::http::HeaderValue::from_str(&format!(
                "bytes {start}-{}/{size}",
                (size as u64).saturating_sub(1)
            ))
            .map_err(|e| Error::internal(e.to_string()))?,
        );
    }
    Ok(res)
}

async fn start(
    State(app): State<App>,
    headers: HeaderMap,
    body: Body,
) -> Result<Json<serde_json::Value>, ApiError> {
    only_owner(&app, &headers)?;
    let size: u64 = headers
        .get("x-chausar-size")
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| ApiError(Error::invalid("Say how large the file is (x-chausar-size).")))?;
    if size > MAX_FILE {
        return Err(ApiError(Error::invalid("This file is larger than Chausar takes.")));
    }
    if super::free_space(app.k.home().root()) < size.saturating_mul(2) {
        return Err(ApiError(
            Error::new(Code::Unavailable, "There is not enough free space on this computer for this file.")
                .recovery("Free some space, then try again."),
        ));
    }
    let id = new_id("xfr");
    app.k.db().write(|tx| {
        tx.execute(
            "INSERT INTO transfer_files(id,direction,name,size,done,created_at,expires_at) VALUES(?,'in','upload',?,0,?,?)",
            params![id, size as i64, tx.now, tx.now + super::KEEP_FILES],
        )?;
        Ok(())
    })?;
    tokio::fs::File::create(super::path_of(&app.k, &id)?.with_extension("part"))
        .await
        .map_err(Error::from)?;
    let got = append(&app, &id, 0, body).await?;
    Ok(Json(json!({ "ok": { "id": id, "size": size, "received": got } })))
}
#[derive(Deserialize)]
struct Offset {
    offset: u64,
}
async fn more(
    State(app): State<App>,
    Path(id): Path<String>,
    Query(o): Query<Offset>,
    headers: HeaderMap,
    body: Body,
) -> Result<Json<serde_json::Value>, ApiError> {
    only_owner(&app, &headers)?;
    let got = append(&app, &id, o.offset, body).await?;
    Ok(Json(json!({ "ok": { "id": id, "received": got } })))
}
async fn status(
    State(app): State<App>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    only_owner(&app, &headers)?;
    let (size, done) = expected(&app, &id)?;
    let p = super::path_of(&app.k, &id)?;
    let received =
        if done { size } else { std::fs::metadata(p.with_extension("part")).map_or(0, |m| m.len()) };
    Ok(Json(json!({ "ok": { "id": id, "size": size, "received": received, "done": done } })))
}
fn expected(app: &App, id: &str) -> Result<(u64, bool), ApiError> {
    let r: Option<(i64, bool)> = app.k.db().read(|c| {
        Ok(c.query_row("SELECT size, done FROM transfer_files WHERE id=? AND direction='in'", [id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .optional()?)
    })?;
    r.map(|(s, d)| (s as u64, d)).ok_or_else(|| ApiError(Error::not_found("upload", id)))
}
/// Add to an upload at `offset`, which must be where it stopped. Finishes it at its size.
async fn append(app: &App, id: &str, offset: u64, body: Body) -> Result<u64, ApiError> {
    let (size, done) = expected(app, id)?;
    if done {
        return Ok(size);
    }
    let part = super::path_of(&app.k, id)?.with_extension("part");
    let have = tokio::fs::metadata(&part).await.map_err(Error::from)?.len();
    if offset != have {
        return Err(ApiError(
            Error::conflict(format!("This upload has {have} bytes; go on from there."))
                .data(json!({ "received": have })),
        ));
    }
    let mut f = tokio::fs::OpenOptions::new().append(true).open(&part).await.map_err(Error::from)?;
    let mut n = have;
    let mut stream = body.into_data_stream();
    while let Some(chunk) = stream.next().await {
        let Ok(chunk) = chunk else { break };
        n += chunk.len() as u64;
        if n > size {
            return Err(ApiError(Error::invalid("More arrived than the file's size.")));
        }
        f.write_all(&chunk).await.map_err(Error::from)?;
    }
    f.flush().await.map_err(Error::from)?;
    f.sync_all().await.map_err(Error::from)?;
    if n == size {
        tokio::fs::rename(&part, super::path_of(&app.k, id)?).await.map_err(Error::from)?;
        app.k.db().write(|tx| Ok(tx.execute("UPDATE transfer_files SET done=1 WHERE id=?", [id])?))?;
    }
    Ok(n)
}
