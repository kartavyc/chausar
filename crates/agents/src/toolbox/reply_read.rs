//! Staged results belong only to the requesting turn. They cannot back
//! runs.output, a source citation, or a resumable provider session.
use super::{CallEvent, CallMachine, Toolbox, call_digest, shown};
use crate::{access, run, session};
use chausar_files::ops::staged_read;
use chausar_kernel::{Code, Ctx, Error, Result, ToolSpec};
use rusqlite::{Connection, params};
use serde_json::{Value, json};

pub(crate) fn used(db: &Connection, run: &str, turn: u32) -> Result<bool> {
    Ok(db
        .prepare_cached(
            "SELECT 1 FROM run_calls WHERE run_id=? AND turn=? AND name='files.read' AND digest=''",
        )?
        .exists(params![run, turn])?)
}

impl Toolbox {
    pub(super) async fn read_file(
        &self,
        ctx: Ctx,
        id: &str,
        spec: &ToolSpec,
        input: Value,
        key: Option<&str>,
    ) -> Result<Value> {
        let digest = call_digest(&spec.name, &input);
        let (result, source) = staged_read::dispatch(&ctx, self.turn, digest.clone(), input).await;
        let Some(source) = source else {
            self.finish(id, &spec.name, &result)?;
            return self.say(id, spec, result, key);
        };
        // Never pass a private result to finish(), even if the draft disappeared
        // while we were encoding it. Record only that the read took place.
        let provider = self.writer.as_ref().and_then(|w| w.provider());
        let answer = result.map(|v| json!(shown(&spec.name, &v)));
        let allowed = ctx.write(|tx| {
            self.scope.check(tx, &spec.name)?;
            let run = run::get(tx, &self.run_id)?;
            let allowed = staged_read::current(tx, &ctx, self.turn, &digest, &source)?
                && access::run_is_allowed(tx, &run)?
                && !access::limited(tx, &run.workspace_id, &access::of_run(tx, &run.id)?)?;
            session::drop_all(tx, &run.conversation_id, Some(&run.agent_id), provider.as_deref())?;
            tx.execute("UPDATE run_calls SET input='{}',digest='' WHERE id=?", [id])?;
            let event = if allowed && answer.is_ok() { CallEvent::Finish } else { CallEvent::Fail };
            tx.advance::<CallMachine>(id, event, None)?;
            Ok(allowed)
        })?;
        if !allowed {
            return Err(Error::new(Code::Denied, super::REVOKED));
        }
        answer
    }
}
