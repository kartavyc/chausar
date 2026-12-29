//! Reopen a finished request for editing. A draft carries no payment decision, receipt or job.
use super::{GenerateInput, GenerationState, get};
use crate::assets::{self, AssetKind, AssetState};
use chausar_kernel::{Actor, Code, Ctx, Error, Op, Result, Setup};
use schemars::JsonSchema;
use serde::Deserialize;

#[derive(Deserialize, JsonSchema)]
struct CopyGeneration {
    id: String,
    /// If opened from a specific asset, verify the link both ways.
    asset_id: Option<String>,
}

fn copy(c: &Ctx, i: CopyGeneration) -> Result<GenerateInput> {
    if !matches!(c.actor, Actor::Owner) {
        return Err(Error::new(Code::Denied, "Only the owner can copy a generation request."));
    }
    let ws = c.workspace()?;
    c.read(|db| {
        let g = get(db, ws, &i.id)?;
        if g.state != GenerationState::Done {
            return Err(Error::conflict("Only a finished generation can be copied."));
        }
        let mismatch =
            || Error::conflict("The original settings could not be verified. Start a new request.");
        let text: String = db.query_row(
            "SELECT input FROM content_generations WHERE id=? AND workspace_id=?",
            [&i.id, ws],
            |r| r.get(0),
        )?;
        let mut input: GenerateInput = serde_json::from_str(&text).map_err(|_| mismatch())?;
        if input.kind != g.kind
            || input.prompt != g.prompt
            || input.provider.as_ref().is_some_and(|p| *p != g.provider)
            || input.model.as_ref().is_some_and(|m| *m != g.model)
            || g.quote.provider != g.provider
            || g.quote.model != g.model
        {
            return Err(mismatch());
        }
        if let Some(output) = &i.asset_id {
            let asset = assets::get(db, ws, output)?;
            if !g.asset_ids.contains(output)
                || asset.state != AssetState::Active
                || asset.provenance.generation_id.as_ref() != Some(&g.id)
                || asset.provenance.derived_from != input.refs
            {
                return Err(mismatch());
            }
        }
        // Assets are immutable by ID. Never substitute another file with the same name.
        for id in &input.refs {
            let asset = assets::get(db, ws, id)?;
            if asset.kind != AssetKind::Image || asset.state != AssetState::Active {
                return Err(Error::conflict(
                    "A reference picture is unavailable. Restore it before making another version.",
                ));
            }
        }
        input.provider = Some(g.provider);
        input.model = Some(g.model);
        input.confirm_cost = false;
        input.expected_quote = None;
        input.order_key = None;
        Ok(input)
    })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("content.generation_draft", "Copy a finished generation for editing").ui_only(),
        |c: Ctx, i: CopyGeneration| async move { copy(&c, i) },
    );
}
