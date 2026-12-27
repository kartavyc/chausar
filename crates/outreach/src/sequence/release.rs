//! Whether somebody besides the owner still has a say in a message. Another module may need its own
//! yes for exactly these words, such as a candidate's to an email written for them. It is asked in
//! the same transaction as each decision, so approving here, one by one or many at once, changing,
//! retiming and sending all meet the same answer.

use super::store::{self, InFlight, Seq, Step};
use crate::About;
use crate::outside::Account;
use crate::preflight::{BlockKind, Verdict};
use chausar_connect::inbox::EmailSend;
use chausar_kernel::address::Address;
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{Code, Drafted, Error, Kernel, Releasing, Result, Withheld};
use serde_json::json;

pub fn withheld(
    k: &Kernel,
    c: &Connection,
    s: &Seq,
    st: &Step,
    sender: Option<&str>,
) -> Result<Option<Withheld>> {
    let to = Address::parse(&s.address, Some(&s.channel))?;
    // Generic mail can still need consent. Only versioned drafts can carry an answer to it.
    let version = store::checks_draft(s).then(|| store::fingerprint(s, st, sender));
    k.withheld(
        c,
        &s.workspace_id,
        &Releasing {
            to: &to,
            about: s.about.as_ref().map(about),
            purpose: &s.purpose,
            files: !st.files.is_empty(),
            prepared: version.as_deref().map(|version| Drafted {
                sequence: &s.id,
                step: &st.id,
                connection_id: &s.connection_id,
                version,
                revised_at: st.revised_at,
            }),
        },
    )
}
/// The message that is leaving right now.
pub fn flying(k: &Kernel, c: &Connection, f: &InFlight, accounts: &[Account]) -> Result<Option<Withheld>> {
    let s = store::get(c, &f.sequence)?;
    let st = store::steps(c, &s.id)?
        .into_iter()
        .find(|x| x.id == f.step)
        .ok_or_else(|| Error::not_found("message", &f.step))?;
    let from = accounts.iter().find(|a| a.id == s.connection_id).map(|a| a.label.as_str());
    withheld(k, c, &s, &st, from)
}
pub fn about(a: &About) -> (&str, &str) {
    (&a.kind, &a.id)
}

/// A message written straight into the inbox, without a prepared version to agree to.
pub fn direct(
    k: &Kernel,
    c: &Connection,
    ws: &str,
    to: &Address,
    about: Option<(&str, &str)>,
    purpose: &str,
    files: bool,
) -> Result<Option<Withheld>> {
    k.withheld(c, ws, &Releasing { to, about, purpose, files, prepared: None })
}

/// Match the email that will actually leave. Knowing an in-flight step's key cannot authorize a
/// different inbox message, even when the subject or files were changed after preflight.
pub fn at_dispatch(
    k: &Kernel,
    c: &Connection,
    ws: &str,
    channel: &str,
    to: &Address,
    purpose: &str,
    email: &EmailSend<'_>,
) -> Result<Option<Withheld>> {
    // A reply in a known employer conversation still needs a reviewed version when its caller
    // leaves out the purpose and candidate.
    let employer_thread = c.query_row(
        "SELECT EXISTS(SELECT 1 FROM outreach_sequences WHERE workspace_id=? AND thread_id=? AND purpose='job_application')",
        params![ws, email.thread], |r| r.get::<_, bool>(0),
    )?;
    if (!employer_thread || purpose == "job_application")
        && let Some((step, _)) = email.key.strip_prefix("outreach:").and_then(|key| key.split_once(':'))
        && let Some(sequence) = c
            .query_row(
                "SELECT sequence_id FROM outreach_steps WHERE id=? AND workspace_id=?",
                params![step, ws],
                |r| r.get::<_, String>(0),
            )
            .optional()?
    {
        let s = store::get_in(c, ws, &sequence)?;
        if store::checks_draft(&s) {
            let st = store::steps(c, &s.id)?
                .into_iter()
                .find(|st| st.id == step)
                .ok_or_else(|| Error::not_found("message", step))?;
            if store::checks_step(&s, &st.only_while) {
                let version = store::fingerprint(&s, &st, s.sender.as_deref());
                if st.state != super::StepState::Sending
                    || st.send_key() != email.key
                    || st.text != email.text
                    || s.channel != channel
                    || s.address != to.text()
                    || s.purpose != purpose
                    || s.connection_id != email.from
                    || s.about.as_ref().map(about) != email.about
                    || st.subject.as_deref().unwrap_or_default() != email.subject
                    || s.thread_id.as_deref().is_some_and(|id| id != email.thread)
                    || !email.attachments.iter().map(Option::as_ref).eq(st.files.iter().map(Some))
                    || st.approved_fingerprint.as_deref() != Some(version.as_str())
                {
                    return Ok(Some(Withheld::Never(
                        "This changed after you read it, so it was not approved.".into(),
                    )));
                }
                return withheld(k, c, &s, &st, s.sender.as_deref());
            }
        }
    }
    direct(
        k,
        c,
        ws,
        to,
        email.about,
        if employer_thread { "job_application" } else { purpose },
        !email.attachments.is_empty(),
    )
}
/// Refuse to write what no yes could ever let go. A yes that is only missing is no reason: nobody
/// can be asked about a message before it is written.
pub fn possible(k: &Kernel, c: &Connection, s: &Seq, written: impl Fn(&Step) -> bool) -> Result<()> {
    for st in store::steps(c, &s.id)? {
        if written(&st)
            && let Some(why @ Withheld::Never(_)) = withheld(k, c, s, &st, s.sender.as_deref())?
        {
            return Err(refused(&why));
        }
    }
    Ok(())
}
fn code(w: &Withheld) -> &'static str {
    match w {
        Withheld::NotYet(_) => "yes_missing",
        Withheld::Never(_) => "cannot_go",
    }
}
pub fn refused(w: &Withheld) -> Error {
    Error::new(Code::NotAllowedNow, w.why()).data(json!({ "block": code(w) }))
}
/// Among the checks. A missing yes is not something wrong with the words or the person, so it does
/// not count as one: the screen where that yes is recorded has to stay usable.
pub fn show(v: &mut Verdict, w: &Withheld) {
    let kind = if matches!(w, Withheld::Never(_)) { BlockKind::Text } else { BlockKind::Setup };
    v.stop(code(w), kind, w.why().into());
}
