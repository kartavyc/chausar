//! What happened here, written as changes to the old service's databases.
//!
//! Every piece can be loaded twice without doing anything the second time, and comes with a question
//! that says whether a database already has it. The old service decides whom to write to from these
//! tables alone, so whatever is missing here is done to somebody a second time.

use crate::db::{all, strings};
use crate::machines::*;
use crate::{candidates, import, time};
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Ms, Result, enum_col};
use std::collections::BTreeMap;

pub struct Piece {
    pub file: &'static str,
    /// For the owner, with references only.
    pub what: String,
    pub load: String,
    /// Answers 1 when the database has it.
    pub probe: String,
}
/// A mailbox's own ids for an email of ours and for the answers to it.
#[derive(Default)]
pub struct Mailbox {
    /// Our message id to the mailbox's id, its conversation and the email's own id.
    pub out: BTreeMap<String, (String, String, Option<String>)>,
    /// Sequence id to the answers in its conversation: id and conversation.
    pub answers: BTreeMap<String, Vec<(String, String)>>,
    /// Subject and words of each email, by sequence and step. A later one answers under the subject.
    pub words: BTreeMap<(String, i64), (String, String)>,
}

fn q(s: &str) -> String {
    format!("'{}'", s.replace('\0', "").replace('\'', "''"))
}
fn or(s: Option<&str>) -> String {
    s.map_or_else(|| "NULL".into(), q)
}
fn at(t: Ms) -> String {
    q(&time::iso(t))
}
fn when(t: Option<Ms>) -> String {
    t.map_or_else(|| "NULL".into(), at)
}

/// Everything the old service has to know before it starts again.
pub fn pieces(
    c: &Connection,
    ws: &str,
    mail: &Mailbox,
    blocks: &[(String, String, Ms)],
    now: Ms,
) -> Result<Vec<Piece>> {
    let mut out = vec![];
    emails(c, ws, mail, &mut out)?;
    waiting(now, &mut out);
    for p in people(c, ws)? {
        person(c, ws, &p, now, &mut out)?;
    }
    erased(c, ws, now, &mut out)?;
    for (value, why, since) in blocks {
        out.push(Piece {
            file: "resources",
            what: "somebody on the do-not-contact list".into(),
            load: format!(
                "INSERT OR IGNORE INTO do_not_contact(value,reason,since) VALUES({},{},{});",
                q(value),
                q(why),
                at(*since)
            ),
            probe: format!(
                "SELECT EXISTS(SELECT 1 FROM do_not_contact WHERE lower(value)=lower({}))",
                q(value)
            ),
        });
    }
    Ok(out)
}

