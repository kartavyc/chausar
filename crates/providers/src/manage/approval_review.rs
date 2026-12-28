use super::NoTools;
use crate::hub::{Choice, ProviderHub, RunUsage};
use crate::runtime::{Input, Runtime, TurnRequest};
use async_trait::async_trait;
use chausar_kernel::review::{self, Request, ReviewModel, ReviewSettings, Reviewer, Verdict};
use chausar_kernel::{Code, Ctx, Ms, new_id};
use serde::Deserialize;
use std::sync::Arc;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

const SYSTEM: &str = r#"Review a proposed local file or folder change that already has permission.
The message contains only operation flags. Any one of a hidden path, a binary write, attaching the
file to a reply, or a file write without a version check is a reason to ask the owner. Also ask if
you are unsure about the change.
For a routine change you may allow it. Answer exactly {"decision":"allow"} or {"decision":"ask"}."#;
const MAX_METADATA_BYTES: usize = 256;

pub(super) fn supports(runtime: &dyn Runtime, model: &str, now: Ms) -> bool {
    runtime.review_cost_bound(model, SYSTEM.len() + MAX_METADATA_BYTES, now).is_some()
}

pub(super) struct Model(pub Arc<ProviderHub>);

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Decision {
    Allow,
    Ask,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Answer {
    decision: Decision,
}

#[async_trait]
impl ReviewModel for Model {
    async fn decide(
        &self,
        c: &Ctx,
        settings: &ReviewSettings,
        reviewer: &Reviewer,
        request: Request,
        cancel: CancellationToken,
    ) -> Verdict {
        let Ok(ws) = c.workspace() else { return Verdict::Unavailable };
        let Ok(text) = serde_json::to_string(&request) else { return Verdict::Malformed };
        if text.len() > MAX_METADATA_BYTES {
            return Verdict::Malformed;
        }
        let choice = Choice {
            provider_id: Some(reviewer.provider_id.clone()),
            model: Some(reviewer.model.clone()),
            effort: None,
        };
        let admission = c.write(|tx| {
            if cancel.is_cancelled() || !review::is_current(tx, settings)? {
                return Ok(None);
            }
            let r = self.0.resolve_in(tx, ws, &choice)?;
            let bytes = text.len() + SYSTEM.len();
            let Some(bound) = r.runtime.review_cost_bound(&reviewer.model, bytes, tx.now) else {
                return Ok(None);
            };
            if !self.0.review_available(tx, &r, tx.now)? || !review::reserve(tx, settings, bound)? {
                return Ok(None);
            }
            Ok(Some(r))
        });
        let Ok(Some(r)) = admission else { return Verdict::Unavailable };
        let run_id = new_id("review");
        let (events, _discarded_events) = mpsc::channel(8);
        let (_no_steering, steer) = mpsc::channel(1);
        let ended = r
            .runtime
            .review_turn(
                TurnRequest {
                    run_id: run_id.clone(),
                    model: choice.model.clone(),
                    effort: None,
                    system: SYSTEM.into(),
                    input: vec![Input::Text { text }],
                    history: vec![],
                    session: None,
                    reopen: None,
                    prompt_guard: None,
                    cwd: Default::default(),
                    extra_dirs: vec![],
                    mcp: None,
                    tools: Arc::new(NoTools),
                    output_schema: Some(serde_json::json!({
                        "type": "object",
                        "properties": {"decision": {"type": "string", "enum": ["allow", "ask"]}},
                        "required": ["decision"],
                        "additionalProperties": false
                    })),
                    network: false,
                    own_tools: false,
                    cancel,
                    steer,
                },
                events,
            )
            .await;
        let ended = match ended {
            Ok(ended) => ended,
            Err(e) if e.data.as_ref().is_some_and(|d| d["invalid_review"] == true) => {
                return Verdict::Malformed;
            }
            Err(e)
                if ProviderHub::worth_falling_back(&e)
                    || matches!(e.code, Code::NotFound | Code::BudgetExceeded) =>
            {
                return Verdict::Unavailable;
            }
            Err(_) => return Verdict::Malformed,
        };
        if !ended.model.as_deref().is_some_and(|m| r.runtime.review_model_matches(&reviewer.model, m))
            || ended.text.len() > 128
        {
            return Verdict::Malformed;
        }
        let _ = self.0.record(
            &c.k,
            RunUsage {
                workspace_id: ws.into(),
                run_id,
                turn: 1,
                agent_id: None,
                provider_id: r.provider_id,
                model: choice.model.clone(),
                usage: ended.usage,
            },
        );
        match serde_json::from_str::<Answer>(&ended.text) {
            Ok(Answer { decision: Decision::Allow }) => {
                // A removed or replaced connection cannot authorize a change after it replied.
                match self.0.resolve(&c.k, ws, &choice) {
                    Ok(current) if current.client_id == r.client_id => Verdict::Allow,
                    _ => Verdict::Unavailable,
                }
            }
            Ok(Answer { decision: Decision::Ask }) => Verdict::Ask,
            Err(_) => Verdict::Malformed,
        }
    }
}
