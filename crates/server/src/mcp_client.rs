//! The local task interface for independently authorized MCP clients.

pub(crate) use tasks::callback;
mod protocol;
mod tasks;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::http::{HeaderValue, header};
use axum::response::Response;
use axum::routing::post;
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{Kernel, Result, Tx};

/// The transport binds this request marker. Operation inputs never supply it.
pub const MCP_REQUEST_PREFIX: &str = "mcp:";
pub(crate) const PATH: &str = "/mcp/client";

type TaskAgent = fn(&Connection, &str, &str, &str) -> Result<Option<String>>;

/// Ownership and revocation are resolved by the module that owns the run records.
pub struct McpTaskWork {
    pub agent: TaskAgent,
    pub revoke: fn(&Tx, &str) -> Result<()>,
}

/// A queued or recovered run remains subject to the grant that started it.
pub fn mcp_run_current(tx: &Tx, client: &str, ws: &str, agent: &str) -> Result<bool> {
    crate::devices::model_keys::mcp_run_current(tx, client, ws, agent)
}

pub(crate) fn routes(k: Kernel) -> Router {
    Router::new()
        .route(PATH, post(protocol::handle))
        .merge(tasks::http::routes())
        .layer(DefaultBodyLimit::max(1024 * 1024))
        .layer(axum::middleware::map_response(|mut r: Response| async move {
            r.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            r
        }))
        .with_state(k)
}