struct Went {
    id: String,
    who: String,
    to: String,
    first: bool,
    step: i64,
    at: Ms,
    message: Option<String>,
    sequence: Option<String>,
    company: String,
    title: String,
    url: Option<String>,
}
fn emails(c: &Connection, ws: &str, mail: &Mailbox, out: &mut Vec<Piece>) -> Result<()> {
    // Emails the old service has down as not sent, though they left or may have.
    for (key, id, sent) in all(
        c,
        "SELECT i.key, s.id, s.sent_at FROM careers_sends s JOIN careers_import_rows i ON i.workspace_id=s.workspace_id AND i.source='outbox.drafts' AND i.entity_id=s.id WHERE s.workspace_id=? AND s.origin='switchkar' AND s.provider_id IS NULL ORDER BY s.sent_at, s.id",
        [ws],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Ms>(2)?)),
    )? {
        out.push(Piece {
            file: "outbox",
            what: format!("email {key}, which may have left already"),
            load: format!("UPDATE drafts SET status='sent', sent_at=coalesce(sent_at,{}), error=NULL, approval_evidence=coalesce(approval_evidence,{}) WHERE id={} AND status<>'sent';", at(sent), q(&format!("counted as sent, {id}")), q(&key)),
            probe: format!("SELECT EXISTS(SELECT 1 FROM drafts WHERE id={} AND status='sent')", q(&key)),
        });
    }
    let went = all(
        c,
        "SELECT s.*, c.ref AS who, coalesce(o.company,'') AS company, coalesce(o.title,'') AS title, o.url FROM careers_sends s JOIN careers_candidates c ON c.id=s.candidate_id LEFT JOIN careers_opportunities o ON o.id=s.opportunity_id WHERE s.workspace_id=? AND s.origin='chausar' AND c.name!='Erased' ORDER BY s.sent_at, s.step, s.id",
        [ws],
        |r| {
            Ok(Went {
                id: r.get("id")?,
                who: r.get("who")?,
                to: r.get::<_, String>("recipient")?.to_lowercase(),
                first: r.get::<_, String>("kind")? == "first",
                step: r.get("step")?,
                at: r.get("sent_at")?,
                message: r.get("provider_id")?,
                sequence: r.get("sequence_id")?,
                company: r.get("company")?,
                title: r.get("title")?,
                url: r.get("url")?,
            })
        },
    )?;
    for w in &went {
        let mark = format!("{}{}", import::OURS, w.id);
        let ids = w.message.as_ref().and_then(|m| mail.out.get(m));
        let said = w.sequence.as_ref().and_then(|s| mail.words.get(&(s.clone(), w.step)));
        let (subject, body) = said.map_or(("(sent by Chausar)", "(sent by Chausar)"), |x| (&x.0, &x.1));
        let (subject, body) = (q(subject), q(body));
        let (who, to) = (q(&w.who), q(&w.to));
        let parent = if w.first {
            "NULL".into()
        } else {
            format!(
                "(SELECT min(id) FROM drafts WHERE member_ref={who} AND lower(to_email)={to} AND kind='initial' AND status='sent')"
            )
        };
        out.push(Piece {
            file: "outbox",
            what: format!("an email for {}", w.who),
            load: format!(
                "INSERT INTO drafts(member_ref,account,from_address,to_email,subject,body,kind,parent_id,purpose,created_by,created_at,hash,status,approved_at,approved_via,approval_evidence,sent_at,gmail_id,thread_id,rfc_message_id,updated_at) SELECT {who},'chausar','',{to},{subject},{body},'{}',{parent},'job_application','chausar',{at},{},'sent',{at},'chausar',{},{at},{},{},{},{at} WHERE NOT EXISTS(SELECT 1 FROM drafts WHERE approval_evidence={});",
                if w.first { "initial" } else { "follow_up" },
                q(&w.id),
                q(&mark),
                or(ids.map(|i| i.0.as_str())),
                or(ids.map(|i| i.1.as_str())),
                or(ids.and_then(|i| i.2.as_deref())),
                q(&mark),
                at = at(w.at),
            ),
            probe: format!("SELECT EXISTS(SELECT 1 FROM drafts WHERE member_ref={who} AND lower(to_email)={to} AND status='sent' AND approval_evidence={})", q(&mark)),
        });
        // The next email in the old service's series is counted from this one.
        out.push(Piece {
            file: "case",
            what: format!("how far {} got with one person", w.who),
            load: format!(
                "INSERT INTO targets(ref,company,role_title,role_url,email,status,deal_stage,seq_step,created_at) SELECT {who},{},{},{},{to},'sent','contacted',0,{at} WHERE NOT EXISTS(SELECT 1 FROM targets WHERE ref={who} AND lower(email)={to});\nUPDATE targets SET seq_step=max(coalesce(seq_step,0),{step}), last_sent_at=max(coalesce(last_sent_at,''),{at}), status=CASE WHEN status IN ('proposed','approved','drafted') THEN 'sent' ELSE status END, deal_stage=CASE WHEN coalesce(deal_stage,'prospect')='prospect' THEN 'contacted' ELSE deal_stage END WHERE ref={who} AND lower(email)={to};",
                q(&w.company), q(&w.title), or(w.url.as_deref()), at = at(w.at), step = w.step,
            ),
            probe: format!("SELECT EXISTS(SELECT 1 FROM targets WHERE ref={who} AND lower(email)={to} AND seq_step>={} AND last_sent_at>={} AND status NOT IN ('proposed','approved','drafted'))", w.step, at(w.at)),
        });
    }
    // Answers that reached us. Read again, they would be passed on to the candidate again.
    for (provider, thread, who, sender, kind, got) in all(
        c,
        "SELECT r.provider_id, r.thread_id, c.ref, r.sender, r.kind, r.received_at FROM careers_replies r JOIN careers_candidates c ON c.id=r.candidate_id WHERE r.workspace_id=? AND r.origin='chausar' AND c.name!='Erased' ORDER BY r.received_at, r.id",
        [ws],
        |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, Ms>(5)?,
            ))
        },
    )? {
        let ids = match provider.strip_prefix("outreach:") {
            Some(seq) => mail.answers.get(seq).cloned().unwrap_or_default(),
            None => vec![(provider, thread.unwrap_or_default())],
        };
        for (id, thread) in ids {
            out.push(Piece {
                file: "outbox",
                what: format!("an answer for {who}"),
                load: format!(
                    "INSERT OR IGNORE INTO replies(gmail_id,thread_id,draft_id,member_ref,from_addr,received_at,kind,status,created_at,updated_at) VALUES({id},{thr},(SELECT max(id) FROM drafts WHERE member_ref={w} AND lower(to_email)={from} AND status='sent'),{w},{from},{at},{kind},'forwarded',{at},{at});\nINSERT OR IGNORE INTO seen_inbox(gmail_id,at,result) VALUES({id},{at},'chausar');",
                    id = q(&id), thr = q(&thread), w = q(&who), from = q(&sender.to_lowercase()), at = at(got), kind = q(&kind),
                ),
                probe: format!("SELECT EXISTS(SELECT 1 FROM replies WHERE gmail_id={})", q(&id)),
            });
        }
    }
    Ok(())
}

