//! Who a candidate's approach or application may never reach: their own employer first of all.
//! Unknown blocks sending and nothing else.

use crate::db::{all, opt};
use crate::{access, evidence, flags, text};
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Ctx, Error, Op, Result, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Block {
    pub code: String,
    /// One line the candidate can read.
    pub message: String,
}
impl Block {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Block { code: code.into(), message: message.into() }
    }
    pub fn err(self) -> Error {
        Error::new(chausar_kernel::Code::NotAllowedNow, self.message).data(json!({ "block": self.code }))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Employers {
    /// False means nobody has answered yet, and nothing may be sent.
    pub known: bool,
    /// They said they have no current employer.
    pub none: bool,
    pub domains: Vec<EmployerDomain>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct EmployerDomain {
    pub domain: String,
    pub name: Option<String>,
}
pub fn employers(c: &Connection, candidate: &str) -> Result<Employers> {
    let domains = all(
        c,
        "SELECT domain, name FROM careers_employers WHERE candidate_id=? ORDER BY at",
        [candidate],
        |r| Ok(EmployerDomain { domain: r.get(0)?, name: r.get(1)? }),
    )?;
    let none = opt(c, "SELECT employer_none_at FROM careers_candidates WHERE id=?", [candidate], |r| {
        r.get::<_, Option<i64>>(0)
    })?
    .flatten()
    .is_some();
    Ok(Employers { known: none || !domains.is_empty(), none, domains })
}
/// Whether this domain or company is where they work now.
pub fn is_employer(
    c: &Connection,
    candidate: &str,
    domain: &str,
    company: Option<&str>,
) -> Result<Option<Block>> {
    let (d, k) = (text::domain(domain), company.map(text::company_key).unwrap_or_default());
    for e in employers(c, candidate)?.domains {
        let name = e.name.as_deref().map(text::company_key).unwrap_or_default();
        if (!d.is_empty() && text::within(&d, &e.domain)) || (!k.is_empty() && k == name) {
            return Ok(Some(Block::new(
                "current_employer",
                format!(
                    "This goes to {}, where you work now, so it was stopped.",
                    e.name.unwrap_or(e.domain)
                ),
            )));
        }
    }
    Ok(None)
}
/// Everything that stops something leaving for this candidate, apart from consent and the
/// workspace's do-not-contact list, which the outreach module checks on every send.
pub fn sending(
    c: &Connection,
    candidate: &str,
    domain: &str,
    company: Option<&str>,
) -> Result<Option<Block>> {
    if crate::stages::paused(c, candidate)? {
        return Ok(Some(Block::new("paused", "This candidate is paused.")));
    }
    if crate::stages::stage(c, candidate)? == crate::machines::Stage::Closed {
        return Ok(Some(Block::new("closed", "The service has ended for this candidate.")));
    }
    if !employers(c, candidate)?.known {
        return Ok(Some(Block::new(
            "employer_unknown",
            "We do not know where this candidate works now, so nothing can be sent yet.",
        )));
    }
    is_employer(c, candidate, domain, company)
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct EmployerSet {
    pub candidate_id: String,
    /// Web or email domains of where they work now, such as `acme.example`.
    #[serde(default)]
    pub domains: Vec<EmployerDomain>,
    /// They said they are not working anywhere now.
    #[serde(default)]
    pub none: bool,
    /// Where they said it.
    pub statement_id: Option<String>,
    pub quote: Option<String>,
}
pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::write("careers.employer_set", "Record where a candidate works now").describe("Nothing is sent for a candidate until this is known. Adding a domain never removes another. Saying they have no employer needs their own words."),
        |c: Ctx, i: EmployerSet| async move {
            access::check(&c, &i.candidate_id, "careers.employer_set")?;
            let ws = c.workspace()?.to_string();
            let owner = matches!(c.actor, chausar_kernel::Actor::Owner | chausar_kernel::Actor::Person { .. });
            if i.none == !i.domains.is_empty() {
                return Err(Error::invalid("Give the employer's domain, or say they have none."));
            }
            c.write(|tx| {
                match (&i.statement_id, &i.quote) {
                    (Some(s), Some(q)) => drop(evidence::own_words(tx, &i.candidate_id, s, q)?),
                    _ if i.none && !owner => return Err(Error::invalid("Show where the candidate said they are not working now.")),
                    _ => {}
                }
                for d in &i.domains {
                    let dom = text::domain(&d.domain);
                    if !dom.contains('.') {
                        return Err(Error::invalid(format!("\"{}\" is not a web address.", d.domain)));
                    }
                    if ["gmail.com", "outlook.com", "yahoo.com", "hotmail.com", "icloud.com", "proton.me"].contains(&dom.as_str()) {
                        return Err(Error::invalid("That is a personal email service, not an employer."));
                    }
                    tx.execute(
                        "INSERT INTO careers_employers VALUES(?,?,?,?,?,?) ON CONFLICT DO UPDATE SET name=coalesce(excluded.name,name)",
                        params![i.candidate_id, dom, ws, d.name, if i.statement_id.is_some() { "candidate" } else { "recorded" }, tx.now],
                    )?;
                }
                if i.none {
                    tx.execute("DELETE FROM careers_employers WHERE candidate_id=?", [&i.candidate_id])?;
                }
                tx.execute("UPDATE careers_candidates SET employer_none_at=? WHERE id=?", params![i.none.then_some(tx.now), i.candidate_id])?;
                flags::withdraw_questions(tx, &i.candidate_id, "employer", "answered")?;
                crate::filter::recheck(tx, &ws, &i.candidate_id)?;
                crate::approach::recheck_employer(tx, &ws, &i.candidate_id)?;
                crate::db::changed(tx, &ws, "careers_candidates", &i.candidate_id, "employer")?;
                employers(tx, &i.candidate_id)
            })
        },
    );
}
/// One question, asked the first time sending is stopped by not knowing.
pub fn ask_employer(tx: &chausar_kernel::Tx, ws: &str, candidate: &str) -> Result<()> {
    flags::ask(
        tx,
        ws,
        candidate,
        ("employer", "employer"),
        "Where do you work now? We keep your search away from them. If you are not working anywhere, just say so.",
        &["I am not working now"],
        json!({}),
    )
}
