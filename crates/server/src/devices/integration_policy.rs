//! Engine-local owner policy for all three workspaces of one saved team.

use chausar_kernel::kernel::OwnerDevices;
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{Actor, Code, Ctx, Effect, Empty, Error, NewEvent, Op, Result, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Serialize, JsonSchema)]
struct TeamIntegrationPolicy {
    team_id: String,
    allow_personal_integrations: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetTeamIntegrationPolicy {
    team_id: String,
    allow_personal_integrations: bool,
}

fn owner(ctx: &Ctx, db: &Connection) -> Result<()> {
    let denied = || Error::new(Code::Denied, "Only the owner can manage team integration settings.");
    if !matches!(ctx.actor, Actor::Owner) {
        return Err(denied());
    }
    if ctx.is_paired() {
        let device = ctx.protected_device().ok_or_else(denied)?;
        let owners = ctx.k.ext::<OwnerDevices>().ok_or_else(denied)?;
        if (owners.0)(db, device)?.is_none() {
            return Err(denied());
        }
    }
    Ok(())
}

fn current(db: &Connection, ws: &str) -> Result<Option<(TeamIntegrationPolicy, [String; 3])>> {
    Ok(db
        .query_row(
            "SELECT id, allow_personal_integrations, shared_id,first_id,second_id
         FROM device_teams WHERE ?1 IN (shared_id,first_id,second_id)",
            [ws],
            |r| {
                Ok((
                    TeamIntegrationPolicy { team_id: r.get(0)?, allow_personal_integrations: r.get(1)? },
                    [r.get(2)?, r.get(3)?, r.get(4)?],
                ))
            },
        )
        .optional()?)
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("devices.team_integration_policy", "View team integration settings").ui_only().owner_only(),
        |ctx: Ctx, _: Empty| async move {
            ctx.read(|db| {
                owner(&ctx, db)?;
                Ok(current(db, ctx.workspace()?)?.map(|(policy, _)| policy))
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "devices.set_team_integration_policy", "Change team integration settings")
            .ui_only()
            .owner_only(),
        |ctx: Ctx, input: SetTeamIntegrationPolicy| async move {
            ctx.write(|tx| {
                owner(&ctx, tx)?;
                let (mut policy, workspaces) = current(tx, ctx.workspace()?)?
                    .filter(|(p, _)| p.team_id == input.team_id)
                    .ok_or_else(|| Error::not_found("saved team", &input.team_id))?;
                if policy.allow_personal_integrations != input.allow_personal_integrations {
                    policy.allow_personal_integrations = input.allow_personal_integrations;
                    tx.execute(
                        "UPDATE device_teams SET allow_personal_integrations=? WHERE id=?",
                        params![policy.allow_personal_integrations, policy.team_id],
                    )?;
                    for ws in workspaces {
                        tx.emit(NewEvent::new(
                            &ws,
                            "mcp_servers",
                            "policy_changed",
                            &policy.team_id,
                            json!({}),
                        ))?;
                    }
                }
                Ok(policy)
            })
        },
    );
}
