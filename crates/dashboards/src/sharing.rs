//! Public readers see one frozen report. No login cookie, passcode in the URL,
//! cached response or redirect. A new read always checks the original grant.
use crate::{Dashboards, hash, reader_state};
use axum::extract::{ConnectInfo, DefaultBodyLimit, Path, State};
use axum::http::{StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use axum::{Form, Router, routing::get};
use chausar_kernel::{Actor, Code, Ctx, DAY, Error, Kernel, Ms, Result};
use chausar_server::guard::RateLimit;
use rusqlite::{OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{net::SocketAddr, sync::Arc, time::Duration};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LinkProtection {
    Day,
    Week,
    Month,
}

impl LinkProtection {
    pub fn duration(self) -> Ms {
        match self {
            Self::Day => DAY,
            Self::Week => 7 * DAY,
            Self::Month => 30 * DAY,
        }
    }

    pub fn audience(self) -> &'static str {
        match self {
            Self::Day => "Readers need the link and passcode. Access ends after 24 hours.",
            Self::Week => "Readers need the link and passcode. Access ends after 7 days.",
            Self::Month => "Readers need the link and passcode. Access ends after 30 days.",
        }
    }
}

pub fn check(c: &Ctx, protection: Option<LinkProtection>) -> Result<()> {
    if protection.is_some() && !matches!(c.actor, Actor::Owner) {
        return Err(Error::new(Code::Denied, "Only the owner can create a link with a passcode."));
    }
    Ok(())
}

/// High-entropy machine-made codes only. A copied code works with or without spaces and dashes.
pub fn new_code() -> String {
    uuid::Uuid::new_v4().to_string().to_ascii_uppercase()
}

pub fn digest(token: &str, code: &str) -> String {
    let code: String = code.chars().filter(|ch| !matches!(ch, '-' | ' ')).collect();
    hash(&format!("report-v1:{token}:{}", code.to_ascii_uppercase()))
}

#[derive(Clone)]
struct Reader {
    k: Kernel,
    attempts: Arc<RateLimit>,
}
#[derive(Deserialize)]
struct Unlock {
    passcode: String,
}

impl chausar_server::Routes for Dashboards {
    fn routes(&self, k: &Kernel) -> Router {
        Router::new()
            .route("/p/{token}", get(open).post(unlock))
            .layer(DefaultBodyLimit::max(512))
            .with_state(Reader {
                k: k.clone(),
                attempts: Arc::new(RateLimit::new(8, 200, Duration::from_secs(60))),
            })
    }
}

enum Page {
    Report { html: String, pages: String, code_hash: Option<String> },
    Locked,
    Gone,
}

pub(super) const LIVE_SHARE: &str =
    "FROM dashboard_shares s JOIN dashboards d ON d.id=s.dashboard_id AND d.workspace_id=s.workspace_id
     WHERE s.token_hash=?1 AND s.revoked_at IS NULL AND d.archived_at IS NULL AND d.reviewer_revision IS NULL
       AND (s.expires_at IS NULL OR s.expires_at>?2)";

pub(super) fn token_hash(token: &str) -> Option<String> {
    (token.len() == 64 && token.bytes().all(|c| c.is_ascii_hexdigit())).then(|| hash(token))
}

fn lookup(k: &Kernel, token: &str, password: Option<&str>) -> Page {
    let Some(token_hash) = token_hash(token) else {
        return Page::Gone;
    };
    let code = password.map(|v| digest(token, v));
    k.db()
        .read(|db| {
            // Nothing from the report is selected for an unauthorised reader.
            Ok(db
                .query_row(
                    &format!(
                        "SELECT CASE WHEN (s.code_hash IS NULL AND s.expires_at IS NULL AND ?3 IS NULL)
                           OR (s.code_hash = ?3 AND s.expires_at IS NOT NULL) THEN s.html END,
                         s.reader_pages {LIVE_SHARE}"
                    ),
                    params![token_hash, k.now(), code],
                    |row| {
                        let Some(html) = row.get::<_, Option<String>>(0)? else { return Ok(Page::Locked) };
                        Ok(Page::Report { html, pages: row.get(1)?, code_hash: code.clone() })
                    },
                )
                .optional()?)
        })
        .ok()
        .flatten()
        .unwrap_or(Page::Gone)
}
/// Preview and delivery share the same reader controls. The proof is issued
/// only on successful unlock and no reader's private data is part of the HTML.
pub(super) fn with_reader(html: String, pages: &str, code_hash: Option<&str>) -> String {
    let Some((before, after)) = html.rsplit_once("</body>") else {
        return html;
    };
    let panel = reader_state::panel(pages, code_hash);
    format!("{before}{panel}</body>{after}")
}

fn report(html: String, pages: &str, code_hash: Option<&str>) -> Response {
    let mut response = respond(StatusCode::OK, with_reader(html, pages, code_hash));
    response
        .headers_mut()
        .insert(header::CONTENT_SECURITY_POLICY, chausar_server::headers::shared_page(reader_state::SCRIPT));
    response
}

fn respond(status: StatusCode, body: String) -> Response {
    let headers = [
        (header::CACHE_CONTROL, "no-store"),
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; style-src 'unsafe-inline'; img-src data:; form-action 'self'; frame-ancestors 'none'; base-uri 'none'",
        ),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::HeaderName::from_static("x-robots-tag"), "noindex, nofollow, noarchive"),
    ];
    (status, headers, Html(body)).into_response()
}
fn locked(status: StatusCode, message: &'static str) -> Response {
    respond(status, include_str!("unlock.html").replace("<!--status-->", message))
}
fn gone() -> Response {
    respond(StatusCode::NOT_FOUND, "This link is not available.".into())
}
async fn open(State(r): State<Reader>, Path(token): Path<String>) -> Response {
    match lookup(&r.k, &token, None) {
        Page::Report { html, pages, code_hash } => report(html, &pages, code_hash.as_deref()),
        Page::Locked => locked(StatusCode::OK, ""),
        Page::Gone => gone(),
    }
}
async fn unlock(
    State(r): State<Reader>,
    Path(token): Path<String>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Form(form): Form<Unlock>,
) -> Response {
    if r.attempts.check(peer.ip()).is_err() {
        let mut wait =
            locked(StatusCode::TOO_MANY_REQUESTS, "Too many attempts. Wait a minute and try again.");
        wait.headers_mut().insert(header::RETRY_AFTER, axum::http::HeaderValue::from_static("60"));
        return wait;
    }
    match lookup(&r.k, &token, Some(&form.passcode)) {
        Page::Report { html, pages, code_hash } => {
            r.attempts.success(peer.ip());
            report(html, &pages, code_hash.as_deref())
        }
        Page::Locked => {
            r.attempts.failure(peer.ip());
            locked(StatusCode::FORBIDDEN, "That passcode did not match. Check it and try again.")
        }
        Page::Gone => gone(),
    }
}
