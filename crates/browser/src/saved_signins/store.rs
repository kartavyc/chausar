use super::unavailable;
use chausar_kernel::vault::{BROWSER_SAVED_SIGNIN_PREFIX, remove_browser_saved_signins_prefix};
use chausar_kernel::{Code, Error, Result, Secret, Tx, Vault};
use rusqlite::params;
use schemars::JsonSchema;
use serde::Serialize;
use url::Url;
use uuid::Uuid;

pub(super) const MAX_ENTRIES: usize = 200;

#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct Scope {
    pub(super) workspace: String,
    pub(super) profile: String,
}

#[derive(Serialize, JsonSchema)]
#[schemars(rename = "SavedSigninEntry")]
pub(super) struct Entry {
    pub(super) id: String,
    pub(super) revision: String,
    // Canonical URL origin for the local, unlocked UI. No other text comes back.
    pub(super) origin: String,
    pub(super) updated_at: i64,
}

pub(super) struct Target<'a> {
    pub(super) id: &'a str,
    pub(super) revision: &'a str,
}

impl<'a> Target<'a> {
    pub(super) fn new(id: &'a str, revision: &'a str) -> Result<Self> {
        if ![id, revision].into_iter().all(|v| Uuid::try_parse(v).is_ok_and(|u| u.simple().to_string() == v))
        {
            return Err(Error::invalid("That saved sign-in reference is invalid."));
        }
        Ok(Self { id, revision })
    }

    pub(super) fn prefix(&self, scope: &str) -> String {
        format!("{scope}{}:{}:", self.id, self.revision)
    }
}

fn workspace_prefix(workspace: &str) -> String {
    format!("{BROWSER_SAVED_SIGNIN_PREFIX}{}:", hex::encode(workspace))
}

pub(super) fn profile_prefix(workspace: &str, profile: &str) -> String {
    format!("{}{}:", workspace_prefix(workspace), hex::encode(profile))
}

/// Erase sealed rows alongside removal of their browser profile. No data is opened.
pub fn remove_profile(tx: &Tx, workspace: &str, profile: &str) -> Result<()> {
    remove_browser_saved_signins_prefix(tx, &profile_prefix(workspace, profile))?;
    Ok(())
}

/// Erase sealed rows alongside a workspace deletion. No data is opened.
pub fn remove_workspace(tx: &Tx, workspace: &str) -> Result<()> {
    remove_browser_saved_signins_prefix(tx, &workspace_prefix(workspace))?;
    Ok(())
}

