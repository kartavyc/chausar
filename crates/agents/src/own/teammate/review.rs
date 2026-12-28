use super::{AgentMessage, Delivery, agent, caller, check_recipient, delivery, transfer, words};
use chausar_files::model::File;
use chausar_kernel::{Ctx, Error, Facts, Result, shown::Shown};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub(super) async fn show(c: Ctx, input: Value) -> Result<Vec<Shown>> {
    let input: AgentMessage = chausar_kernel::op::parse(input)?;
    // Attachment access uses the same membership and file policy checks as delivery.
    c.k.db().write(|tx| {
        let run = caller(&c, tx)?;
        let target = agent::find(tx, &run.workspace_id, &input.to)?;
        if target.hidden {
            return Err(Error::not_found("agent", &input.to));
        }
        check_recipient(tx, &run, &target)?;
        let delivery = delivery(tx, &run, &target, &input)?;
        if !input.files.is_empty() || !input.images.is_empty() {
            transfer::check_parties(&c, tx, &run, &target, delivery.parent.as_ref().map(|p| &p.run))?;
        }
        let files = transfer::revisions(tx, &run.workspace_id, &input.files, &input.images)?;
        lines(&target, &input, &delivery, &files)
    })
}

fn lines(
    target: &agent::Agent,
    input: &AgentMessage,
    delivery: &Delivery,
    files: &[File],
) -> Result<Vec<Shown>> {
    let (text, reaction, attached) = words(input)?;
    let mut shown = vec![Shown::new("Teammate recipient", format!("{} ({})", target.name, target.id))];
    if !text.is_empty() {
        shown.push(Shown::new("Teammate message", text));
    }
    if let Some(m) = &delivery.request
        && delivery.record_reply
    {
        shown.push(Shown::new("Reply to teammate message", &m.id));
    }
    if let Some(emoji) = reaction {
        shown.push(Shown::new("Reaction", emoji));
    }
    for file in files {
        let line = Shown::file(&file.path, file.size, &file.sha256);
        if file.mime.starts_with("image/") {
            shown.push(Shown { digest: line.digest, ..Shown::new("Inline image attachment", line.text) });
        } else {
            shown.push(line);
        }
    }
    let note = "Note";
    let mut effect = if reaction.is_some() && text.is_empty() && !attached {
        Shown::new(note, "Add a reaction without starting new work.")
    } else if let Some(parent) = &delivery.parent {
        if parent.reference.is_some() {
            Shown::new(note, "Send the reply and let the teammate continue their waiting work.")
        } else if delivery.request.is_some() {
            Shown::new(note, "Record the reply in the teammate conversation without starting new work.")
        } else {
            Shown::new(note, "Send the message to the teammate’s existing work.")
        }
    } else if input.wait {
        Shown::new(note, "Start work for the teammate and wait for a reply.")
    } else {
        Shown::new(note, "Start work for the teammate without waiting for a reply.")
    };
    // The waiting work and the original request can be resolved implicitly from the calling run.
    let route = json!([
        delivery.parent.as_ref().map(|p| &p.run.id),
        delivery.parent.as_ref().and_then(|p| p.wait.as_ref()).map(|w| &w.id),
        delivery.request.as_ref().map(|m| &m.id),
    ]);
    effect.digest = Some(hex::encode(Sha256::digest(route.to_string())));
    shown.push(effect);
    Ok(shown)
}

pub(super) fn hold(
    agreed: &Facts,
    target: &agent::Agent,
    input: &AgentMessage,
    delivery: &Delivery,
    files: &[File],
) -> Result<()> {
    let current = lines(target, input, delivery, files)?;
    let reviewed = current
        .iter()
        .zip(&agreed.shown)
        .all(|(x, y)| x.label == y.label && x.text == y.text && x.digest == y.digest);
    if current.len() != agreed.shown.len() || !reviewed {
        return Err(Error::conflict("Teammate delivery changed. Review the message again."));
    }
    Ok(())
}
