//! What others may ask of outreach.

use crate::address::Address;
use crate::preflight::{self, Asked, PreflightInput, Verdict};
use crate::sequence::store::{self, OutreachList, OutreachPage, Sequence};
use crate::sequence::{authority, desk, edit, release, start as begin};
use crate::settings::{self, Exclusions, LimitsSave, Purpose, Settings};
use crate::{erase, is_person, limits, outside, person_only, rules};
use chausar_kernel::{Actor, ById, Code, Ctx, Effect, Empty, Error, Facts, Op, Result, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

fn rule_facts(summary: &'static str) -> impl Fn(&Value) -> Facts + Send + Sync + 'static {
    move |_| Facts { summary: Some(summary.into()), ..Default::default() }
}

/// Stopping and pausing name only which of the two it is and which sequence, so that a yes to one is
/// never a yes to the other or to another sequence. No recipient and no record: rules about people or
/// records must never make it harder to stop a message than it is today.
fn ending(verb: &str, v: &Value, what: &str) -> Facts {
    Facts {
        content: Some(store::digest(&json!([verb, v["id"].as_str().unwrap_or_default()]))),
        summary: Some(what.into()),
        ..Default::default()
    }
}

/// The sequence as it is now, with who it would go out as and how each waiting message fares.
pub async fn show(c: &Ctx, id: &str) -> Result<Sequence> {
    let ws = c.workspace()?.to_string();
    let accounts = outside::accounts(c).await?;
    let now = c.k.now();
    let mut v = c.read(|db| {
        let s = store::get_in(db, &ws, id)?;
        let from = accounts.iter().find(|a| a.id == s.connection_id);
        let mut v = store::view(db, s.clone(), from.map(|a| a.label.as_str()), now)?;
        for (shown, st) in v.steps.iter_mut().zip(store::steps(db, id)?) {
            if matches!(st.state, crate::sequence::StepState::Draft | crate::sequence::StepState::Approved) {
                let mut checks = edit::judge(db, &s, &st, &accounts, now, true)?;
                if let Some(why) = release::withheld(&c.k, db, &s, &st, from.map(|a| a.label.as_str()))? {
                    release::show(&mut checks, &why);
                }
                shown.checks = Some(checks);
            }
        }
        Ok(v)
    })?;
    // A permission that forbids a message is shown with the rest of its checks.
    let (s, steps) = c.read(|db| {
        let s = store::get_in(db, &ws, id)?;
        Ok((s.clone(), store::steps(db, &s.id)?))
    })?;
    for (shown, st) in v.steps.iter_mut().zip(&steps) {
        if let Some(checks) = shown.checks.as_mut() {
            authority::show_forbidden(c, &s, st, checks).await?;
        }
    }
    Ok(v)
}

async fn preflight(c: &Ctx, mut i: PreflightInput) -> Result<Verdict> {
    let ws = c.workspace()?.to_string();
    let sending = matches!(&c.actor, Actor::System { name } if name == "inbox");
    let copies = std::mem::take(&mut i.copies);
    if !copies.is_empty() {
        if !sending || i.channel != "mail" {
            return Err(Error::invalid("Use a single email address without a display name."));
        }
        // Copies only belong to new letters. A client's existing conversation
        // cannot authorize use of their mailbox for anyone else.
        i.reply_to_thread = None;
    }
    let accounts = outside::accounts(c).await?;
    // Whose account it is, in code, before anything is judged. A message already on its way as a
    // sequence was checked with the sequence, so this only speaks for messages written directly.
    let mut client_problem = None;
    if let Some(f) = i.from.clone() {
        match outside::sender_in(
            c,
            &accounts,
            &i.channel,
            Some(&f),
            i.about.as_ref(),
            i.reply_to_thread.as_deref().map(|t| (t, i.to.as_str())),
        )
        .await
        {
            Ok((a, _)) => i.from = Some(crate::Sender::account(&a.id)),
            Err(e) => {
                let words = [Some(e.message), e.recovery].into_iter().flatten().collect::<Vec<_>>().join(" ");
                client_problem = Some(("sender_client", words));
            }
        }
    }
    let basis = match &i.basis {
        Some(b) if b.kind != "message" => outside::record_exists(c, &b.kind, &b.id).await?,
        _ => false,
    };
    // The inbox asks just before it sends. Then the answer also counts the message, in the same
    // transaction, so two at once cannot both take the last place under a limit.
    c.write(|tx| {
        let flying = if sending { store::in_flight(tx, &ws, &i.text)? } else { vec![] };
        let mut reserved = Vec::new();
        let mut check = |i: &PreflightInput| -> Result<Verdict> {
            let who = preflight::recipient(tx, &ws, i);
            let exact = who.as_ref().ok().map(crate::address::Address::text);
            let same_recipient = |f: &&store::InFlight| Some(&f.exact) == exact.as_ref();
            let mine = flying
                .iter()
                .filter(same_recipient)
                .find(|f| {
                    i.send_key.as_deref() == Some(f.send_key.as_str())
                        && i.from.as_ref().and_then(|a| a.connection_id.as_deref())
                            == Some(f.connection_id.as_str())
                })
                .or_else(|| flying.iter().filter(same_recipient).find(|f| !f.must_match))
                // A single-person sequence can never approve a copied letter.
                .filter(|_| copies.is_empty());
            let mut m = i.clone();
            if let Some(f) = mine {
                (m.purpose, m.about, m.evidence, m.timezone) =
                    (Some(f.purpose.clone()), f.about.clone(), f.evidence.clone(), f.timezone.clone());
            }
            let mut w = preflight::load(
                tx,
                &ws,
                tx.now,
                &Asked {
                    message: &m,
                    who: &who,
                    accounts: &accounts,
                    step: mine,
                    basis_found: basis,
                    reserved: &reserved,
                },
            )?;
            w.other_recipient = mine.is_none() && !flying.is_empty();
            if mine.is_none() && client_problem.is_some() {
                w.sender_problem = client_problem.clone();
            }
            let mut v = preflight::check(&m, &who, &w);
            if let Ok(a) = &who
                && let Some(why) = preflight::leave_alone(&c.k, tx, &ws, a, m.about.as_ref())?
            {
                v.stop("not_now", preflight::BlockKind::Setup, why);
            }
            if let Ok(a) = &who
                && let Some(why) = match mine.filter(|f| f.must_match) {
                    Some(f) => release::flying(&c.k, tx, f, &accounts)?,
                    None => release::direct(
                        &c.k,
                        tx,
                        &ws,
                        a,
                        i.about.as_ref().map(release::about),
                        &crate::consent::purpose_name(i.purpose.as_deref().unwrap_or("direct"))?,
                        false,
                    )?,
                }
            {
                release::show(&mut v, &why);
            }
            if sending
                && v.ok
                && mine.is_none()
                && let Ok(a) = &who
            {
                reserved.push(limits::reserve(tx, &ws, a, &m.channel, &m.text, None)?);
            }
            Ok(v)
        };
        if copies.is_empty() {
            return check(&i);
        }
        // A later recipient must see earlier reservations for the daily and
        // domain limits. A block is a normal verdict, so roll those writes back
        // explicitly. Errors already roll back the enclosing transaction.
        tx.execute_batch("SAVEPOINT copied_letter")?;
        let mut verdict = check(&i)?;
        for to in &copies {
            if !verdict.ok {
                break;
            }
            i.to.clone_from(to);
            verdict = check(&i)?;
        }
        if !verdict.ok {
            tx.execute_batch("ROLLBACK TO copied_letter")?;
        }
        tx.execute_batch("RELEASE copied_letter")?;
        Ok(verdict)
    })
}

async fn start(c: &Ctx, mut i: begin::OutreachStart) -> Result<Sequence> {
    let ws = c.workspace()?.to_string();
    let accounts = outside::accounts(c).await?;
    let channel = i.recipient.channel.trim().to_lowercase();
    if channel.is_empty() {
        return Err(Error::invalid("Say which channel to write on, such as gmail or whatsapp."));
    }
    let (account, client) =
        outside::sender(c, &accounts, &channel, i.from.as_ref(), i.about.as_ref()).await?;
    // Said now rather than when the first message is due. The last look before sending asks again.
    let held = c.read(|db| {
        let code = settings::code(db, &ws)?;
        match Address::parse_in(&i.recipient.address, Some(&channel), code.as_deref()) {
            Ok(a) => preflight::leave_alone(&c.k, db, &ws, &a, i.about.as_ref()),
            Err(_) => Ok(None),
        }
    })?;
    if let Some(why) = held {
        return Err(Error::new(Code::NotAllowedNow, why).recovery("Nothing was written to them."));
    }
    let basis = match &i.basis {
        Some(b) if b.record.kind != "message" => {
            outside::record_exists(c, &b.record.kind, &b.record.id).await?
        }
        _ => false,
    };
    // What a template says, from the account that holds it, before anybody reads or approves anything.
    for st in &mut i.steps {
        crate::wording::settle(c, &account.id, &account.connector, st.template.as_ref(), &mut st.text)
            .await?;
    }
    // The files that go with each message, as they are now, before anybody reads or approves anything.
    for st in &mut i.steps {
        st.attached = chausar_connect::attach::resolve(c, &account.connector, &st.files).await?;
    }
    let facts = authority::facts(
        c,
        &json!({ "to": i.recipient.address, "channel": account.connector, "from": { "connection_id": account.id }, "text": i.steps.first().map(|s| &s.text), "key": "not sent yet" }),
    )
    .await?;
    let (id, existing) = c.write(|tx| {
        let (id, existing) = begin::start(tx, &ws, i, &account, &accounts, basis, client.as_ref())?;
        if !existing {
            authority::wrote(tx, &id, &c.hands(tx)?)?;
            let s = store::get(tx, &id)?;
            authority::allowed(tx, &s, &facts)?;
            release::possible(&c.k, tx, &s, |_| true)?;
        }
        Ok((id, existing))
    })?;
    let mut s = show(c, &id).await?;
    s.existing = existing;
    Ok(s)
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "SendingReason")]
pub struct Reason {
    pub reason: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "MessageRules")]
