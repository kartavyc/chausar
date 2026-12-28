//! Only the owner can mint or redeem a review. What the owner saw must match
//! again, including the exact voice, spoken disclosure, price and consent row.
use super::calls::{self, PhoneCall, PhoneParties};
use super::{Api, PhoneLine, changed, load, lock, media, number, owner, twilio};
use super::{conversation, receipt_recovery};
use crate::{content_hash, inbox};
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{
    Code, Ctx, DAY, Dispatch, Error, Facts, MINUTE, Money, Ms, Result, Tx, address, hold, new_id,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub(super) const OUTGOING_REVIEW_TTL: Ms = 5 * MINUTE;

#[derive(Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum PhoneLanguage {
    English,
    Hindi,
}

impl PhoneLanguage {
    pub(super) fn say(&self, words: &str) -> String {
        let (language, voice) = match self {
            Self::English => ("en-US", "Polly.Joanna"),
            Self::Hindi => ("hi-IN", "Polly.Aditi"),
        };
        let text = words.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        format!(r#"<Say language="{language}" voice="{voice}">{text}</Say>"#)
    }

    pub(super) fn valid_words(words: &str, max: usize) -> bool {
        !words.trim().is_empty()
            && words.chars().count() <= max
            && !words.chars().any(|ch| {
                ch.is_control()
                    || matches!(ch,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'|'\u{fffe}'|'\u{ffff}')
            })
    }
}

fn off(v: &bool) -> bool {
    !*v
}

#[derive(Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct PhoneMessage {
    pub(super) line_id: String,
    pub(super) peer: String,
    pub(super) language: PhoneLanguage,
    message: String,
    /// Present only to speak on this live incoming call. Never dial a callback.
    incoming_sid: Option<String>,
    #[serde(default, skip_serializing_if = "off")]
    listen: bool,
}

#[derive(Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct PhoneReview {
    pub(super) request: PhoneMessage,
    account: String,
    from: String,
    to: String,
    spoken: String,
    rate: String,
    estimate: Money,
    pub(super) consent_id: String,
    pub(super) review_id: String,
    expires_at: Ms,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) callback_origin: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    conversation_prompts: Option<conversation::Prompts>,
}

fn no_contact() -> Error {
    Error::new(Code::Denied, "This number is on the do-not-contact list.")
}

fn stale() -> Error {
    Error::conflict("This call needs a fresh review. Check the number, words and price again.")
}

