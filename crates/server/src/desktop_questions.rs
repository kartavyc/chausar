//! The engine and native launcher share an installation grant under the engine home.
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{Code, Error, Kernel, Result};
use serde::Deserialize;

pub const KEY_START: &str = "desktop-page:";
/// The exclusive upper bound for a prefix lookup of saved question keys.
pub const KEY_END: &str = "desktop-page;";
const UNAVAILABLE: &str = "This desktop page is no longer available.";

pub fn unavailable() -> Error {
    Error::new(Code::NotFound, UNAVAILABLE)
}

fn hex_id(value: &str) -> bool {
    value.len() == 32 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

fn launcher_id(id: &str) -> bool {
    id.strip_prefix("pageapp_").is_some_and(|value| {
        value.len() == 32 && value.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

pub fn request_parts(key: &str) -> Option<(&str, &str)> {
    let (id, request) = key.split_once(':')?;
    (launcher_id(id) && hex_id(request)).then_some((id, request))
}

pub fn reserved_key(key: &str) -> bool {
    key.starts_with(KEY_START) || request_parts(key).is_some()
}

fn stem(id: &str, scope: &str) -> String {
    format!("{KEY_START}{id}:{scope}")
}

pub fn key_range(id: &str, scope: &str) -> (String, String) {
    let stem = stem(id, scope);
    (format!("{stem}:"), format!("{stem};"))
}

pub fn key(id: &str, scope: &str, request: &str) -> String {
    format!("{}:{request}", stem(id, scope))
}

pub fn bound_scope(key: &str) -> Option<(&str, &str)> {
    let (id, rest) = key.strip_prefix(KEY_START)?.split_once(':')?;
    let (scope, request) = rest.rsplit_once(':')?;
    (launcher_id(id) && hex_id(request)).then_some((id, scope))
}

#[derive(Deserialize)]
pub struct Target {
    pub id: String,
    pub page: String,
    pub version: u32,
}

#[derive(Deserialize)]
pub struct Grant {
    pub id: String,
    pub target: Target,
    pub workspace: String,
    pub scope: String,
    approved: Vec<Ability>,
    pub revision: Option<String>,
    pub ask_epoch: Option<String>,
    #[serde(default)]
    pub owner: Option<String>,
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Ability {
    Ask,
    Notify,
}

impl Grant {
    pub fn read(k: &Kernel, id: &str) -> Result<Self> {
        let grant = Self::installed(k, id)?;
        if !grant.can_ask() {
            return Err(unavailable());
        }
        Ok(grant)
    }

    /// A later yes on the same version must not resume an earlier, withdrawn question.
    pub fn question_scope(&self) -> String {
        match &self.ask_epoch {
            Some(epoch) => format!("{}-{epoch}", self.scope),
            None => self.scope.clone(),
        }
    }

    pub fn can_ask(&self) -> bool {
        self.approved.contains(&Ability::Ask)
    }

    pub fn can_notify(&self) -> bool {
        self.approved.contains(&Ability::Notify)
    }

    /// For owner inspection only. Question execution must use read().
    pub fn installed(k: &Kernel, id: &str) -> Result<Self> {
        if !launcher_id(id) {
            return Err(unavailable());
        }
        let root = k.home().root().join("desktop-pages");
        let file = root.join(format!("{id}.json"));
        if !std::fs::symlink_metadata(root).is_ok_and(|m| m.is_dir())
            || !std::fs::symlink_metadata(&file).is_ok_and(|m| m.is_file())
        {
            return Err(unavailable());
        }
        let bytes = std::fs::read(file).map_err(|_| unavailable())?;
        let grant: Self = serde_json::from_slice(&bytes).map_err(|_| unavailable())?;
        if grant.id != id {
            return Err(unavailable());
        }
        Ok(grant)
    }
}

/// The dashboards module checks the current version, workspace and account for a saved grant.
/// The agent runner uses the same check even when the desktop app is closed.
pub struct Check(pub fn(&Kernel, &Connection, &str, &str) -> Result<()>);
