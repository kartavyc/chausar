mod store;
#[cfg(test)]
mod tests;

use super::store::{Entry, Target, canonical_origin};
use super::{
    Delete, List, Profile, Section, checked, deadline, list_section, locked, mutate, operation, scoped,
    set_unlock, unavailable,
};
use chausar_kernel::{Code, Ctx, DONE, Done, Effect, Error, Result, Setup};
use schemars::JsonSchema;
use serde::Deserialize;
use std::time::{Duration, Instant};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ContactCreate {
    profile: String,
    origin: String,
    fields: store::Fields,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ContactUpdate {
    profile: String,
    id: String,
    revision: String,
    origin: String,
    fields: store::Fields,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Fill<F> {
    profile: String,
    id: String,
    revision: String,
    origin: String,
    tab: String,
    document: String,
    field: F,
}

async fn list(c: Ctx, i: Profile) -> Result<List> {
    list_section(&c, i.profile, Section::Contacts, store::entries)
}

async fn unlock(c: Ctx, i: Profile) -> Result<Done> {
    set_unlock(&c, i.profile, Section::Contacts, true)
}

async fn lock(c: Ctx, i: Profile) -> Result<Done> {
    set_unlock(&c, i.profile, Section::Contacts, false)
}

async fn create(c: Ctx, i: ContactCreate) -> Result<Entry> {
    mutate(&c, i.profile, Section::Contacts, |tx, scope| {
        store::save(c.k.vault(), tx, scope, None, &i.origin, i.fields)
    })
}

async fn update(c: Ctx, i: ContactUpdate) -> Result<Entry> {
    mutate(&c, i.profile, Section::Contacts, |tx, scope| {
        let target = Target::new(&i.id, &i.revision)?;
        store::save(c.k.vault(), tx, scope, Some(target), &i.origin, i.fields)
    })
}

async fn delete(c: Ctx, i: Delete) -> Result<Done> {
    mutate(&c, i.profile, Section::Contacts, |tx, scope| {
        store::remove(tx, scope, Target::new(&i.id, &i.revision)?)?;
        Ok(DONE)
    })
}

const FILL_TIMEOUT: Duration = Duration::from_secs(4);

#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
enum SavedSigninField {
    Username,
    CurrentPassword,
}

async fn fill(c: Ctx, i: Fill<store::Field>) -> Result<Done> {
    let field = i.field;
    fill_selected(c, i, Section::Contacts, field.key(), |vault, tx, scope, target, origin| {
        store::value(vault, tx, scope, target, origin, field)
    })
    .await
}

async fn fill_signin(c: Ctx, i: Fill<SavedSigninField>) -> Result<Done> {
    let field = match i.field {
        SavedSigninField::Username => "username",
        SavedSigninField::CurrentPassword => "current-password",
    };
    fill_selected(c, i, Section::Signins, field, |vault, tx, scope, target, origin| {
        super::store::selected(vault, tx, scope, target, origin, field == "current-password")
    })
    .await
}

async fn fill_selected<F>(
    c: Ctx,
    i: Fill<F>,
    section: Section,
    field: &str,
    read: impl FnOnce(
        &chausar_kernel::Vault,
        &chausar_kernel::Tx,
        &super::store::Scope,
        Target<'_>,
        &str,
    ) -> Result<chausar_kernel::Secret>,
) -> Result<Done> {
    let request_until = Instant::now() + FILL_TIMEOUT;
    if canonical_origin(&i.origin).as_deref() != Some(&i.origin) {
        return Err(Error::invalid("Confirm the exact HTTPS site before filling this field."));
    }
    let target = Target::new(&i.id, &i.revision)?;
    // Admit before touching the private page, and repeat the checks at dispatch.
    let admitted_until = scoped(&c, i.profile.clone(), |unlocks, scope, session| {
        let until = deadline(unlocks.get(&(scope.clone(), section)), session).ok_or_else(locked)?;
        checked(&c, &scope, Some(until), |_| Ok(until))
    })?;
    let page = crate::private::contact_page(&c, &i.tab, &i.profile)?;
    let _fill = page.contact_lock().try_lock().map_err(|_| unavailable())?;
    let object = page.focused_contact(&i.document, &i.origin, field).await?;

    let dispatched = scoped(&c, i.profile, |unlocks, scope, session| {
        let until = deadline(unlocks.get(&(scope.clone(), section)), session)
            .filter(|until| *until == admitted_until)
            .ok_or_else(locked)?;
        checked(&c, &scope, Some(until), |tx| {
            let saved = read(c.k.vault(), tx, &scope, target, &i.origin)?;
            // Lock/expiry, profile and workspace deletion, detach and private tab closure
            // are checked under their guards before queueing a value over the private pipe.
            let dispatch_until = until.min(request_until);
            c.use_saved_signins(dispatch_until, || {
                crate::private::with_contact_tab(&c, &i.tab, &scope.profile, |_| {
                    page.queue_contact(&object, &i.origin, field, &saved, dispatch_until)
                })
            })
        })
    });
    let result = dispatched?.await.map_err(|_| unavailable())?;
    if result["result"]["value"] == true && result.get("exceptionDetails").is_none() {
        Ok(DONE)
    } else {
        Err(Error::new(Code::Conflict, "The selected field changed. Select it again."))
    }
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        operation(Effect::Act, "browser.saved_signins_fill", "Fill one saved sign-in field")
            .timeout(FILL_TIMEOUT.as_secs()),
        fill_signin,
    );
    s.ops.add(operation(Effect::Read, "browser.saved_signins_contacts_list", "List contact profiles"), list);
    s.ops.add(
        operation(Effect::Write, "browser.saved_signins_contacts_unlock", "Unlock contact profiles"),
        unlock,
    );
    s.ops.add(operation(Effect::Write, "browser.saved_signins_contacts_lock", "Lock contact profiles"), lock);
    s.ops.add(
        operation(Effect::Write, "browser.saved_signins_contacts_create", "Create a contact profile"),
        create,
    );
    s.ops.add(
        operation(Effect::Write, "browser.saved_signins_contacts_update", "Replace a contact profile"),
        update,
    );
    s.ops.add(
        operation(Effect::Delete, "browser.saved_signins_contacts_delete", "Delete a contact profile"),
        delete,
    );
    s.ops.add(
        operation(Effect::Act, "browser.saved_signins_contacts_fill", "Fill one contact field")
            .timeout(FILL_TIMEOUT.as_secs()),
        fill,
    );
}
