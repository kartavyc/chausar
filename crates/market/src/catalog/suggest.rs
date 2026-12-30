//! A chat suggestion is a reference to one immutable, built-in package. Catalogues supplied
//! by a workspace never decide what another person sees under a suggestion from an agent.
use super::{
    life,
    package::PackageKind,
    sources::{self, BUILT_IN},
    store,
};
use chausar_kernel::{Ctx, Error, Op, Result, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum SuggestionKind {
    Skill,
    Workflow,
    Mcp,
    Dashboard,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MarketSuggest {
    kind: SuggestionKind,
    /// Exact id from market.search with source set to chausar.
    id: String,
}

#[derive(Serialize, JsonSchema)]
struct MarketSuggestion {
    reference: String,
    title: String,
    summary: String,
    version: String,
    installed: bool,
    another_source_installed: bool,
}

fn suggest(c: &Ctx, i: MarketSuggest) -> Result<MarketSuggestion> {
    let ws = c.workspace()?;
    let kind = match i.kind {
        SuggestionKind::Skill => PackageKind::Skill,
        SuggestionKind::Workflow => PackageKind::Workflow,
        SuggestionKind::Mcp => PackageKind::Mcp,
        SuggestionKind::Dashboard => PackageKind::Dashboard,
    };
    let all = sources::built_in();
    let p = all
        .iter()
        .find(|x| {
            x.kind == kind
                && x.id == i.id
                && x.publisher.id == BUILT_IN
                && (kind == PackageKind::Mcp
                    || x.package().is_some_and(|p| p.manifest.needs.packages.is_empty()))
        })
        .ok_or_else(|| {
            Error::invalid(
                "Choose a built-in skill, workflow, dashboard or tool server from the marketplace.",
            )
        })?;
    let content = life::plan_hash(&life::order(&all, p, &[])?);
    let installed = c.read(|db| store::find(db, ws, kind.as_str(), &i.id))?;
    let ours = installed.as_ref().is_some_and(|row| row.source["id"] == BUILT_IN);
    Ok(MarketSuggestion {
        reference: format!("{}/{}@{BUILT_IN}~{content}", kind.as_str(), i.id),
        title: p.title.clone(),
        summary: p.summary.clone(),
        version: p.version.clone(),
        installed: ours,
        another_source_installed: installed.is_some() && !ours,
    })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(Op::read("market.suggest","Suggest a marketplace package in chat")
        .describe("Offer one matching built-in skill, workflow, dashboard or MCP tool server for review. Use the exact kind and id from market.search with source chausar. Nothing is installed, enabled or shared."),
        |c:Ctx,i:MarketSuggest| async move {suggest(&c,i)});
}