/// Yeses and messages from before the move. Started again, the old service would act on them at once.
fn waiting(now: Ms, out: &mut Vec<Piece>) {
    for (file, what, load, probe) in [
        ("outbox", "emails approved before the move are asked about again", format!("UPDATE drafts SET status='cancelled', error='approved before Chausar took over, ask again', updated_at={} WHERE status='approved';", at(now)), "SELECT NOT EXISTS(SELECT 1 FROM drafts WHERE status='approved')"),
        ("wa", "messages written before the move are not sent", "UPDATE queue SET status='expired', error='written before Chausar took over' WHERE status IN ('draft','changes','ok');".into(), "SELECT NOT EXISTS(SELECT 1 FROM queue WHERE status IN ('draft','changes','ok'))"),
        ("case", "morning messages from before the move are not sent", format!("UPDATE digest SET sent_at={} WHERE sent_at IS NULL;", at(now)), "SELECT NOT EXISTS(SELECT 1 FROM digest WHERE sent_at IS NULL)"),
    ] {
        out.push(Piece { file, what: what.into(), load, probe: probe.into() });
    }
}

/// Whoever was looked after from here, joined here, asked to stop here, or was set aside here: that
/// can happen to somebody nobody turned on yet.
fn people(c: &Connection, ws: &str) -> Result<Vec<String>> {
    strings(
        c,
        "SELECT id FROM careers_candidates WHERE workspace_id=?1 AND name!='Erased' AND is_test=0 AND (opted_out_at IS NOT NULL OR state='closed' OR id IN (SELECT id FROM careers_clocks WHERE workspace_id=?1 AND state='paused') OR id IN (SELECT candidate_id FROM careers_enabled WHERE workspace_id=?1) OR id NOT IN (SELECT entity_id FROM careers_import_rows WHERE workspace_id=?1 AND source='case.members' AND entity_id IS NOT NULL) OR id IN (SELECT candidate_id FROM careers_sends WHERE workspace_id=?1 AND origin='chausar')) ORDER BY created_at, id",
        [ws],
    )
}
fn person(c: &Connection, ws: &str, id: &str, now: Ms, out: &mut Vec<Piece>) -> Result<()> {
    let p = candidates::get(c, id)?;
    let who = q(&p.reference);
    let stage = p.stage.as_str();
    let known = !strings(
        c,
        "SELECT key FROM careers_import_rows WHERE workspace_id=? AND source='case.members' AND entity_id=?",
        [ws, id],
    )?
    .is_empty();
    // Somebody the old service has never met waits until a person has looked.
    let paused = p.clock == ClockState::Paused || !known;
    let why = if known { p.pause_reason.clone() } else { Some("joined while Chausar was at work".into()) };
    let homes = p.employers.domains.iter().map(|d| d.domain.as_str()).collect::<Vec<_>>().join(", ");
    let (name, phone) = (q(&p.name), or(p.phone.as_deref()));
    let mut case = String::new();
    if !known {
        case += &format!(
            "INSERT INTO members(ref,name,phone,email,owner,stage,stage_at,created_at) SELECT {who},{name},{phone},{},coalesce((SELECT owner FROM members ORDER BY created_at LIMIT 1),''),'{stage}',{},{} WHERE NOT EXISTS(SELECT 1 FROM members WHERE ref={who} OR phone={phone});\n",
            or(p.email.as_deref()),
            at(p.stage_at),
            at(p.created_at)
        );
    }
    case += &format!(
        "INSERT INTO stage_events(ref,from_stage,to_stage,reason,actor,at) SELECT ref,stage,'{stage}','moved on while Chausar was at work','chausar',{} FROM members WHERE ref={who} AND stage<>'{stage}';\n",
        at(p.stage_at)
    );
    case += &format!(
        "UPDATE members SET stage='{stage}', stage_at={}, stage_deadline={}, nudges_this_stage={}, paused={}, pause_reason={}, opted_in_at=coalesce(opted_in_at,{}), opted_out_at={}, employer_domains={}, close_reason={}, updated_at={} WHERE ref={who};\n",
        at(p.stage_at),
        when(p.deadline_at),
        p.nudges,
        i32::from(paused),
        or(why.as_deref()),
        when(p.consent_at),
        when(p.opted_out_at),
        q(&homes),
        or(p.close_reason.as_deref()),
        at(now),
    );
    // One morning message a day, and today's may have come from here.
    let day = q(&format!("digest:{}:{}", p.reference, time::day(now, "Asia/Kolkata")));
    case += &format!(
        "INSERT OR IGNORE INTO meta(k,v) SELECT {day},{} WHERE NOT EXISTS(SELECT 1 FROM meta WHERE k={day});",
        at(now)
    );
    out.push(Piece {
        file: "case",
        what: format!("where {} is", p.reference),
        load: case,
        probe: format!("SELECT EXISTS(SELECT 1 FROM members WHERE ref={who} AND stage='{stage}' AND nudges_this_stage={} AND coalesce(paused,0)={} AND (opted_out_at IS NULL)={} AND coalesce(employer_domains,'')={})", p.nudges, i32::from(paused), i32::from(p.opted_out_at.is_none()), q(&homes)),
    });
    out.push(Piece {
        file: "outbox",
        what: format!("where {} works", p.reference),
        load: format!("INSERT INTO members(ref,display_name) SELECT {who},{name} WHERE NOT EXISTS(SELECT 1 FROM members WHERE ref={who});\nUPDATE members SET employer_domains={}, employer_none={}, paused={}, updated_at={} WHERE ref={who};", q(&homes), i32::from(p.employers.none), i32::from(paused), at(now)),
        probe: format!("SELECT EXISTS(SELECT 1 FROM members WHERE ref={who} AND coalesce(employer_domains,'')={} AND coalesce(employer_none,0)={} AND coalesce(paused,0)={})", q(&homes), i32::from(p.employers.none), i32::from(paused)),
    });
    if p.phone.is_some() {
        let state = if p.opted_out_at.is_some() {
            "opted_out"
        } else if p.consent_at.is_some() {
            "opted_in"
        } else {
            "invited"
        };
        out.push(Piece {
            file: "wa",
            what: format!("whether {} may be written to", p.reference),
            load: format!("INSERT INTO contacts(phone,member_ref,name,state,invited_at,opted_in_at,updated_at) SELECT {phone},{who},{name},'{state}',{},{},{} WHERE NOT EXISTS(SELECT 1 FROM contacts WHERE phone={phone});\nUPDATE contacts SET state='{state}', opted_out_at={}, updated_at={} WHERE phone={phone} AND state<>'{state}';", at(p.created_at), when(p.consent_at), at(now), when(p.opted_out_at), at(now)),
            probe: format!("SELECT EXISTS(SELECT 1 FROM contacts WHERE phone={phone} AND state='{state}')"),
        });
        // Invited from here, so not somebody to invite.
        out.push(Piece {
            file: "signups",
            what: format!("that {} was invited", p.reference),
            load: format!("UPDATE signups SET status='picked' WHERE phone_e164={phone} AND status IN ('new','waitlist');"),
            probe: format!("SELECT NOT EXISTS(SELECT 1 FROM signups WHERE phone_e164={phone} AND status IN ('new','waitlist'))"),
        });
    }
    roles(c, ws, id, &p.reference, now, out)
}

