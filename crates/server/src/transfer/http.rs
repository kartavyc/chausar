//! The file itself goes over plain HTTP, streamed, never through an operation's input:
//!
//! - `GET /transfer/out/{token}`: a resumable workspace file or a single-use server ZIP.
//!   Only the hash of the download capability is kept.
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

fn only_owner(app: &App, headers: &HeaderMap) -> Result<Option<String>, ApiError> {
    let admission = app.admitted(headers)?;
    match admission.actor {
        Actor::Owner => Ok(admission.device),
        _ => Err(ApiError(Error::new(Code::Denied, "Only the owner can bring a workspace in."))),
    }
}

pub(super) fn upload_name(device: Option<&str>) -> String {
    device.map_or_else(|| "upload".into(), |id| format!("upload:{id}"))
}

async fn download(
    State(app): State<App>,
    Path(token): Path<String>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let hash = hex::encode(Sha256::digest(token.as_bytes()));
    let now = app.k.now();
    let found: Option<(String, i64, String)> = app.k.db().read(|c| {
        Ok(c.query_row(
            "SELECT id, size, name FROM transfer_files WHERE token_hash=? AND direction='out' AND done=1 AND expires_at>?",
            params![hash, now],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?)
    })?;
    let Some((id, size, name)) = found else {
        return Err(ApiError(
            Error::new(Code::NotFound, "This download link is no longer valid.")
                .recovery("Export the workspace again."),
        ));
    };
    let path = super::path_of(&app.k, &id)?;
    let mut f = tokio::fs::File::open(&path).await.map_err(Error::from)?;
    if let Some(device) = name.strip_prefix("instance:") {
        // A small ZIP has no resume protocol. Consume the link once, after rechecking a
        // joined owner's device in the same transaction. Workspace downloads still resume.
        app.k.db().write(|tx| {
            if !super::instance::current_owner(tx, device)?
                || tx.execute(
                    "UPDATE transfer_files SET token_hash=NULL WHERE id=? AND token_hash=? AND expires_at>?",
                    params![id, hash, tx.now],
                )? != 1
            {
                return Err(Error::new(Code::NotFound, "This download link is no longer valid."));
            }
            Ok(())
        })?;
        // The open handle lasts for the response. Tidy retries if removal has to wait.
        let _ = tokio::fs::remove_file(&path).await;
        let body = Body::from_stream(tokio_util::io::ReaderStream::new(f));
        return Ok((
            [
                (header::CONTENT_TYPE, "application/zip".to_string()),
                (header::CONTENT_LENGTH, size.to_string()),
                (header::CACHE_CONTROL, "private, no-store".to_string()),
                (header::CONTENT_DISPOSITION, "attachment; filename=\"chausar-transfer.zip\"".to_string()),
            ],
            body,
        )
            .into_response());
    }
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
    let device = only_owner(&app, &headers)?;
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
            "INSERT INTO transfer_files(id,direction,name,size,done,created_at,expires_at) VALUES(?,'in',?,?,0,?,?)",
            params![id, upload_name(device.as_deref()), size as i64, tx.now, tx.now + super::KEEP_FILES],
        )?;
        Ok(())
    })?;
    let mut options = tokio::fs::OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    options.mode(0o600);
    options.open(super::path_of(&app.k, &id)?.with_extension("part")).await.map_err(Error::from)?;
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
    let _ = only_owner(&app, &headers)?;
    let got = append(&app, &id, o.offset, body).await?;
    Ok(Json(json!({ "ok": { "id": id, "received": got } })))
}
async fn status(
    State(app): State<App>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    let _ = only_owner(&app, &headers)?;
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

#[cfg(test)]
#[tokio::test]
async fn instance_download_is_single_use_and_checks_the_exporting_device_again() {
    use crate::{OwnerToken, ServerModule, transfer};
    use chausar_kernel::{Clock, testkit};
    let k = testkit::open(
        testkit::temp_home(),
        Clock::manual(testkit::START),
        vec![Box::new(ServerModule::default())],
    );
    let app = App { k: k.clone(), gate: std::sync::Arc::new(OwnerToken("fixture".into())) };
    let id = new_id("xfr");
    std::fs::write(transfer::path_of(&k, &id).unwrap(), b"sample").unwrap();
    let token = k.db().write(|tx| {
        tx.execute("INSERT INTO devices(id,name,role,token_hash,created_at) VALUES('desk','Desk','owner','fixture',0)",[])?;
        tx.execute("INSERT INTO transfer_files(id,direction,name,size,done,created_at,expires_at)
                    VALUES(?,'out','instance:desk',6,1,?,?)",params![id,tx.now,tx.now+1000])?;
        transfer::out_token(tx,&id)
    }).unwrap();
    let get = || download(State(app.clone()), Path(token.clone()), HeaderMap::new());
    let role = |value: &str| {
        k.db()
            .write(|tx| {
                tx.execute("UPDATE devices SET role=? WHERE id='desk'", [value])?;
                Ok(())
            })
            .unwrap()
    };
    role("member");
    assert!(get().await.is_err());
    role("owner");
    let response = get().await.map_err(|e| e.0).unwrap();
    assert_eq!(response.headers()[header::CONTENT_TYPE], "application/zip");
    assert_eq!(axum::body::to_bytes(response.into_body(), 6).await.unwrap().as_ref(), b"sample");
    assert!(get().await.is_err());
}
