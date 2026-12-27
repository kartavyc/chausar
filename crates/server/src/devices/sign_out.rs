//! Give up the current login without granting device administration or using a workspace.
use super::{Revoked, Sessions, teams};
use chausar_kernel::rusqlite::params;
use chausar_kernel::{Actor, Code, Ctx, Effect, Error, Op, Role, Setup};
use schemars::JsonSchema;
use serde::Deserialize;
use std::sync::Arc;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SignOut {}

pub(super) fn register(s: &mut Setup, sessions: Arc<Sessions>) {
    s.ops.add(
        Op::new(Effect::Admin, "devices.sign_out", "Sign out of this device").ui_only().for_team(),
        move |c: Ctx, _: SignOut| {
            let sessions = sessions.clone();
            async move {
                let Actor::Person { device_id, role: Role::Viewer | Role::Member } = &c.actor else {
                    return Err(Error::new(Code::Denied, "Only a member or viewer can sign out here."));
                };
                // No device id in the request. Recheck the live role inside this transaction
                // in case the owner promoted the device while this request was in flight.
                c.write(|tx| {
                    let n = tx.execute(
                        "UPDATE devices SET revoked_at=? WHERE id=? AND revoked_at IS NULL AND role IN ('member','viewer')",
                        params![tx.now, device_id],
                    )?;
                    if n == 0 {
                        return Err(Error::new(Code::Denied, "This device no longer has that access."));
                    }
                    super::history::record(super::history::removed(tx, device_id, Some(device_id), "left"));
                    teams::changed(tx, "revoked", device_id)
                })?;
                Ok(Revoked { ok: true, closed: sessions.drop_device(device_id) })
            }
        },
    );
}
