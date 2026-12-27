//! Steps that need only the database, decided where they stand.

use super::*;

impl Flow<'_, '_> {
    // ---- steps that need only the database ------------------------------------------------

    pub(super) fn decide(&mut self, s: &mut Step) -> Result<Verdict> {
        let i = self.node(&s.node_id)?;
        let node = self.plan.node(i).clone();
        let bad =
            |e: ConfigError| Error::invalid("One of this step's settings cannot be read.").recovery(e.0);
        let wanted = data::wanted(&Value::Object(node.config.clone()));
        let v = data::values(self.tx, &self.run, &self.plan, &s.iter, &wanted, self.tx.now)?;
        let ctx = crate::expr::context(&v);
        let fill = |v: &Value| crate::expr::fill_all(v, &ctx);
        let text = |t: &str| crate::expr::fill(t, &ctx).map(|v| crate::expr::text(&v));
        let dry = self.run.mode == store::Mode::Dry;
        let tz = data::zone(self.tx, &self.run, &self.plan)?;
        let now = self.tx.now;
        let when = |t: Ms| json!(data::iso(t, tz));
        Ok(match node.kind {
            Kind::Trigger => Verdict::out(self.run.input.clone()),
            Kind::Transform => Verdict::out(fill(&node.config::<TransformConfig>().map_err(bad)?.value)?),
            Kind::Condition => {
                let yes = compare::condition(&node.config().map_err(bad)?, &ctx, now)?;
                Verdict::Done {
                    output: json!({"result": yes}),
                    ports: vec![if yes { "yes" } else { "no" }.into()],
                }
            }
            Kind::Switch => {
                let c: SwitchConfig = node.config().map_err(bad)?;
                let value = crate::expr::fill_or_null(&c.value, &ctx)?;
                let mut path = "other".to_string();
                for x in &c.cases {
                    if compare::holds(&value, x.op, &crate::expr::fill_or_null(&x.to, &ctx)?, now)? {
                        path.clone_from(&x.id);
                        break;
                    }
                }
                Verdict::Done { output: json!({"path": path, "value": value}), ports: vec![path] }
            }
            Kind::End => {
                let c: EndConfig = node.config().map_err(bad)?;
                if c.failed {
                    let why = c
                        .message
                        .as_deref()
                        .map(text)
                        .transpose()?
                        .unwrap_or_else(|| "The workflow ended as a failure.".into());
                    Verdict::Fail(
                        Error::conflict(why).recovery("This ending was drawn in the workflow itself."),
                    )
                } else {
                    Verdict::out(fill(&c.result)?)
                }
            }
            Kind::Each => {
                let c: EachConfig = node.config().map_err(bad)?;
                if s.progress.is_some() {
                    return Ok(Verdict::Rounds); // continued after a failure
                }
                let total = if c.until.is_some() {
                    c.max.unwrap_or(10)
                } else {
                    let items =
                        match c.items.as_ref().map(|x| crate::expr::fill_or_null(x, &ctx)).transpose()? {
                            None | Some(Value::Null) => vec![],
                            Some(Value::Array(a)) => a,
                            Some(Value::Object(o)) => {
                                o.into_iter().map(|(k, v)| json!({"key": k, "value": v})).collect()
                            }
                            Some(other) => {
                                return Err(Error::invalid(format!(
                                    "It needs a list, but it was given {}.",
                                    crate::shape::words(&[crate::shape::type_of(&other).to_string()].into())
                                ))
                                .recovery("Choose a value that is a list."));
                            }
                        };
                    let max = c.max.unwrap_or(1000) as usize;
                    if items.len() > max {
                        return Err(Error::invalid(format!(
                            "The list has {} items and the limit is {max}.",
                            items.len()
                        ))
                        .recovery("Raise the limit on this step, or shorten the list first."));
                    }
                    let n = items.len() as u32;
                    s.input = Some(json!({"items": items}));
                    n
                };
                s.progress = Some(Progress { total, ..Default::default() });
                if total == 0 || self.plan.body(i).next().is_none() {
                    let output = json!({"results": [], "last": null, "count": 0, "failed": 0, "met": true});
                    return Ok(Verdict::Done { output, ports: vec!["done".into(), OUT.into()] });
                }
                Verdict::Rounds
            }
            Kind::Wait => {
                let c: WaitConfig = node.config().map_err(bad)?;
                // After a failure elsewhere, go on with the time that was left.
                let kept = s.resume.as_ref().and_then(|r| r["until"].as_i64());
                let span = |t: &str| -> Result<Ms> {
                    crate::schedule::after(now, crate::schedule::span(&text(t)?)?, tz)
                };
                if dry {
                    return Ok(Verdict::out(json!({"at": when(now), "event": null})));
                }
                if let Some(e) = c.event {
                    let filter: Vec<Match> =
                        serde_json::from_value(fill(&serde_json::to_value(&e.filter)?)?)?;
                    let until = match (kept, &c.timeout) {
                        (Some(t), _) => Some(t),
                        (None, Some(t)) => Some(span(t)?),
                        _ => None,
                    };
                    let mut w = Wait::new(WaitKind::Event, format!("event:{}", e.topic), "Waiting for something to happen.")
                        .data(json!({"event": e.event_kind, "entity_id": e.entity_id.as_deref().map(text).transpose()?, "where": filter}));
                    w.until = until;
                    return Ok(Verdict::Wait(w));
                }
                let until = match (kept, &c.duration, &c.until) {
                    (Some(t), _, _) => t,
                    (_, Some(d), _) => span(d)?,
                    (_, _, Some(u)) => crate::schedule::moment(&crate::expr::text(&fill(u)?), tz)?,
                    _ => {
                        return Err(Error::invalid("It does not say what to wait for.")
                            .recovery("Choose a length of time, a moment or an event."));
                    }
                };
                if until <= now {
                    return Ok(Verdict::out(json!({"at": when(now)})));
                }
                Verdict::Wait(
                    Wait::new(
                        WaitKind::Time,
                        format!("time:{until}"),
                        format!("Waiting until {}.", data::day_and_time(until, tz)),
                    )
                    .until(until),
                )
            }
            Kind::Human => {
                let c: HumanConfig = node.config().map_err(bad)?;
                let question = text(&c.question)?;
                let details = c.details.as_deref().map(text).transpose()?;
                let mut fields = c.fields.clone();
                for f in &mut fields {
                    if let Some(d) = &f.default {
                        f.default = Some(crate::expr::fill_or_null(d, &ctx)?);
                    }
                }
                s.input = Some(json!({"question": question, "details": details}));
                if dry {
                    let sample =
                        crate::shape::Shape::new(crate::shape::fields_schema(&fields), true).sample();
                    let choice = c.choices.first().map(|x| x.id.clone());
                    let ports = choice.iter().cloned().chain([OUT.to_string()]).collect();
                    return Ok(Verdict::Done {
                        output: json!({"choice": choice, "values": sample, "note": null, "by": "preview", "at": when(now)}),
                        ports,
                    });
                }
                let kept = s.resume.as_ref().and_then(|r| r["until"].as_i64());
                let until = match (kept, &c.deadline) {
                    (Some(t), _) => Some(t),
                    (None, Some(d)) => {
                        Some(crate::schedule::after(now, crate::schedule::span(&text(d)?)?, tz)?)
                    }
                    _ => None,
                };
                let mut w = Wait::new(WaitKind::Person, format!("question:{}", s.id), question)
                    .data(json!({"details": details, "choices": c.choices, "fields": fields}));
                w.until = until;
                Verdict::Wait(w)
            }
            Kind::Workflow => {
                let c: SubworkflowConfig = node.config().map_err(bad)?;
                crate::fixed::check(&node, &self.plan.def.settings.values)?;
                let input = crate::expr::fill_map(&c.input, &ctx)?;
                s.input = Some(json!({"workflow_id": c.workflow_id, "input": input}));
                let child = crate::engine::start::child(self.tx, &self.run, s, &c.workflow_id, input)?;
                match child {
                    crate::engine::start::Child::Waiting(run) => {
                        let because = format!("Running \"{}\".", run.title);
                        Verdict::Wait(Wait::new(WaitKind::Workflow, format!("run:{}", run.id), because))
                    }
                    crate::engine::start::Child::Finished(output) => Verdict::out(output),
                }
            }
            other => return Err(Error::internal(format!("{} is not decided in place", other.as_str()))),
        })
    }
}
