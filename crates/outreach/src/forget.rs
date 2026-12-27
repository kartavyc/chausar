//! Taking one person out of outreach. Sequences to them or about them go, with what came back.
//! That they agreed or refused stays, without saying who or in which words, and so do the numbers
//! of messages sent. The kernel keeps a mark of each address that cannot be read back, and
//! `suppression::barred` looks at it before every message.

use crate::sequence::store::{self, ApprovalMode, Seq};
use crate::sequence::{self, Ended, StepState, edit};
use crate::{address, rules, settings, unplaced};
use chausar_kernel::forget::{Copy, GONE, Known, Who, scrub_table_with};
use chausar_kernel::rusqlite::{self, Connection, params};
use chausar_kernel::{Forget, Kept, NewEvent, Result, Tx};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

const NAMED: &str = "It named someone who asked to be forgotten. Change the message before it goes.";

type Rows<T> = rusqlite::Result<Vec<T>>;

/// The person, ready to be looked for in SQL.
struct Them<'a> {
    ws: &'a str,
    /// Their records and their addresses as compared, both as JSON lists.
    ids: String,
    keys: String,
}
impl<'a> Them<'a> {
    fn of(f: &'a Forget) -> Result<Them<'a>> {
        Ok(Them {
            ws: &f.workspace_id,
            ids: serde_json::to_string(&f.ids())?,
            keys: serde_json::to_string(&f.keys())?,
        })
    }
    /// Sequences to them, about them, or resting on something of theirs. `true`: it went to them.
    fn sequences(&self, c: &Connection) -> Result<Vec<(Seq, bool)>> {
        let mut q = c.prepare(
            "SELECT id, match_key IN (SELECT value FROM json_each(?3)) AS theirs FROM outreach_sequences
             WHERE workspace_id=?1 AND (theirs OR about_id IN (SELECT value FROM json_each(?2)) OR json_extract(basis,'$.id') IN (SELECT value FROM json_each(?2)))
             ORDER BY created_at, id",
        )?;
        let found = q
            .query_map(params![self.ws, self.ids, self.keys], |r| Ok((r.get::<_, String>(0)?, r.get(1)?)))?
            .collect::<Rows<_>>()?;
        found.into_iter().map(|(id, theirs)| Ok((store::get(c, &id)?, theirs))).collect()
    }
    /// What they wrote to us, and what came back to those sequences. By inbox message id.
    fn replies(&self, c: &Connection, sequences: &str) -> Result<Vec<String>> {
        let mut q = c.prepare(
            "SELECT id FROM outreach_replies WHERE workspace_id=?1 AND (id IN (SELECT value FROM json_each(?2))
               OR match_key IN (SELECT value FROM json_each(?3)) OR sequence_id IN (SELECT value FROM json_each(?4)))",
        )?;
        Ok(q.query_map(params![self.ws, self.ids, self.keys, sequences], |r| r.get(0))?
            .collect::<Rows<_>>()?)
    }
}
fn list<'a>(ids: impl Iterator<Item = &'a String>) -> Result<String> {
    Ok(serde_json::to_string(&ids.collect::<Vec<_>>())?)
}

/// What else here belongs to the same person, through what the records themselves say.
pub fn also_known(c: &Connection, f: &Forget) -> Result<Known> {
    let t = Them::of(f)?;
    let mut k = Known::default();
    let copy = |type_: &str, key: String| Copy { type_: type_.into(), key };
    let sequences = t.sequences(c)?;
    for (s, theirs) in &sequences {
        k.copies.push(copy("sequence", s.id.clone()));
        if *theirs {
            k.names.extend(s.name.clone());
        }
    }
    // Agents that read a reply remember it by the message.
    k.record_ids = t.replies(c, &list(sequences.iter().map(|(s, _)| &s.id))?)?;
    let mut q = c.prepare(
        "SELECT id FROM consent_records WHERE workspace_id=?1 AND (match_key IN (SELECT value FROM json_each(?3)) OR about_id IN (SELECT value FROM json_each(?2)))",
    )?;
    for id in q.query_map(params![t.ws, t.ids, t.keys], |r| r.get(0))? {
        k.copies.push(copy("consent", id?));
    }
    // A number saved without its country. A message to it goes to the full number of the owner's
    // country (their own setting, else the workspace's), so that is theirs too. Where no country can
    // be known, any full number that ends in the same digits is held: see `unplaced`.
    let code = settings::code(c, t.ws)?;
    let known = f.keys();
    for raw in f.addresses.iter().filter(|a| address::key(a).is_err()) {
        match &code {
            Some(code) => {
                let digits: String = raw.chars().filter(char::is_ascii_digit).collect();
                let full = address::key_in(raw, Some(code)).ok();
                k.addresses.extend(full.filter(|_| !known.iter().any(|x| x.ends_with(&digits))));
            }
            None => k.addresses.extend(unplaced::key_of(raw)),
        }
    }
    // A chat account they agreed or refused from, which no customer record holds. An email address
    // or a phone number said for them may be a parent's or a colleague's, with a record of its own.
    let mut q = c.prepare(
        "SELECT DISTINCT match_key FROM consent_records WHERE workspace_id=?1 AND about_id IN (SELECT value FROM json_each(?2)) AND match_key LIKE '%:%'
         EXCEPT SELECT match_key FROM consent_records WHERE workspace_id=?1 AND about_id NOT IN (SELECT value FROM json_each(?2)) AND match_key IS NOT NULL",
    )?;
    for key in q.query_map(params![t.ws, t.ids], |r| r.get::<_, String>(0))? {
        let key = key?;
        if key.split_once(':').is_some_and(|(channel, _)| !channel.contains('@')) {
            k.addresses.push(key);
        }
    }
    Ok(k)
}

