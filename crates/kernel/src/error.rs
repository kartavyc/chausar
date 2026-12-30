//! One structured error for every layer. `message` is written for the owner, `recovery` for whoever
//! (person or agent) has to act next, and `detail` is for logs and diagnostics only.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    InvalidInput,
    NotFound,
    Conflict,
    /// The state machine does not allow this event now.
    NotAllowedNow,
    /// Policy refused it outright.
    Denied,
    /// Policy wants the owner. `data.approval_id` names the request.
    ApprovalRequired,
    /// A provider or connector needs signing in. `data.connector` or `data.provider` names it.
    AuthRequired,
    /// A dependency is missing (a tool, an integration, a binary). `data.need` names it.
    Missing,
    RateLimited,
    BudgetExceeded,
    Unavailable,
    Timeout,
    Cancelled,
    /// We dispatched something external and cannot tell whether it happened. Never retry blindly.
    Uncertain,
    Internal,
}

impl Code {
    /// Whether repeating the same call later can succeed without anyone changing anything.
    pub fn is_transient(self) -> bool {
        matches!(self, Code::RateLimited | Code::Unavailable | Code::Timeout)
    }
}

#[derive(Debug, Clone, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[error("{message}")]
pub struct Error {
    pub code: Code,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
    /// Never sent to ordinary screens; kept for logs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl Error {
    pub fn new(code: Code, message: impl Into<String>) -> Self {
        Self { code, message: message.into(), recovery: None, data: None, detail: None }
    }
    pub fn recovery(mut self, text: impl Into<String>) -> Self {
        self.recovery = Some(text.into());
        self
    }
    pub fn data(mut self, data: serde_json::Value) -> Self {
        self.data = Some(data);
        self
    }
    pub fn detail(mut self, detail: impl std::fmt::Display) -> Self {
        self.detail = Some(crate::redact::text(&detail.to_string()));
        self
    }
    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(Code::InvalidInput, message)
    }
    pub fn not_found(what: &str, id: &str) -> Self {
        Self::new(Code::NotFound, format!("That {what} no longer exists.")).detail(format!("{what} {id}"))
    }
    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new(Code::Conflict, message)
    }
    pub fn missing(need: &str, message: impl Into<String>) -> Self {
        Self::new(Code::Missing, message).data(serde_json::json!({ "need": need }))
    }
    pub fn unavailable(message: impl Into<String>) -> Self {
        Self::new(Code::Unavailable, message)
    }
    pub fn internal(detail: impl std::fmt::Display) -> Self {
        Self::new(Code::Internal, "Something went wrong inside Chausar.")
            .recovery("Try again. If it keeps happening, export diagnostics from Settings.")
            .detail(detail)
    }
}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        match &e {
            rusqlite::Error::SqliteFailure(f, _) if f.code == rusqlite::ErrorCode::ConstraintViolation => {
                Error::conflict("That conflicts with something already saved.").detail(e)
            }
            rusqlite::Error::SqliteFailure(f, _)
                if matches!(
                    f.code,
                    rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked
                ) =>
            {
                Error::unavailable("Chausar's data is busy. Try again in a moment.").detail(e)
            }
            rusqlite::Error::SqliteFailure(f, _) if f.code == rusqlite::ErrorCode::DiskFull => {
                Error::unavailable("The disk is full, so Chausar cannot save anything.")
                    .recovery(
                        "Free some space on this computer; nothing was lost and work resumes by itself.",
                    )
                    .detail(e)
            }
            _ => Error::internal(e),
        }
    }
}
impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::internal(format!("json: {e}"))
    }
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        match e.kind() {
            std::io::ErrorKind::NotFound => Error::new(Code::NotFound, "That file is not there.").detail(e),
            std::io::ErrorKind::PermissionDenied => {
                Error::new(Code::Denied, "Chausar is not allowed to open that file.")
                    .recovery("Give Chausar access to the folder, or choose another one.")
                    .detail(e)
            }
            _ => Error::internal(e),
        }
    }
}
impl From<tokio::task::JoinError> for Error {
    fn from(e: tokio::task::JoinError) -> Self {
        if e.is_cancelled() { Error::new(Code::Cancelled, "Stopped.") } else { Error::internal(e) }
    }
}