/// Whether anybody was written to about a role, from here or from there.
fn mailed(c: &Connection, opportunity: &str) -> Result<bool> {
    Ok(crate::db::count(c, "SELECT count(*) FROM careers_sends WHERE opportunity_id=?", [opportunity])? > 0)
}

/// What became of the roles they chose.
fn roles(c: &Connection, ws: &str, id: &str, reference: &str, now: Ms, out: &mut Vec<Piece>) -> Result<()> {
    let who = q(reference);
    for (o, state, company, title, url, rest, close) in all(
        c,
        "SELECT id, state, company, title, url, eligible_after, close_reason FROM careers_opportunities WHERE candidate_id=? ORDER BY created_at, id",
        [id],
        |r| {
            Ok((
                r.get::<_, String>(0)?,
                enum_col::<OpportunityState>(r, "state")?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, Option<Ms>>(5)?,
                r.get::<_, Option<String>>(6)?,
            ))
        },
    )? {
        let applied: Option<Ms> = all(
            c,
            "SELECT coalesce(submitted_at,reported_at,updated_at) FROM careers_applications WHERE opportunity_id=? AND (state IN ('submitting','uncertain','submitted','reported') OR submitted_at IS NOT NULL) ORDER BY 1 DESC LIMIT 1",
            [&o],
            |r| r.get(0),
        )?
        .pop();
        use OpportunityState as S;
        let (status, deal) = match state {
            S::Working if applied.is_some() => ("sent", "applied"),
            // One role may be several rows over there. A row nobody was written to yet would start
            // a second approach about the same role.
            S::Working if mailed(c, &o)? => ("sent", "contacted"),
            S::Working => continue,
            S::Replied => ("replied", "replied"),
            S::Interview => ("replied", "call"),
            S::Resting => ("resting", "resting"),
            S::Declined => ("declined", "lost"),
            S::Won => ("closed", "won"),
            S::Closed => ("closed", if close.is_some() { "lost" } else { "closed" }),
            S::Accepted => ("approved", "prospect"),
            S::Found | S::Eligible | S::Shown | S::Unsuitable => continue,
        };
        let keys = strings(
            c,
            "SELECT key FROM careers_import_rows WHERE workspace_id=? AND source='case.targets' AND entity_id=? ORDER BY key",
            [ws, &o],
        )?;
        let this = if keys.is_empty() {
            format!("ref={who} AND company={} AND role_title={}", q(&company), q(&title))
        } else {
            format!("id IN ({})", keys.iter().map(|k| q(k)).collect::<Vec<_>>().join(","))
        };
        let under_way = state == S::Working && applied.is_none();
        if under_way && keys.is_empty() {
            // The emails themselves brought their row along.
            continue;
        }
        // These only ever move a row on, never back from where the emails put it.
        let only = match state {
            S::Accepted => " AND status='proposed'",
            S::Working if under_way => " AND status IN ('proposed','approved','drafted')",
            _ => "",
        };
        let mut load = String::new();
        if keys.is_empty() {
            load += &format!(
                "INSERT INTO targets(ref,company,role_title,role_url,status,deal_stage,seq_step,created_at) SELECT {who},{},{},{},'{status}','{deal}',0,{} WHERE NOT EXISTS(SELECT 1 FROM targets WHERE {this});\n",
                q(&company),
                q(&title),
                or(url.as_deref()),
                at(applied.unwrap_or(now))
            );
        }
        load += &format!(
            "UPDATE targets SET status='{status}', deal_stage='{deal}', rest_until={} WHERE {this}{only};",
            when(rest.filter(|_| state == S::Resting))
        );
        let probe = if state == S::Accepted {
            format!("SELECT NOT EXISTS(SELECT 1 FROM targets WHERE {this} AND status='proposed')")
        } else if under_way {
            format!("SELECT NOT EXISTS(SELECT 1 FROM targets WHERE {this}{only})")
        } else {
            format!(
                "SELECT EXISTS(SELECT 1 FROM targets WHERE {this}) AND NOT EXISTS(SELECT 1 FROM targets WHERE {this} AND (status<>'{status}' OR coalesce(deal_stage,'')<>'{deal}'))"
            )
        };
        out.push(Piece { file: "case", what: format!("what became of a role for {reference}"), load, probe });
    }
    Ok(())
}