pub fn forget(tx: &Tx, f: &Forget) -> Result<Vec<Kept>> {
    let t = Them::of(f)?;
    let who = Who::new(f)?;
    let mut kept = vec![];
    let strangers = sequences_and_replies(tx, &t)?;
    if strangers > 0 {
        kept.push(Kept {
            what: format!("{} you wrote to about them may still be contacted", addresses(strangers)),
            why: "Nothing on their record says it is theirs. If it is, forget that address as well.".into(),
        });
    }
    let sent = tx.execute(
        "UPDATE outreach_sends SET key='forgotten:'||id, match_key='', domain=NULL, step_id=NULL WHERE workspace_id=?1 AND match_key IN (SELECT value FROM json_each(?2))",
        params![t.ws, t.keys],
    )?;
    if sent > 0 {
        kept.push(Kept {
            what: "How many messages you sent, and when".into(),
            why: "Your sending limits go by these numbers. Nothing in them says who the messages were for."
                .into(),
        });
    }
    kept.extend(consents(tx, &t, &who)?);
    if f.keys().iter().any(|k| unplaced::is_tail(k)) {
        tx.execute(
            "INSERT OR IGNORE INTO outreach_unplaced(workspace_id, at) VALUES(?,?)",
            params![t.ws, tx.now],
        )?;
    }
    // The mark that takes the place of these entries is made by the kernel, for every address.
    tx.execute(
        "DELETE FROM outreach_suppressions WHERE workspace_id=?1 AND kind='address' AND match_key IN (SELECT value FROM json_each(?2))",
        params![t.ws, t.keys],
    )?;
    let ws = Some(t.ws);
    scrub_table_with(tx, "outreach_suppressions", "id", &["reason", "source", "removed_note"], ws, &who)?;
    tx.execute(
        "DELETE FROM outreach_exclusions WHERE workspace_id=?1 AND about_id IN (SELECT value FROM json_each(?2))",
        params![t.ws, t.ids],
    )?;
    tx.execute(
        "DELETE FROM outreach_firsts WHERE workspace_id=?1 AND (match_key IN (SELECT value FROM json_each(?3)) OR EXISTS(SELECT 1 FROM json_each(?2) i WHERE substr(first_key,-length(i.value)-1)=':'||i.value))",
        params![t.ws, t.ids, t.keys],
    )?;
    scrub_table_with(tx, "outreach_breakers", "id", &["reason"], ws, &who)?;
    scrub_table_with(tx, "outreach_replies", "id", &["subject", "data", "why", "reading"], ws, &who)?;
    mentions(tx, t.ws, &who)?;
    wording(tx, t.ws, &who, f)?;
    tx.emit(NewEvent::new(t.ws, "outreach", "cleared", t.ws, json!({})))?;
    Ok(kept)
}
fn addresses(n: usize) -> String {
    if n == 1 { "Another address".into() } else { format!("{n} other addresses") }
}