fn local_checks(db: &Connection, ws: &str, m: &PhoneMessage, now: Ms) -> Result<()> {
    if hold::is_held(db, ws)? {
        return Err(Error::new(Code::NotAllowedNow, "Wake this workspace before using phone calls."));
    }
    let key = address::key_in(&m.peer, None)?;
    let settings = inbox::settings(db, ws)?;
    if m.incoming_sid.is_none()
        && let Some((from, to)) = settings.quiet_from.zip(settings.quiet_to)
        && (inbox::rules::Quiet { from, to }).contains(&inbox::timezone(db, ws), now)
    {
        return Err(Error::new(Code::NotAllowedNow, "Quiet hours are on. Review the call later."));
    }
    let code = address::calling_code_of(db, ws)?;
    let mut stmt = db.prepare(
        "SELECT i.address, i.channel FROM inbox_identities i
         JOIN inbox_people p ON i.person_id=p.id
         WHERE p.workspace_id=?1 AND i.workspace_id=?1
           AND (p.opted_out_at IS NOT NULL OR p.forgotten_at IS NOT NULL)",
    )?;
    let rows = stmt.query_map([ws], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    for row in rows {
        let (raw, channel) = row?;
        if address::Address::parse_in(&raw, Some(&channel), code).is_ok_and(|a| a.key() == key) {
            return Err(no_contact());
        }
    }
    Ok(())
}

struct Consent {
    id: String,
    valid_until: Option<Ms>,
}

async fn consent(c: &Ctx, m: &PhoneMessage) -> Result<Consent> {
    let ws = owner(c)?;
    c.read(|db| local_checks(db, ws, m, c.k.now()))?;
    let barred = c.call("suppression.check", json!({"addresses":[m.peer],"channel":"call"})).await?;
    if barred[0]["suppressed"] != false {
        return Err(no_contact());
    }
    let answer =
        c.call("consent.check", json!({"address":m.peer,"channel":"call","purpose":"service"})).await?;
    let row = &answer["record"];
    if answer["allowed"] != true
        || row["address"] != m.peer
        || row["channel"] != "call"
        || row["evidence"]["given_by"] != "person"
        || row["evidence"]["at"].as_i64().is_none_or(|at| at > c.k.now())
    {
        return Err(Error::new(
            Code::Denied,
            "Record their own agreement to a service call at this number first.",
        ));
    }
    Ok(Consent {
        id: row["id"].as_str().ok_or_else(stale)?.into(),
        valid_until: serde_json::from_value(row["valid_until"].clone())?,
    })
}

// Keep the existing outreach rules. Both operation results must describe the
// same committed database state, and that state must still hold at the action.
pub(super) async fn with_consent<T>(
    c: &Ctx,
    m: &PhoneMessage,
    mut action: impl FnOnce(&Tx, &str) -> Result<T>,
) -> Result<T> {
    let ws = owner(c)?;
    let observer = c.k.db().observe_commits()?;
    for _ in 0..5 {
        let version = observer.version()?;
        let proof = consent(c, m).await;
        match c.write(|tx| {
            if observer.version()? != version {
                return Ok(Err(action));
            }
            let proof = proof?;
            local_checks(tx, ws, m, c.k.now())?;
            if c.cancel.is_cancelled()
                || c.k.stopping().is_cancelled()
                || proof.valid_until.is_some_and(|until| c.k.now() >= until)
            {
                return Err(stale());
            }
            Ok(Ok(action(tx, &proof.id)?))
        })? {
            Ok(result) => return Ok(result),
            Err(retry) => action = retry,
        }
        tokio::task::yield_now().await;
    }
    Err(stale())
}

pub(super) async fn dispatch(
    c: &Ctx,
    m: &PhoneMessage,
    request: reqwest::Request,
    line: &PhoneLine,
    parties: &PhoneParties,
    mut send: impl FnMut(&Tx, &str, &mut twilio::Submission) -> Result<()>,
) -> Dispatch {
    calls::submit(c, twilio::Submission::connect(request), line, parties, Some(m), |tx, id, post| {
        send(tx, id.ok_or_else(stale)?, post)
    })
    .await
}

fn available(c: &Ctx, consent_id: &str, m: &PhoneMessage) -> Result<()> {
    let ws = owner(c)?;
    if calls::unresolved(c)? {
        return Err(calls::uncertain());
    }
    c.read(|db| {
        let used: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM receipts WHERE workspace_id=? AND tool='phone.speak'
              AND ((key IN (?,?) AND (state='confirmed' OR (? AND state='not_done')
                                OR (state='uncertain' AND json_type(response,'$.abandoned_at')='integer')))
                OR (state='confirmed' AND json_extract(request,'$.incoming_sid')=?)))",
            params![
                ws,
                format!("phone.speak:{consent_id}"),
                format!("verified:phone.speak:{consent_id}"),
                m.incoming_sid.is_none(),
                m.incoming_sid
            ],
            |r| r.get(0),
        )?;
        if used {
            return Err(Error::conflict("That permission or incoming call has already been used."));
        }
        // A retry or an owner's settlement can confirm an older receipt today.
        let count: i64 = db.query_row(
            "SELECT count(*) FROM receipts WHERE workspace_id=? AND tool='phone.speak'
              AND (state='confirmed' OR (state='uncertain' AND json_type(response,'$.abandoned_at')='integer'))
              AND updated_at>?",
            params![ws, c.k.now() - DAY],
            |r| r.get(0),
        )?;
        if count >= 10 {
            return Err(Error::new(
                Code::RateLimited,
                "This workspace has reached ten spoken messages in 24 hours.",
            ));
        }
        Ok(())
    })
}