pub(super) fn canonical_origin(raw: &str) -> Option<String> {
    let (scheme, authority) = raw.split_at_checked(8)?;
    let authority = authority.strip_suffix('/').unwrap_or(authority);
    if !scheme.eq_ignore_ascii_case("https://")
        || authority.is_empty()
        || authority.ends_with(':')
        || authority.contains(['/', '@', '\\', '*', '?', '#', '%'])
        || raw.chars().any(|c| c.is_whitespace() || c.is_control())
        || raw.len() > 512
    {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    (url.scheme() == "https" && url.host().is_some() && url.username().is_empty() && url.password().is_none())
        .then(|| url.origin().ascii_serialization())
}

pub(super) fn entries(vault: &Vault, tx: &Tx, scope: &Scope) -> Result<Vec<Entry>> {
    entries_at(vault, tx, &profile_prefix(&scope.workspace, &scope.profile))
}

pub(super) fn entries_at(vault: &Vault, tx: &Tx, scope: &str) -> Result<Vec<Entry>> {
    let mut q = tx.prepare(
        "SELECT name, updated_at FROM secrets WHERE substr(name,1,length(?1))=?1 AND substr(name,-7)=':origin'
         AND substr(name,length(?1)+1,9)!='contacts:'
         ORDER BY updated_at DESC, name LIMIT ?2",
    ).map_err(|_| unavailable())?;
    let mut rows = q.query(params![scope, MAX_ENTRIES as i64 + 1]).map_err(|_| unavailable())?;
    let mut entries = Vec::new();
    while let Some(row) = rows.next().map_err(|_| unavailable())? {
        if entries.len() == MAX_ENTRIES {
            return Err(unavailable());
        }
        let name: String = row.get(0).map_err(|_| unavailable())?;
        let (id, revision) = name
            .strip_prefix(scope)
            .and_then(|tail| tail.strip_suffix(":origin"))
            .and_then(|tail| tail.split_once(':'))
            .ok_or_else(unavailable)?;
        Target::new(id, revision).map_err(|_| unavailable())?;
        let stored = vault.get_in(tx, &name).map_err(|_| unavailable())?.ok_or_else(unavailable)?;
        let origin = stored.expose();
        if canonical_origin(origin).as_deref() != Some(origin) {
            return Err(unavailable());
        }
        entries.push(Entry {
            id: id.into(),
            revision: revision.into(),
            origin: origin.into(),
            updated_at: row.get(1).map_err(|_| unavailable())?,
        });
    }
    Ok(entries)
}

pub(super) fn save(
    vault: &Vault,
    tx: &Tx,
    scope: &Scope,
    previous: Option<Target<'_>>,
    raw_origin: &str,
    username: &Secret,
    password: &Secret,
) -> Result<Entry> {
    let origin = canonical_origin(raw_origin)
        .ok_or_else(|| Error::invalid("Enter an exact HTTPS origin, including the port if needed."))?;
    if !valid_details(username, password) {
        return Err(Error::invalid("Enter a username and a password within the allowed lengths."));
    }
    let current = entries(vault, tx, scope)?;
    if current
        .iter()
        .any(|entry| entry.origin == origin && previous.as_ref().is_none_or(|p| p.id != entry.id))
    {
        return Err(Error::conflict("This browser profile already has a sign-in for that site."));
    }
    let id = match previous {
        Some(previous) => {
            let id = previous.id.to_owned();
            remove(tx, scope, previous)?;
            id
        }
        None => {
            if current.len() == MAX_ENTRIES {
                return Err(Error::new(
                    Code::RateLimited,
                    "This browser profile has too many saved sign-ins.",
                ));
            }
            Uuid::new_v4().simple().to_string()
        }
    };
    insert(vault, tx, scope, id, origin, username, password)
}

pub(super) fn valid_details(username: &Secret, password: &Secret) -> bool {
    !username.expose().trim().is_empty()
        && username.expose().len() <= 1024
        && !password.expose().is_empty()
        && password.expose().len() <= 4096
}

// Called only after checking uniqueness and capacity in this transaction.
pub(super) fn insert(
    vault: &Vault,
    tx: &Tx,
    scope: &Scope,
    id: String,
    origin: String,
    username: &Secret,
    password: &Secret,
) -> Result<Entry> {
    let revision = Uuid::new_v4().simple().to_string();
    let scope = profile_prefix(&scope.workspace, &scope.profile);
    let key = Target { id: &id, revision: &revision }.prefix(&scope);
    let credentials = Secret::new(
        serde_json::to_string(&(username.expose(), password.expose())).map_err(|_| unavailable())?,
    );
    vault.put(tx, &format!("{key}origin"), &Secret::new(origin.as_str())).map_err(|_| unavailable())?;
    vault.put(tx, &format!("{key}credentials"), &credentials).map_err(|_| unavailable())?;
    Ok(Entry { id, revision, origin, updated_at: tx.now })
}

// The caller holds the active desktop unlock and has checked the private
// document. Verify the saved revision and site *before* opening credentials.
pub(super) fn selected(
    vault: &Vault,
    tx: &Tx,
    scope: &Scope,
    target: Target<'_>,
    origin: &str,
    password: bool,
) -> Result<Secret> {
    let prefix = target.prefix(&profile_prefix(&scope.workspace, &scope.profile));
    let read = |part: &str| vault.get_in(tx, &format!("{prefix}{part}")).map_err(|_| unavailable());
    if canonical_origin(origin).as_deref() != Some(origin)
        || read("origin")?.is_none_or(|saved| saved.expose() != origin)
    {
        return Err(Error::conflict(
            "This saved sign-in changed, or is no longer available in this profile.",
        ));
    }
    let sealed = read("credentials")?.ok_or_else(unavailable)?;
    let (name, pass): (String, String) = serde_json::from_str(sealed.expose()).map_err(|_| unavailable())?;
    Ok(Secret::new(if password { pass } else { name }))
}

pub(super) fn remove(tx: &Tx, scope: &Scope, target: Target<'_>) -> Result<()> {
    let scope = profile_prefix(&scope.workspace, &scope.profile);
    let key = target.prefix(&scope);
    match remove_browser_saved_signins_prefix(tx, &key).map_err(|_| unavailable())? {
        0 => Err(Error::conflict("This saved sign-in changed, or is no longer available in this profile.")),
        2 => Ok(()),
        _ => Err(unavailable()),
    }
}

#[cfg(test)]
mod tests {
    use super::canonical_origin;

    #[test]
    fn only_exact_https_origins_are_accepted_and_displayed_in_ascii() {
        for (input, output) in [
            ("HTTPS://Catalog.TEST:443/", "https://catalog.test"),
            ("https://catalog.test:8443", "https://catalog.test:8443"),
            ("https://bücher.test", "https://xn--bcher-kva.test"),
            ("https://[2001:db8::1]:8443/", "https://[2001:db8::1]:8443"),
        ] {
            assert_eq!(canonical_origin(input).as_deref(), Some(output));
        }
        for input in [
            "catalog.test",
            "http://localhost",
            "https:///catalog.test",
            "https://catalog.test//",
            "https://catalog.test/path",
            "https://catalog.test/.",
            "https://catalog.test?",
            "https://catalog.test#",
            "https://@catalog.test",
            "https://user:pass@catalog.test",
            "https://catalog.test\\",
            "https://*.catalog.test",
            "https://catalog.test:",
            "https://catalog.test:70000",
            "https://catalog.test\n",
            "https://catalog%2etest",
        ] {
            assert_eq!(canonical_origin(input), None);
        }
    }
}
