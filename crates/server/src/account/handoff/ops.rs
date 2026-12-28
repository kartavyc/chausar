use super::*;
use crate::devices::Sessions;
use chausar_kernel::{DONE, Effect, Empty, Kernel, Op, Setup};
use std::sync::Arc;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TeamNameOfferId {
    id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RequestTeamNameCode {
    id: String,
    proof: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RenameSharedWorkspace {
    grant_id: String,
    name: String,
    expected_name: String,
}

fn close(k: &Kernel, former: Option<String>) {
    if let (Some(sessions), Some(device)) = (k.ext::<Sessions>(), former) {
        sessions.drop_device(&device);
    }
}

pub(in crate::account) fn register(s: &mut Setup) {
    s.machine::<NameOffer>();
    s.provide(Arc::new(WorkspaceNameGuard(guard)));
    s.ops.add(
        Op::read("team_names.status", "View shared workspace naming").ui_only(),
        |c: Ctx, _: Empty| async move {
            c.read(|db| {
                let snapshot = db.unchecked_transaction()?;
                status(&c, &snapshot)
            })
        },
    );
    s.ops.add(
        Op::read("team_names.review", "Review a shared workspace naming offer").ui_only().owner_only(),
        |c: Ctx, target: TeamNameTarget| async move {
            let ws = c.workspace()?;
            c.read(|db| {
                let snapshot = db.unchecked_transaction()?;
                review(&c, &snapshot, ws, &target, c.k.now()).map(|(review, _)| review)
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "team_names.offer", "Offer shared workspace naming").ui_only(),
        |c: Ctx, input: StartTeamNameOffer| async move {
            let ws = c.workspace()?;
            c.write(|tx| start(&c, tx, ws, &input))?;
            Ok(DONE)
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "team_names.cancel", "Cancel a shared workspace naming offer").ui_only(),
        |c: Ctx, input: TeamNameOfferId| async move {
            host(&c)?;
            let ws = c.workspace()?;
            c.write(|tx| {
                let offer = pending(tx, ws, tx.now)?.filter(|o| o.id == input.id).ok_or_else(stale)?;
                end_offer(tx, &offer.id, OfferEvent::Cancel)?;
                changed(tx, ws)
            })?;
            Ok(DONE)
        },
    );
    s.ops.add(
        Op::write("team_names.decline", "Decline a shared workspace naming offer").ui_only().for_team(),
        |c: Ctx, input: TeamNameOfferId| async move {
            let ws = c.workspace()?;
            c.write(|tx| {
                let offer = recipient(&c, tx, tx.now, &input.id)?;
                end_offer(tx, &offer.id, OfferEvent::Decline)?;
                changed(tx, ws)
            })?;
            Ok(DONE)
        },
    );
    s.ops.add(
        Op::new(Effect::Send, "team_names.request_code", "Email a shared workspace naming code")
            .ui_only()
            .for_team()
            .shows(|_| vec![]),
        |c: Ctx, input: RequestTeamNameCode| async move {
            codes::issue(c, codes::Purpose::TeamName(&input.id), &input.proof).await
        },
    );
    s.ops.add(
        Op::write("team_names.accept", "Accept shared workspace naming")
            .ui_only()
            .for_team()
            .shows(|_| vec![]),
        |c: Ctx, input: AcceptTeamNameOffer| async move {
            let ws = c.workspace()?;
            let accepted = c.write(|tx| accept(&c, tx, ws, &input))?.ok_or_else(codes::invalid)?;
            close(&c.k, accepted.former);
            Ok(DONE)
        },
    );
    s.ops.add(
        Op::write("team_names.rename", "Rename the shared workspace").ui_only().for_team(),
        |c: Ctx, input: RenameSharedWorkspace| async move {
            let ws = c.workspace()?;
            let device = member(&c).ok_or_else(stale)?;
            let name = input.name.trim();
            if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
                return Err(Error::invalid("Choose a workspace name of up to 80 characters."));
            }
            c.write(|tx| {
                let current = shared(tx, ws)?.ok_or_else(stale)?;
                if !may_rename(tx, ws, device)?
                    || !grant(tx, ws)?.is_some_and(|(g, _, _)| g.id == input.grant_id)
                {
                    return Err(stale());
                }
                if current.name != input.expected_name {
                    return Err(Error::conflict("The workspace name changed. Review it before saving."));
                }
                tx.execute(
                    "UPDATE workspaces SET name=?, updated_at=? WHERE id=?",
                    params![name, tx.now, ws],
                )?;
                tx.emit(NewEvent::new(ws, "workspaces", "updated", ws, json!({})))?;
                Ok(DONE)
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "team_names.reclaim", "Take back shared workspace naming").ui_only(),
        |c: Ctx, input: TeamNameOfferId| async move {
            host(&c)?;
            let ws = c.workspace()?;
            let former = c.write(|tx| {
                let (_, device, _) = grant(tx, ws)?.filter(|(g, _, _)| g.id == input.id).ok_or_else(stale)?;
                if let Some(offer) = pending(tx, ws, tx.now)? {
                    end_offer(tx, &offer.id, OfferEvent::Cancel)?;
                }
                tx.execute("DELETE FROM team_name_grants WHERE id=?", [&input.id])?;
                changed(tx, ws)?;
                Ok(device)
            })?;
            close(&c.k, Some(former));
            Ok(DONE)
        },
    );
}