async fn quote(
    c: &Ctx,
    l: &PhoneLine,
    api: &Api,
    m: PhoneMessage,
    review_id: String,
    expires_at: Ms,
) -> Result<PhoneReview> {
    let incoming = m.incoming_sid.is_some();
    let callback_origin = (!incoming).then(|| receipt_recovery::origin(c)).flatten();
    if m.listen {
        if incoming {
            return Err(Error::invalid("Caller replies are available for approved outgoing calls."));
        }
        if callback_origin.is_none() {
            return Err(conversation::no_callback());
        }
    }
    if !number(&m.peer) || m.peer == l.number || !PhoneLanguage::valid_words(&m.message, 300) {
        return Err(Error::invalid(
            "Enter one different full number starting with + and a single line of up to 300 characters.",
        ));
    }
    let consent_id = consent(c, &m).await?.id;
    available(c, &consent_id, &m)?;
    if api.verify(&l.number, l.incoming).await? != l.number_sid {
        return Err(changed());
    }
    let (rate, estimate) = api.price(l, &m.peer, incoming).await?;
    let (from, to) = if let Some(id) = &m.incoming_sid {
        let p = PhoneParties {
            line_id: l.id.clone(),
            sid: id.clone(),
            from: m.peer.clone(),
            to: l.number.clone(),
        };
        let call = calls::checked(c, l, api, &p).await?;
        if !call.incoming || call.status != "in-progress" {
            return Err(changed());
        }
        (p.from, p.to)
    } else {
        (l.number.clone(), m.peer.clone())
    };
    let spoken = match m.language {
        PhoneLanguage::English => format!("This is an automated service message. {}", m.message),
        PhoneLanguage::Hindi => format!("यह एक स्वचालित सेवा संदेश है। {}", m.message),
    };
    let conversation_prompts = m.listen.then(|| conversation::prompts(&m.language));
    Ok(PhoneReview {
        request: m,
        account: l.account.clone(),
        from,
        to,
        spoken,
        rate,
        estimate,
        consent_id,
        review_id,
        expires_at,
        callback_origin,
        conversation_prompts,
    })
}

pub(super) async fn review(c: Ctx, m: PhoneMessage) -> Result<PhoneReview> {
    if m.listen {
        conversation::access(&c)?;
    }
    let _guard = lock(&c).await?;
    let (l, api) = load(&c, &m.line_id)?;
    let q = quote(&c, &l, &api, m, new_id("phr"), c.k.now() + OUTGOING_REVIEW_TTL).await?;
    let ws = owner(&c)?;
    c.write(|tx| {
        if tx.execute(
            "UPDATE phone_lines SET review_hash=? WHERE workspace_id=? AND id=?",
            params![review_hash(&q), ws, l.id],
        )? != 1
        {
            return Err(changed());
        }
        Ok(q)
    })
}

fn listen_prefix(review: &str) -> String {
    format!("listen:{review}:")
}

fn review_hash(q: &PhoneReview) -> String {
    let hash = content_hash(&json!(q));
    if q.request.listen { format!("{}{hash}", listen_prefix(&q.review_id)) } else { hash }
}

pub(super) fn revoke(tx: &Tx, ws: &str, line: &str, review: &str) -> Result<()> {
    let prefix = listen_prefix(review);
    tx.execute(
        "UPDATE phone_lines SET review_hash=NULL WHERE workspace_id=?1 AND id=?2
         AND substr(review_hash,1,length(?3))=?3",
        params![ws, line, prefix],
    )?;
    Ok(())
}

pub(super) fn facts(v: &Value) -> Facts {
    Facts {
        recipient: v["request"]["peer"].as_str().map(Into::into),
        connector: Some("twilio".into()),
        account: v["account"].as_str().map(Into::into),
        object_id: v["request"]["line_id"].as_str().map(Into::into),
        amount: serde_json::from_value(v["estimate"].clone()).ok(),
        quoted: true,
        content: Some(content_hash(v)),
        ..Default::default()
    }
}