/// Somebody erased here still has their details over there. Until they are erased there as well,
/// nothing may be sent to them.
fn erased(c: &Connection, ws: &str, now: Ms, out: &mut Vec<Piece>) -> Result<()> {
    for key in strings(
        c,
        "SELECT i.key FROM careers_import_rows i JOIN careers_candidates c ON c.id=i.entity_id WHERE i.workspace_id=? AND i.source='case.members' AND c.name='Erased' ORDER BY i.key",
        params![ws],
    )? {
        let (who, t) = (q(&key), at(now));
        out.push(Piece {
            file: "case",
            what: format!("that {key} asked to be erased"),
            load: format!("UPDATE members SET stage='closed', stage_deadline=NULL, paused=1, pause_reason='asked to be erased, erase here too', opted_out_at=coalesce(opted_out_at,{t}), updated_at={t} WHERE ref={who};"),
            probe: format!("SELECT NOT EXISTS(SELECT 1 FROM members WHERE ref={who} AND (stage<>'closed' OR paused<>1 OR opted_out_at IS NULL))"),
        });
        out.push(Piece {
            file: "wa",
            what: format!("that {key} is not written to"),
            load: format!("UPDATE contacts SET state='opted_out', opted_out_at=coalesce(opted_out_at,{t}), updated_at={t} WHERE member_ref={who};"),
            probe: format!("SELECT NOT EXISTS(SELECT 1 FROM contacts WHERE member_ref={who} AND state<>'opted_out')"),
        });
    }
    Ok(())
}
