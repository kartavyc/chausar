//! A native file selection is valid for the exact unlock it began with.
//! Only aggregate counts are returned. Never replace an existing sign-in.
mod csv;

use super::{Profile, Scope, Section, checked, locked, operation, refresh, scoped, store};
use chausar_kernel::{Ctx, Effect, Error, Result, Secret, Setup, Tx, Vault};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

const PREPARE: &str = "browser.saved_signins_prepare_import";
const IMPORT: &str = "browser.saved_signins_import";

#[derive(Serialize, JsonSchema)]
#[schemars(rename = "SavedSigninsSelection")]
struct Selection {
    ticket: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "SavedSigninsImport")]
struct Import {
    profile: String,
    ticket: String,
    csv: String,
}

#[derive(Default, Serialize, JsonSchema)]
#[schemars(rename = "SavedSigninsImported")]
struct Counts {
    imported: usize,
    existing: usize,
    duplicate: usize,
    invalid: usize,
    full: usize,
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(operation(Effect::Write, PREPARE, "Choose a saved sign-in file"), prepare);
    s.ops.add(operation(Effect::Write, IMPORT, "Import saved sign-ins"), import);
}

async fn prepare(c: Ctx, input: Profile) -> Result<Selection> {
    scoped(&c, input.profile, |unlocks, scope, session| {
        let unlock = unlocks
            .get_mut(&(scope.clone(), Section::Signins))
            .filter(|u| u.session.same(session))
            .ok_or_else(locked)?;
        checked(&c, &scope, Some(unlock.until), |_| Ok(()))?;
        // Preparing a picker neither extends idle time nor opens the vault.
        let ticket = Uuid::new_v4().simple().to_string();
        unlock.import_ticket = Some(ticket.clone());
        Ok(Selection { ticket })
    })
}

async fn import(c: Ctx, input: Import) -> Result<Counts> {
    let file = Secret::new(input.csv);
    scoped(&c, input.profile, |unlocks, scope, session| {
        let unlock = unlocks
            .get_mut(&(scope.clone(), Section::Signins))
            .filter(|u| u.session.same(session) && u.import_ticket.as_ref() == Some(&input.ticket))
            .ok_or_else(locked)?;
        unlock.import_ticket = None;
        let rows = csv::parse(&file)
            .ok_or_else(|| Error::invalid("Check the saved sign-in fields and try again."))?;
        let counts = checked(&c, &scope, Some(unlock.until), |tx| save(c.k.vault(), tx, &scope, rows))?;
        if counts.imported > 0 {
            refresh(&c, unlocks, scope, Section::Signins, session)?;
        }
        Ok(counts)
    })
}

fn save(vault: &Vault, tx: &Tx, scope: &Scope, rows: Vec<csv::Row>) -> Result<Counts> {
    let current: HashSet<_> = store::entries(vault, tx, scope)?.into_iter().map(|e| e.origin).collect();
    let mut seen = HashMap::new();
    for row in &rows {
        if let Some(origin) = &row.origin {
            *seen.entry(origin.as_str()).or_insert(0_usize) += 1;
        }
    }
    let mut counts = Counts::default();
    for row in &rows {
        let Some(origin) = &row.origin else {
            counts.invalid += 1;
            continue;
        };
        if current.contains(origin) {
            counts.existing += 1;
        } else if seen[origin.as_str()] > 1 {
            // Never select a winning login based on file order.
            counts.duplicate += 1;
        } else if !store::valid_details(&row.username, &row.password) {
            counts.invalid += 1;
        } else if current.len() + counts.imported >= store::MAX_ENTRIES {
            counts.full += 1;
        } else {
            store::insert(
                vault,
                tx,
                scope,
                Uuid::new_v4().simple().to_string(),
                origin.clone(),
                &row.username,
                &row.password,
            )?;
            counts.imported += 1;
        }
    }
    Ok(counts)
}