/// Returns how many addresses were written to about them that nothing says are theirs.
fn sequences_and_replies(tx: &Tx, t: &Them) -> Result<usize> {
    let all = t.sequences(tx)?;
    let gone = list(all.iter().map(|(s, _)| &s.id))?;
    let replies = t.replies(tx, &gone)?;
    // Whatever was announced about these may hold what they wrote, in an agent's words.
    let mut q =
        tx.prepare("SELECT id FROM outreach_steps WHERE sequence_id IN (SELECT value FROM json_each(?))")?;
    let steps: Vec<String> = q.query_map([&gone], |r| r.get(0))?.collect::<Rows<_>>()?;
    let past = list(all.iter().map(|(s, _)| &s.id).chain(&steps).chain(&replies))?;
    tx.execute(
        "UPDATE events SET data='{\"forgotten\":true}' WHERE workspace_id=?1 AND entity_id IN (SELECT value FROM json_each(?2))",
        params![t.ws, past],
    )?;
    tx.execute(
        "UPDATE transitions SET reason=NULL WHERE reason IS NOT NULL AND entity_id IN (SELECT value FROM json_each(?))",
        [&past],
    )?;
    // Replies to several sequences at once wait for an answer that may no longer make sense.
    let waiting = {
        let mut q = tx.prepare(
            "SELECT id, candidates FROM outreach_replies WHERE workspace_id=? AND state='unclear'",
        )?;
        q.query_map([t.ws], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?.collect::<Rows<_>>()?
    };
    let ended: BTreeSet<&str> = all.iter().map(|(s, _)| s.id.as_str()).collect();
    let mut look_again = BTreeSet::new();
    let mut replies: BTreeSet<String> = replies.into_iter().collect();
    for (id, raw) in waiting {
        let before: Vec<String> = serde_json::from_str(&raw)?;
        let left: Vec<&String> = before.iter().filter(|s| !ended.contains(s.as_str())).collect();
        if replies.contains(&id) || left.is_empty() {
            look_again.extend(left.into_iter().cloned());
            replies.insert(id);
        } else if left.len() < before.len() {
            tx.execute(
                "UPDATE outreach_replies SET candidates=? WHERE id=?",
                params![serde_json::to_string(&left)?, id],
            )?;
        }
    }
    tx.execute(
        "DELETE FROM outreach_replies WHERE id IN (SELECT value FROM json_each(?))",
        [list(replies.iter())?],
    )?;
    for (s, _) in &all {
        // Whoever waits for this sequence hears that it is over, before it is gone.
        sequence::end(tx, &s.id, Ended::Rule, "The person it was about asked to be forgotten.")?;
        tx.execute("DELETE FROM outreach_steps WHERE sequence_id=?", [&s.id])?;
        tx.execute("DELETE FROM outreach_sequences WHERE id=?", [&s.id])?;
    }
    for id in look_again {
        sequence::refresh(tx, &id, None)?;
    }
    let strangers: BTreeSet<&str> =
        all.iter().filter(|(_, theirs)| !theirs).map(|(s, _)| s.match_key.as_str()).collect();
    Ok(strangers.len())
}

fn consents(tx: &Tx, t: &Them, who: &Who) -> Result<Vec<Kept>> {
    let mut kept = vec![];
    let theirs = tx.execute(
        "UPDATE consent_records SET address=NULL, exact_key=NULL, match_key=NULL, about_type=NULL, about_id=NULL, text=?4, source=?4
         WHERE workspace_id=?1 AND (match_key IN (SELECT value FROM json_each(?3)) OR (match_key IS NULL AND about_id IN (SELECT value FROM json_each(?2))))",
        params![t.ws, t.ids, t.keys, GONE],
    )?;
    if theirs > 0 {
        kept.push(Kept {
            what: "That they agreed or refused, for what and when".into(),
            why: "It shows that you asked and kept to the answer. Their address and their words are gone from it.".into(),
        });
    }
    // Said from an address that is not on their record. Whoever it belongs to keeps their no.
    let for_them = tx.execute(
        "UPDATE consent_records SET about_type=NULL, about_id=NULL WHERE workspace_id=?1 AND about_id IN (SELECT value FROM json_each(?2))",
        params![t.ws, t.ids],
    )?;
    if for_them > 0 {
        kept.push(Kept {
            what: "What was agreed or refused for them from an address that is not on their record".into(),
            why: "It may be a parent's or a colleague's. If it is their own, forget that address as well."
                .into(),
        });
    }
    scrub_table_with(tx, "consent_records", "id", &["text", "source"], Some(t.ws), who)?;
    Ok(kept)
}

/// Messages to other people that speak of them. What has not left yet needs new words and a new yes.
fn mentions(tx: &Tx, ws: &str, who: &Who) -> Result<()> {
    let mut changed: BTreeMap<String, BTreeSet<Option<String>>> = BTreeMap::new();
    let steps: Vec<(String, String, Option<String>, String)> = {
        let mut q =
            tx.prepare("SELECT id, sequence_id, subject, text FROM outreach_steps WHERE workspace_id=?")?;
        let mut rows = q.query([ws])?;
        let mut out = vec![];
        while let Some(r) = rows.next()? {
            let (subject, text): (Option<String>, String) = (r.get(2)?, r.get(3)?);
            let new = (subject.as_deref().and_then(|x| who.text(x)), who.text(&text));
            if new != (None, None) {
                out.push((r.get(0)?, r.get(1)?, new.0.or(subject), new.1.unwrap_or(text)));
            }
        }
        out
    };
    for (id, seq, subject, text) in steps {
        tx.execute("UPDATE outreach_steps SET subject=?, text=? WHERE id=?", params![subject, text, id])?;
        changed.entry(seq).or_default().insert(Some(id));
    }
    let names: Vec<(String, String)> = {
        let mut q =
            tx.prepare("SELECT id, name FROM outreach_sequences WHERE workspace_id=? AND name IS NOT NULL")?;
        q.query_map([ws], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Rows<_>>()?
    };
    for (id, _) in names.iter().filter(|(_, n)| who.is_in(n)) {
        tx.execute("UPDATE outreach_sequences SET name=NULL WHERE id=?", [id])?;
        changed.entry(id.clone()).or_default().insert(None);
    }
    for (id, parts) in changed {
        let s = store::get(tx, &id)?;
        let whole = s.approval == ApprovalMode::Sequence || parts.contains(&None);
        for st in store::steps(tx, &id)?
            .iter()
            .filter(|st| matches!(st.state, StepState::Draft | StepState::Approved))
        {
            let reworded = parts.contains(&Some(st.id.clone()));
            if reworded || whole {
                edit::void(tx, &s, Some(&st.id), "it named someone who asked to be forgotten")?;
            }
            if reworded {
                tx.execute("UPDATE outreach_steps SET problem=? WHERE id=?", params![NAMED, st.id])?;
            }
        }
        sequence::refresh(tx, &id, None)?;
    }
    let of_sequence = ["sender", "reason", "evidence", "intents", "origin"];
    scrub_table_with(tx, "outreach_sequences", "id", &of_sequence, Some(ws), who)?;
    scrub_table_with(tx, "outreach_steps", "id", &["problem"], Some(ws), who)?;
    Ok(())
}

/// The owner's own rules, purposes and addresses.
fn wording(tx: &Tx, ws: &str, who: &Who, f: &Forget) -> Result<()> {
    for mut r in rules::list(tx, ws)? {
        let Some(id) = r.id.take() else { continue };
        let before = serde_json::to_value(&r)?;
        // Cleared inside a pattern, the words left in their place would match almost anything.
        r.words.retain(|w| !who.is_in(w));
        r.pattern = r.pattern.filter(|p| !who.is_in(p));
        r.name = who.text(&r.name).unwrap_or(r.name);
        r.message = r.message.map(|m| who.text(&m).unwrap_or(m));
        if rules::Ready::new(r.clone()).is_err() {
            tx.execute("DELETE FROM outreach_rules WHERE id=?", [&id])?;
        } else if serde_json::to_value(&r)? != before {
            tx.execute(
                "UPDATE outreach_rules SET body=? WHERE id=?",
                params![serde_json::to_string(&r)?, id],
            )?;
        }
    }
    let own = settings::built_in();
    for mut p in settings::purposes(tx, ws)?.into_iter().filter(|p| !own.contains(p)) {
        if let Some(title) = who.text(&p.title) {
            p.title = title;
            tx.execute(
                "UPDATE outreach_purposes SET body=? WHERE workspace_id=? AND name=?",
                params![serde_json::to_string(&p)?, ws, p.name],
            )?;
        }
    }
    let mut s = settings::load(tx, ws)?;
    let n = s.own_addresses.len();
    let keys = f.keys();
    let code = settings::code(tx, ws)?;
    s.own_addresses.retain(|a| address::key_in(a, code.as_deref()).map_or(true, |k| !keys.contains(&k)));
    if s.own_addresses.len() < n {
        tx.execute(
            "UPDATE outreach_settings SET body=? WHERE workspace_id=?",
            params![serde_json::to_string(&s)?, ws],
        )?;
    }
    Ok(())
}
