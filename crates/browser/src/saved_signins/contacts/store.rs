use super::super::store::{Entry, MAX_ENTRIES, Scope, Target, canonical_origin, entries_at, profile_prefix};
use super::super::unavailable;
use chausar_kernel::vault::remove_browser_saved_signins_prefix;
use chausar_kernel::{Code, Error, Result, Secret, Tx, Vault};
use schemars::JsonSchema;
use serde::Deserialize;
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(Clone, Copy, Deserialize, Eq, JsonSchema, Ord, PartialEq, PartialOrd)]
#[serde(rename_all = "kebab-case")]
#[schemars(rename = "ContactProfileField")]
pub(super) enum Field {
    Name,
    Email,
    Tel,
    AddressLine1,
    AddressLine2,
    AddressLevel2,
    AddressLevel1,
    PostalCode,
    CountryName,
}

impl Field {
    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Email => "email",
            Self::Tel => "tel",
            Self::AddressLine1 => "address-line1",
            Self::AddressLine2 => "address-line2",
            Self::AddressLevel2 => "address-level2",
            Self::AddressLevel1 => "address-level1",
            Self::PostalCode => "postal-code",
            Self::CountryName => "country-name",
        }
    }
}

pub(super) type Fields = BTreeMap<Field, String>;

fn prefix(scope: &Scope) -> String {
    // Stay inside the reserved namespace so backups, resets and account erasure
    // protect these rows alongside sign-ins, without changing the sign-in format.
    format!("{}contacts:", profile_prefix(&scope.workspace, &scope.profile))
}

pub(super) fn entries(vault: &Vault, tx: &Tx, scope: &Scope) -> Result<Vec<Entry>> {
    entries_at(vault, tx, &prefix(scope))
}

pub(super) fn save(
    vault: &Vault,
    tx: &Tx,
    scope: &Scope,
    previous: Option<Target<'_>>,
    raw_origin: &str,
    fields: Fields,
) -> Result<Entry> {
    let invalid = || Error::invalid("Enter at least one contact field within the allowed lengths.");
    let origin = canonical_origin(raw_origin)
        .ok_or_else(|| Error::invalid("Enter an exact HTTPS origin, including the port if needed."))?;
    let fields: Vec<_> = fields
        .into_iter()
        .map(|(field, value)| (field, Secret::new(value)))
        .filter(|(_, value)| !value.expose().trim().is_empty())
        .collect();
    if fields.is_empty()
        || fields
            .iter()
            .any(|(_, value)| value.expose().len() > 512 || value.expose().chars().any(char::is_control))
    {
        return Err(invalid());
    }
    let current = entries(vault, tx, scope)?;
    if current
        .iter()
        .any(|entry| entry.origin == origin && previous.as_ref().is_none_or(|p| p.id != entry.id))
    {
        return Err(Error::conflict("A contact profile already exists for this site."));
    }
    let id = match previous {
        Some(target) => {
            let id = target.id.to_owned();
            remove(tx, scope, target)?;
            id
        }
        None if current.len() >= MAX_ENTRIES => {
            return Err(Error::new(Code::RateLimited, "This browser profile has too many contact profiles."));
        }
        None => Uuid::new_v4().simple().to_string(),
    };
    let revision = Uuid::new_v4().simple().to_string();
    let key = Target { id: &id, revision: &revision }.prefix(&prefix(scope));
    vault.put(tx, &format!("{key}origin"), &Secret::new(origin.as_str())).map_err(|_| unavailable())?;
    for (field, value) in fields {
        vault.put(tx, &format!("{key}{}", field.key()), &value).map_err(|_| unavailable())?;
    }
    Ok(Entry { id, revision, origin, updated_at: tx.now })
}

fn stale() -> Error {
    Error::conflict("This contact profile changed or is no longer available for the site.")
}

pub(super) fn remove(tx: &Tx, scope: &Scope, target: Target<'_>) -> Result<()> {
    let key = target.prefix(&prefix(scope));
    if remove_browser_saved_signins_prefix(tx, &key).map_err(|_| unavailable())? == 0 {
        return Err(stale());
    }
    Ok(())
}

pub(super) fn value(
    vault: &Vault,
    tx: &Tx,
    scope: &Scope,
    target: Target<'_>,
    origin: &str,
    field: Field,
) -> Result<Secret> {
    let key = target.prefix(&prefix(scope));
    let saved = vault.get_in(tx, &format!("{key}origin")).map_err(|_| unavailable())?.ok_or_else(stale)?;
    if saved.expose() != origin {
        return Err(stale());
    }
    vault
        .get_in(tx, &format!("{key}{}", field.key()))
        .map_err(|_| unavailable())?
        .ok_or_else(|| Error::new(Code::NotFound, "This contact field is empty."))
}