pub struct Rules {
    pub rules: Vec<rules::Rule>,
    /// What each kind of message has to meet.
    pub purposes: Vec<Purpose>,
}

/// Changes something, then shows the sequence.
macro_rules! change {
    ($o:ident, $op:expr, $input:ty, $person:expr, |$tx:ident, $ws:ident, $i:ident, $c:ident| $body:expr) => {
        $o.add($op, |$c: Ctx, $i: $input| async move {
            if let Some(what) = $person {
                person_only(&$c, what)?;
            }
            let $ws = $c.workspace()?.to_string();
            $c.write(|$tx| $body)?;
            show(&$c, &$i.id).await
        });
    };
}

pub fn register(s: &mut Setup) {
    let o = &mut s.ops;
    o.add(
        Op::read("outreach.preflight", "Check a message before sending")
            .describe("Whether this message may go to this person now, and if not, why: do-not-contact list, agreement, limits, quiet hours, the account it goes out from, secrets, blanks, unapproved promises and links. Say the purpose, and from ({connection_id} or {whose}) and about when writing for someone."),
        |c: Ctx, i: PreflightInput| async move { preflight(&c, i).await },
    );
    o.add(
        Op::write("outreach.start", "Prepare a sequence of messages")
            .shows_or(crate::shows::start)
            .describe("Write one or more messages to one person, sent days apart until they answer. Nothing leaves until a person approves the exact text. Pass from when writing on someone's behalf: {connection_id} (connections.list) or {whose: {type, id}}, the client whose mailbox it is, which is resolved in code to the one usable account that belongs to them and carries the channel, and basis for anything within an existing relationship, such as a payment reminder. If one with the same words is already open for the same person, record and purpose, that one is returned with existing set; with other words the call is refused, because nothing new would be made, unless if_open is give_back, for a caller that then changes the open one with outreach.revise.")
            .facts(|v| {
                let to = v["recipient"]["address"].as_str();
                let n = v["steps"].as_array().map_or(0, Vec::len);
                Facts {
                    recipient: to.map(Into::into),
                    object_id: v["about"]["id"].as_str().map(Into::into),
                    summary: Some(format!(
                        "Prepare {n} {} to {}. Each is sent only after a person approves its text.",
                        if n == 1 { "message" } else { "messages" },
                        to.unwrap_or("someone")
                    )),
                    ..Default::default()
                }
            }),
        |c: Ctx, i: begin::OutreachStart| async move { start(&c, i).await },
    );
    o.add(
        Op::read("outreach.get", "See a sequence").describe("What will be sent, to whom, from which account and when, what was sent, and how each waiting message fares against the rules."),
        |c: Ctx, i: ById| async move { show(&c, &i.id).await },
    );
    o.add(
        Op::read("outreach.list", "List sequences").describe("Sequences, those needing a decision first."),
        |c: Ctx, i: OutreachList| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| -> Result<OutreachPage> {
                let key =
                    i.address.as_deref().map(|a| crate::consent::any_channel(db, &ws, a)).transpose()?;
                store::list(db, &ws, &i, key)
            })
        },
    );
    o.add(
        Op::new(Effect::Delete, "outreach.forget_about", "Remove what outreach holds about records")
            .facts_in(|c: Ctx, v: Value| async move {
                // A yes shows which records and how many messages, and is for exactly these: a change is a new request.
                let about: Vec<crate::About> = serde_json::from_value(v["about"].clone()).unwrap_or_default();
                let counted = match c.workspace() {
                    Ok(ws) => c.read(|db| Ok((erase::preview(db, ws, &about)?, erase::shown(db, ws, &about)?))).ok(),
                    Err(_) => None,
                };
                let records = about.iter().map(|a| a.id.as_str()).collect::<std::collections::BTreeSet<_>>().len();
                match counted {
                    // What an agent or a workflow wrote is listed first and by itself (safety review five, 43).
                    Some(((_, _, h), shown)) => {
                        let (summary, _) = erase::question(&shown, records);
                        Facts { summary: Some(summary), content: Some(h), ..Default::default() }
                    }
                    None => Facts {
                        summary: Some(format!("Remove the names, addresses, texts and replies of every message about {records} record{} from outreach", if records == 1 { "" } else { "s" })),
                        ..Default::default()
                    },
                }
            })
            .shows_in(erase::shows)
            .describe("When a client leaves: stops what is still waiting to leave, then removes from every sequence about these records (or resting on them) the recipient's name and address, the subjects and texts, the replies and what was read from them, and what hangs on them: answered requests for approval, the readable parts of receipts, events, and the copies among the records. A message whose outcome is not known (uncertain, or leaving now) is named and left whole. Each sequence keeps its purpose, dates, counts and how it ended, so figures come out the same. Nobody is put on, or taken off, the do-not-contact list, and what people agreed or refused stays: someone who asked to stop stays stopped for every client. The answer counts what was removed and what was kept, never the old values. Does not reach the mailbox itself, which is the client's, nor messages the inbox keeps."),
        |c: Ctx, i: erase::ForgetAbout| async move {
            let ws = c.workspace()?.to_string();
            let out = c.write(|tx| erase::erase(tx, &ws, &i))?;
            // Pages freed before now may still hold old copies of rows: rebuild the file.
            if out.cleared > 0 {
                let _ = c.k.db().vacuum();
                let _ = c.k.db().checkpoint();
            }
            Ok(out)
        },
    );
    o.add(
        Op::read("outreach.about", "What has been sent about a record")
            .describe("How many messages went out about this record, when the last one did, how many still wait, and how it ended. A message we cannot confirm counts as sent."),
        |c: Ctx, i: desk::AboutQuery| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| desk::about(db, &ws, &i))
        },
    );
    o.add(
        Op::read("outreach.prepared", "Messages waiting for approval")
            .describe("Every message due by the end of the day that a person still has to approve, with its full text and how it fares against the rules."),
        |c: Ctx, i: desk::PreparedQuery| async move {
            let ws = c.workspace()?.to_string();
            let accounts = outside::accounts(&c).await?;
            let mut page = c.read(|db| desk::prepared(db, &ws, &i, &accounts, c.k.now()))?;
            for m in &mut page.messages {
                let found = c.read(|db| {
                    let s = store::get_in(db, &ws, &m.id)?;
                    let st = store::steps(db, &s.id)?.into_iter().find(|x| x.id == m.step);
                    if let Some(st) = &st
                        && let Some(why) = release::withheld(&c.k, db, &s, st, m.sender.as_deref())?
                    {
                        release::show(&mut m.checks, &why);
                    }
                    Ok(st.map(|st| (s, st)))
                })?;
                if let Some((s, st)) = found {
                    authority::show_forbidden(&c, &s, &st, &mut m.checks).await?;
                }
            }
            Ok(page)
        },
    );
    o.add(
        Op::write("outreach.approve", "Approve messages")
            .ui_only()
            .for_team()
            .shows_or(crate::shows::approve),
        |c: Ctx, i: edit::OutreachApprove| async move {
            person_only(&c, "approve a message")?;
            let ws = c.workspace()?.to_string();
            let accounts = outside::accounts(&c).await?;
            let facts = edit::facts(&c, &ws, &i).await?;
            c.write(|tx| edit::approve(&c.k, tx, &ws, &i, &accounts, &c.actor, &facts))?;
            show(&c, &i.id).await
        },
    );
    o.add(
        Op::write("outreach.approve_many", "Approve several messages")
            .ui_only()
            .for_team()
            .shows_or(crate::shows::approve_many),
        |c: Ctx, i: desk::ApproveMany| async move {
            person_only(&c, "approve a message")?;
            let ws = c.workspace()?.to_string();
            let accounts = outside::accounts(&c).await?;
            desk::approve_many(&c, &ws, i, &accounts).await
        },
    );
    change!(
        o,
        Op::write("outreach.undo", "Take back an approval").ui_only().for_team(),
        edit::OneStep,
        Some("take back an approval"),
        |tx, ws, i, c| edit::undo(tx, &ws, &i)
    );
    o.add(
        Op::write("outreach.revise", "Change a message before it goes").describe("Change the text, subject or wait of a message that has not left, or add one at the end. Takes back any approval it had. A message with a template has no words of its own: they are the template's, filled in.")
            .facts_in(|c: Ctx, v: Value| async move { edit::about_step(&c, &v, "Change a message") }),
        |c: Ctx, mut i: edit::OutreachRevise| async move {
            let ws = c.workspace()?.to_string();
            // What the template says, before the change is written.
            let known = c.read(|db| {
                let s = store::get_in(db, &ws, &i.id)?;
                let steps = store::steps(db, &s.id)?;
                let had = match &i.step {
                    Some(w) => store::pick(&steps, w).ok().and_then(|st| st.template.clone()),
                    None => None,
                };
                Ok((s.connection_id, s.channel, had))
            })?;
            let (connection, channel, had) = known;
            let channel_of = channel.clone();
            let template = i.template.clone().or(had);
            if template.is_some() && (i.template.is_some() || i.text.is_some()) {
                let connector = outside::accounts(&c).await?.into_iter().find(|a| a.id == connection).map_or(channel, |a| a.connector);
                let mut text = i.text.clone().unwrap_or_default();
                crate::wording::settle(&c, &connection, &connector, template.as_ref(), &mut text).await?;
                i.text = Some(text);
            }
            if let Some(files) = &i.files {
                let connector = outside::accounts(&c).await?.into_iter().find(|a| a.id == connection).map_or(channel_of.clone(), |a| a.connector);
                i.attached = Some(chausar_connect::attach::resolve(&c, &connector, files).await?);
            }
            c.write(|tx| edit::revise(&c.k, tx, &ws, &i, &c.hands(tx)?))?;
            show(&c, &i.id).await
        },
    );
    change!(
        o,
        Op::write("outreach.skip", "Leave a message out")
            .facts_in(|c: Ctx, v: Value| async move { edit::about_step(&c, &v, "Leave out a message") }),
        edit::OneStep,
        None::<&str>,
        |tx, ws, i, c| edit::skip(tx, &ws, &i, is_person(&c.actor))
    );
    change!(
        o,
        Op::write("outreach.stop", "Stop a sequence")
            .describe("End it for good. Nothing more is sent.")
            .facts(|v| ending("stop", v, "Stop a sequence")),
        edit::WithReason,
        None::<&str>,
        |tx, ws, i, c| edit::stop(tx, &ws, &i)
    );
    change!(
        o,
        Op::write("outreach.pause", "Pause a sequence").facts(|v| ending("pause", v, "Pause a sequence")),
        edit::WithReason,
        None::<&str>,
        |tx, ws, i, c| edit::pause(tx, &ws, &i)
    );
    change!(
        o,
        Op::write("outreach.resume", "Resume a sequence").ui_only().for_team(),
        ById,
        Some("resume a sequence"),
        |tx, ws, i, c| edit::resume(tx, &ws, &i.id)
    );
    change!(
        o,
        Op::write("outreach.settle", "Say whether a message was sent").ui_only().for_team(),
        edit::OutreachSettle,
        Some("say what happened to a message"),
        |tx, ws, i, c| {
            let s = store::get_in(tx, &ws, &i.id)?;
            let steps = store::steps(tx, &s.id)?;
            crate::sequence::reconcile::decide(tx, &s, store::pick(&steps, &i.step)?, i.sent)
        }
    );

    o.add(
        Op::read("outreach.health", "Sending health").describe("Whether sending is on, the limits in plain words, what went today, and recent bounces and complaints."),
        |c: Ctx, _: Empty| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| limits::health(db, &ws, c.k.now()))
        },
    );
    o.add(
        Op::new(Effect::Admin, "outreach.limits_save", "Change sending limits and timing")
            .describe("Daily limits, the gap between messages, quiet hours, working days and allowed links. Only what you pass changes; name a setting in clear to return it to its default.")
            .facts(rule_facts("Change outreach limits and timing"))
            .shows_or(crate::shows::limits),
        |c: Ctx, i: LimitsSave| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| -> Result<Settings> { settings::save(tx, &ws, &i) })
        },
    );
    o.add(
        Op::write("outreach.hold_all", "Pause all sending")
            .describe("Stop all outreach at once. Only a person can switch it back on."),
        |c: Ctx, i: Reason| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                limits::trip(tx, &ws, i.reason.trim())?;
                limits::breaker(tx, &ws)
            })
        },
    );
    o.add(
        Op::new(Effect::Admin, "outreach.switch_on", "Switch sending back on").ui_only(),
        |c: Ctx, _: Empty| async move {
            person_only(&c, "switch sending back on")?;
            let ws = c.workspace()?.to_string();
            c.write(|tx| limits::reset(tx, &ws))
        },
    );

    o.add(Op::read("outreach.rules", "See the rules for messages"), |c: Ctx, _: Empty| async move {
        let ws = c.workspace()?.to_string();
        c.read(|db| Ok(Rules { rules: rules::list(db, &ws)?, purposes: settings::purposes(db, &ws)? }))
    });
    o.add(
        Op::new(Effect::Admin, "outreach.rule_save", "Add or change a message rule")
            .describe("Stop, warn about or allow particular wording. Try it first with outreach.rule_try.")
            .facts(rule_facts("Change what may be said in messages"))
            .shows_or(crate::shows::rule),
        |c: Ctx, i: rules::Rule| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| rules::save(tx, &ws, i, &c.actor.to_string()))
        },
    );
    o.add(
        Op::read("outreach.rule_try", "Try a message rule").describe("What a rule would newly stop, allow or warn about, on example messages and your own recent ones, without saving it."),
        |c: Ctx, i: rules::Rule| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| {
                let mut q = db.prepare("SELECT text FROM outreach_steps WHERE workspace_id=? AND sent_at IS NOT NULL ORDER BY sent_at DESC LIMIT 200")?;
                let sent: Vec<String> = q.query_map([&ws], |r| r.get(0))?.collect::<chausar_kernel::rusqlite::Result<_>>()?;
                rules::try_rule(i, &sent, &rules::ready(db, &ws)?)
            })
        },
    );
    o.add(
        Op::new(Effect::Admin, "outreach.purpose_save", "Add or change a purpose")
            .describe("Describe a kind of message: whether it needs agreement first, and whether it is unasked or rests on existing business.")
            .facts(rule_facts("Change what a kind of message has to meet"))
            .shows_or(crate::shows::purpose),
        |c: Ctx, i: Purpose| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| settings::purpose_save(tx, &ws, i, &c.actor.to_string()))
        },
    );
    o.add(
        Op::write("outreach.exclusions_save", "Set places to leave alone for a customer")
            .describe("Domains this customer does not want contacted on their behalf, such as their employer. An empty list records that they named none. Only a person can take one away."),
        |c: Ctx, i: Exclusions| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                let before = settings::exclusions(tx, &ws, &i.about)?.unwrap_or_default();
                let after = settings::exclusions_save(tx, &ws, &i)?;
                if !is_person(&c.actor) && before.iter().any(|d| !after.domains.contains(d)) {
                    return Err(Error::new(Code::Denied, "Only a person can take a place off this list.").recovery("Pass the places already there as well, or ask the owner.").data(json!({ "domains": before })));
                }
                Ok(after)
            })
        },
    );
}