pub(super) async fn speak(c: Ctx, q: PhoneReview) -> Result<PhoneCall> {
    if q.request.listen {
        conversation::access(&c)?;
    }
    let _guard = lock(&c).await?;
    let ws = owner(&c)?;
    let (l, api) = load(&c, &q.request.line_id)?;
    let revision = media::workspace_revision(&c, ws)?;
    let claim = q.request.listen.then(|| listen_prefix(&q.review_id));
    c.write(|tx| {
        if tx.now >= q.expires_at
            || tx.execute(
                "UPDATE phone_lines SET review_hash=? WHERE workspace_id=? AND id=? AND review_hash=?",
                params![claim, ws, l.id, review_hash(&q)],
            )? != 1
        {
            return Err(stale());
        }
        Ok(())
    })?;
    let m = &q.request;
    let mut dial = m.listen.then(|| conversation::Dial::new(&c, &q)).transpose()?;
    if quote(&c, &l, &api, m.clone(), q.review_id.clone(), q.expires_at).await? != q {
        return Err(stale());
    }
    let opening = m.language.say(&q.spoken);
    let xml = if let Some(prompts) = &q.conversation_prompts {
        conversation::opening(&c, &l, &q, &opening, prompts)?
    } else {
        format!("<Response>{opening}<Hangup/></Response>")
    };
    let mut form = vec![("Twiml", xml.as_str()), ("TimeLimit", "60")];
    let callback = q
        .callback_origin
        .as_deref()
        .map(|origin| receipt_recovery::callback(&c, &l, origin, &q.review_id))
        .transpose()?;
    if m.incoming_sid.is_none() {
        form.extend([
            ("From", l.number.as_str()),
            ("To", m.peer.as_str()),
            ("Timeout", "25"),
            ("Record", "false"),
        ]);
    }
    if let Some(url) = &callback {
        form.extend([
            ("StatusCallback", url.as_str()),
            ("StatusCallbackMethod", "POST"),
            ("StatusCallbackEvent", "initiated"),
            ("StatusCallbackEvent", "completed"),
        ]);
    }
    let req = api.post(m.incoming_sid.as_deref(), &form)?;
    let p = PhoneParties {
        line_id: l.id.clone(),
        sid: m.incoming_sid.clone().unwrap_or_default(),
        from: q.from.clone(),
        to: q.to.clone(),
    };
    let mut request = json!({"line_id":l.id,"from":q.from,"to":q.to,"incoming_sid":m.incoming_sid,
        "language":m.language,"content":content_hash(&json!(q.spoken)),"estimate":q.estimate});
    let prefix = if callback.is_some() {
        request["callback_review"] = json!(q.review_id);
        "verified:phone.speak"
    } else {
        "phone.speak"
    };
    let receipt = c
        .external(
            "phone.speak",
            &format!("{prefix}:{}", q.consent_id),
            "One automated service message by phone",
            request,
            || {
                dispatch(&c, m, req, &l, &p, |tx, id, post| {
                    if id != q.consent_id
                        || c.k.now() >= q.expires_at
                        || media::workspace_revision(&c, ws)? != revision
                        || super::line(&c)?.as_ref() != Some(&l)
                    {
                        return Err(stale());
                    }
                    if let Some(dial) = &dial {
                        let claimed: bool = tx.query_row(
                            "SELECT EXISTS(SELECT 1 FROM phone_lines
                                 WHERE workspace_id=? AND id=? AND review_hash=?)",
                            params![ws, l.id, claim],
                            |row| row.get(0),
                        )?;
                        if !claimed {
                            return Err(stale());
                        }
                        dial.send(&c, &l, &q, revision, post)
                    } else {
                        post.try_send()
                    }
                })
            },
        )
        .await;
    let result = receipt.and_then(|r| {
        serde_json::from_value::<PhoneCall>(r.response.ok_or_else(changed)?).map_err(|_| changed())
    });
    if let (Some(dial), Ok(call)) = (&mut dial, &result) {
        dial.accepted(&c, call);
    }
    result
}
