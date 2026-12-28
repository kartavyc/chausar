//! A fee reply can create one new buyer for the Switchkar desk, after the owner reads both letters.

mod evidence;
mod release;

pub(super) use release::withheld;

use crate::{engine, final_notice, live, load, report::Report, runtime, store};
use chausar_business::{
    money::calc::Line,
    objects::{self, Fields, Managed, NewObject, Source},
    ops_objects::JOB_SEARCH_FEE_REVIEW_SOURCE,
    types::{self, Cardinality, FieldKind, TypeDef},
    writers,
};
use chausar_connect::inbox::direct_email::SenderAuthentication;
use chausar_kernel::address::Address;
use chausar_kernel::shown::Shown;
use chausar_kernel::{Actor, Code, Ctx, Effect, Error, Facts, Money, Op, RecordStage, Result, Role, Setup};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub(crate) const QUOTE: &str = "playbooks.job_search_fee_quote";
pub(crate) const MESSAGE: &str = "fee-note";
pub(crate) const TOOL: &str = "playbooks.job_search_fee_bind";
pub(crate) const PLAYBOOK: &str = "job-search-service";

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "JobSearchFeeQuoteInput")]
struct QuoteInput {
    installation: String,
    record: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "JobSearchFeeBind")]
struct Bind {
    installation: String,
    record: String,
    version: u32,
    statement: String,
    thread: String,
    message: String,
    address: String,
    region: String,
}

#[derive(Serialize, JsonSchema)]
#[schemars(rename = "JobSearchFeeQuote")]
struct Quote {
    version: String,
    sentence: String,
    subject: Option<String>,
    body: String,
}

#[derive(Serialize, JsonSchema)]
#[schemars(rename = "JobSearchFeeBound")]
struct Bound {
    record: String,
    customer: String,
}

struct Offer {
    quote: Quote,
    client: objects::Object,
    candidate: String,
    name: String,
    email: String,
    connection: String,
    amount: Money,
    charge: String,
    boundary: Option<i64>,
}

fn digest(v: Value) -> String {
    hex::encode(Sha256::digest(v.to_string().as_bytes()))
}

fn unavailable() -> Error {
    Error::new(Code::NotAllowedNow, "This candidate needs a direct reply to their current fee letter.")
        .recovery("Check the candidate file, the agreed price and the original reply before trying again.")
}

fn changed() -> Error {
    Error::conflict("The candidate file, fee, buyer details or reply changed before the fee was recorded.")
        .recovery("Check the candidate file, the agreed price and the original reply before trying again.")
}

fn address(raw: &str) -> Option<Address> {
    Address::parse(raw, Some("email")).ok()
}

fn check_actor(c: &Ctx) -> Result<()> {
    if matches!(c.actor, Actor::Workflow { .. } | Actor::Owner | Actor::Person { role: Role::Owner, .. }) {
        Ok(())
    } else {
        Err(Error::new(Code::Denied, "Use the job search workflow to review a candidate's fee reply."))
    }
}

fn offer(db: &Connection, ws: &str, installation: &str, record: &str) -> Result<Offer> {
    let inst = store::get(db, ws, installation)?;
    if inst.kind != "playbook" || inst.ref_id != PLAYBOOK || inst.state != "active" {
        return Err(unavailable());
    }
    let pb = load::load(&inst.files, &mut Report::default()).ok_or_else(unavailable)?;
    let client = objects::load(db, ws, record)?;
    if client.type_ != "js_client"
        || client.state.as_deref() != Some("active")
        || client.archived
        || client.merged_into.is_some()
        || client.fields.get("service_email_confirmed") != Some(&Value::Bool(true))
        || client.fields.get("fee_agreed_on").is_some_and(|v| !v.is_null())
        || client.fields.get("customer").is_some_and(|v| !v.is_null())
    {
        return Err(unavailable());
    }
    let field = |key| client.fields.get(key).and_then(Value::as_str).ok_or_else(unavailable);
    let candidate = field("candidate")?.to_string();
    let reference = field("ref")?;
    let (name, email, confirmation) = evidence::person(db, ws, record, &candidate, reference)?;
    if address(&email).is_none() || address(&email) != address(field("email")?) {
        return Err(unavailable());
    }
    let lifecycle = final_notice::lifecycle(db, ws, &candidate)?.map(|(sequence, _)| sequence);
    let boundary = lifecycle.max(evidence::last_clock_change(db, ws, &candidate)?);
    let (price_id, amount, sentence) = evidence::price(db, ws, &candidate)?;
    let params = runtime::live_answers(&pb, &inst.answers.into_iter().collect());
    let currency = pb.manifest.currency.as_deref().unwrap_or("INR");
    let configured = params.get("service_fee").map(live::plain).as_ref().and_then(runtime::number);
    if amount.currency != currency
        || amount.minor <= 0
        || configured.map(|n| engine::billing::minor(n, currency)) != Some(amount.minor)
    {
        return Err(Error::conflict("The price in Job search must match the playbook's service fee."));
    }
    let sentence = sentence.filter(|s| amount.matches_price_sentence(s)).ok_or_else(|| {
        Error::conflict("The saved fee wording needs review in Job search.")
            .recovery("Correct the price sentence in Terms, then prepare a new fee letter.")
    })?;
    let connection = params.get("desk_mailbox").and_then(Value::as_str).ok_or_else(unavailable)?.to_string();
    let tax = engine::billing::tax_terms(&pb, &params)?;
    let charge = charge_version(&amount, &tax);
    let fields = live::plain(&json!(client.fields));
    let mut ctx = runtime::record_ctx("js_client", &fields, client.state.as_deref(), &params, None);
    ctx["record"]["id"] = json!(record);
    ctx["said"] = json!(sentence);
    runtime::decorate(&pb, "js_client", &mut ctx, None);
    let letter = runtime::render(&pb, MESSAGE, &ctx).map_err(|_| unavailable())?;
    if !letter.body.contains(&sentence) || !letter.problems.is_empty() {
        return Err(unavailable());
    }
    let version = digest(json!([
        installation,
        record,
        candidate,
        reference,
        name,
        email,
        confirmation,
        boundary,
        connection,
        price_id,
        charge,
        letter.subject,
        letter.body
    ]));
    let quote = Quote { version, sentence, subject: letter.subject, body: letter.body };
    Ok(Offer { quote, client, candidate, name, email, connection, amount, charge, boundary })
}

fn charge_version(amount: &Money, tax: &Option<(String, i64)>) -> String {
    digest(json!([JOB_SEARCH_FEE_REVIEW_SOURCE, amount, tax]))
}

fn already_bound(db: &Connection, ws: &str, record: &str) -> Result<bool> {
    // An earlier bind, even under the old wording rules, prevents opening a second buyer.
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1
         FROM object_changes WHERE workspace_id=?1 AND object_id=?2 AND kind='updated' AND source IN (?3, ?4)
           AND json_type(changes,'$.customer.to')='text' AND json_type(changes,'$.fee_charge.to')='text')",
        params![ws, record, TOOL, JOB_SEARCH_FEE_REVIEW_SOURCE],
        |r| r.get(0),
    )?)
}

pub(crate) fn check_charge(
    c: &Ctx,
    record: &str,
    buyer: &str,
    price: &Money,
    tax: &Option<(String, i64)>,
) -> Result<()> {
    let ws = c.workspace()?;
    c.read(|db| verify_charge(db, ws, record, buyer, price, tax))
}

fn invoice_changed() -> Error {
    Error::conflict("The invoice must match the buyer, price and tax in the reviewed fee reply.")
}

fn verify_charge(
    db: &Connection,
    ws: &str,
    record: &str,
    buyer: &str,
    price: &Money,
    tax: &Option<(String, i64)>,
) -> Result<()> {
    // The general object operations reserve this source for the bind transaction. Older changes
    // could record a buyer and charge without establishing what price the candidate was shown.
    let reviewed: Option<(Option<String>, Option<String>)> = db
        .query_row(
            "SELECT changes ->> '$.customer.to', changes ->> '$.fee_charge.to'
         FROM object_changes WHERE workspace_id=?1 AND object_id=?2 AND kind='updated' AND source=?3
         GROUP BY object_id HAVING count(*)=1",
            params![ws, record, JOB_SEARCH_FEE_REVIEW_SOURCE],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((Some(accepted_buyer), Some(charge))) = reviewed else {
        return Err(Error::conflict("This fee agreement needs review before an invoice can be issued.")
            .recovery("Check the original fee letter, the reply and any existing invoice in Money."));
    };
    if accepted_buyer != buyer || charge != charge_version(price, tax) {
        return Err(invoice_changed());
    }
    Ok(())
}

/// Check an unissued playbook fee invoice against the exact reviewed fee, inside the transaction.
pub(crate) fn verify_invoice_fee(
    db: &Connection,
    ws: &str,
    record: &str,
    invoice: &objects::Object,
) -> Result<()> {
    let field = |key| invoice.fields.get(key).ok_or_else(invoice_changed);
    let buyer = field("customer")?.as_str().ok_or_else(invoice_changed)?;
    let price = serde_json::from_value::<Money>(field("subtotal")?.clone()).map_err(|_| invoice_changed())?;
    if field("taxable")? != field("subtotal")? || field("currency")?.as_str() != Some(price.currency.as_str())
    {
        return Err(invoice_changed());
    }
    let lines =
        serde_json::from_value::<Vec<Line>>(field("lines")?.clone()).map_err(|_| invoice_changed())?;
    let rate = lines.first().ok_or_else(invoice_changed)?.tax_bps;
    if lines.iter().any(|line| line.tax_bps != rate || line.discount_bps != 0) {
        return Err(invoice_changed());
    }
    let tax = match field("tax_treatment")?.as_str() {
        Some("none") if rate == 0 => None,
        Some(t @ ("single" | "igst" | "cgst_sgst" | "zero_rated_lut")) => Some((t.into(), rate)),
        _ => return Err(invoice_changed()),
    };
    verify_charge(db, ws, record, buyer, &price, &tax)
}

struct Binding {
    offer: Offer,
    reply: evidence::Reply,
    sender_evidence: evidence::SenderEvidence,
    client_type: TypeDef,
    buyer_type: TypeDef,
    buyer: Fields,
    day: String,
}

fn binding(
    db: &Connection,
    ws: &str,
    i: &Bind,
    authentication: Option<&SenderAuthentication>,
) -> Result<Binding> {
    let (postal_address, state) = (i.address.trim(), i.region.trim());
    if postal_address.is_empty() || state.is_empty() {
        return Err(Error::invalid("The fee reply needs both a postal address and a state for the invoice."));
    }
    let offer = offer(db, ws, &i.installation, &i.record)?;
    let fields = &offer.client.fields;
    if offer.client.version != i.version {
        return Err(changed());
    }
    if fields.get("asked").and_then(Value::as_str) != Some("fee")
        || fields.get("asked_version").and_then(Value::as_str) != Some(offer.quote.version.as_str())
    {
        return Err(changed());
    }
    let reply = evidence::reply(db, ws, i, &offer)?;
    let sender_evidence = reply.sender_evidence(ws, &offer, authentication)?;
    if already_bound(db, ws, &i.record)?
        || [postal_address, state].into_iter().any(|part| !reply.text.contains(part))
    {
        return Err(changed());
    }
    let client_type = types::get(db, ws, "js_client")?;
    let buyer_type = types::get(db, ws, "customer")?;
    if !client_type.field("customer").is_some_and(|f| {
        f.kind == FieldKind::Relation && f.cardinality == Cardinality::One && f.to == ["customer"]
    }) || buyer_type.live_fields().any(|f| f.default.as_ref().is_some_and(|v| !v.is_null()))
        || [
            ("name", FieldKind::Text),
            ("email", FieldKind::Email),
            ("address", FieldKind::LongText),
            ("region", FieldKind::Text),
        ]
        .iter()
        .any(|(key, kind)| buyer_type.field(key).is_none_or(|f| f.kind != *kind))
        || objects::related(db, ws, &i.record, Some("customer"))?.iter().any(|l| l.direction == "out")
    {
        return Err(changed());
    }
    let buyer = json!({"name": offer.name, "email": offer.email, "address": postal_address, "region": state});
    let buyer = buyer
        .as_object()
        .expect("buyer fields are an object")
        .iter()
        .map(|(key, value)| {
            Ok((
                key.clone(),
                objects::validate(db, ws, buyer_type.field(key).ok_or_else(changed)?, value.clone())?,
            ))
        })
        .collect::<Result<Fields>>()?;
    if db.query_row(
        "SELECT EXISTS(SELECT 1 FROM objects WHERE workspace_id=?1 AND type='customer'
         AND merged_into IS NULL AND fields ->> '$.email'=?2)",
        params![ws, buyer.get("email").and_then(Value::as_str)],
        |r| r.get::<_, bool>(0),
    )? {
        return Err(Error::conflict("A billing customer already has this email address.")
            .recovery("Review the existing customer in Money before recording the fee."));
    }
    let timezone =
        chausar_kernel::base::workspace(db, ws)?.timezone.parse().unwrap_or(chrono_tz::Asia::Kolkata);
    let day = engine::time::day_in(timezone, reply.received_at);
    Ok(Binding { offer, reply, sender_evidence, client_type, buyer_type, buyer, day })
}

impl Binding {
    fn digest(&self) -> String {
        digest(json!([
            self.offer.client.id,
            self.offer.client.version,
            self.offer.quote.version,
            self.reply,
            self.sender_evidence,
            self.client_type,
            self.buyer_type,
            self.buyer,
            self.day
        ]))
    }

    fn sender_shown(&self, digest: String) -> Shown {
        use evidence::SenderEvidence;
        let mut shown = match self.sender_evidence {
            SenderEvidence::Provider => Shown::new(
                "Note",
                "The mail provider verified that this reply came from the candidate's confirmed email address.",
            ),
            SenderEvidence::OwnerVerificationRequired => Shown::new(
                "Note",
                "Chausar could not verify who sent this reply. By approving, you confirm that you contacted the candidate through a separate trusted channel and verified they sent this exact reply, agreed to this fee and gave this invoice address and state.",
            ),
        };
        shown.digest = Some(digest);
        shown
    }

    fn shown(&self) -> Vec<Shown> {
        let buyer = |key| self.buyer.get(key).and_then(Value::as_str).unwrap_or_default();
        vec![
            self.sender_shown(self.digest()),
            Shown::new("New billing customer", format!("{} <{}>", buyer("name"), buyer("email"))),
            Shown::new("Invoice address", format!("{}\n{}", buyer("address"), buyer("region"))),
            Shown::money("Fee before tax", &self.offer.amount),
            Shown::new(
                "Fee letter",
                format!(
                    "{}\n\n{}",
                    self.offer.quote.subject.as_deref().unwrap_or_default(),
                    self.offer.quote.body
                ),
            ),
            Shown::new("Email reply", &self.reply.text),
        ]
    }
}

fn preview(c: &Ctx, i: &Bind) -> Result<Binding> {
    check_actor(c)?;
    let ws = c.workspace()?;
    let authentication = c.k.ext::<SenderAuthentication>();
    c.read(|db| binding(db, ws, i, authentication.as_deref()))
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(Op::read(QUOTE, "Read the candidate's exact fee letter"), |c: Ctx, i: QuoteInput| async move {
        check_actor(&c)?;
        let ws = c.workspace()?;
        c.read(|db| Ok(offer(db, ws, &i.installation, &i.record)?.quote))
    });
    s.ops.add(
        Op::new(Effect::Write, TOOL, "Record an agreed job search fee")
            .describe("Creates a new billing customer and links it to this candidate file once. Review the exact fee letter, the candidate's reply and the invoice address.")
            .owners_yes("The owner reviews the fee reply and the new billing customer together.")
            .fixed_approval()
            .ready(|c: Ctx, v| async move { preview(&c, &chausar_kernel::op::parse(v)?).map(|_| ()) })
            .facts_in(|c, v| async move {
                let object_id = v["record"].as_str().map(str::to_string);
                let mut facts = Facts { object_id, ..Default::default() };
                if let Some(b) = serde_json::from_value(v).ok().and_then(|i| preview(&c, &i).ok()) {
                    facts.content = Some(b.digest());
                    facts.recipient = Some(b.offer.email);
                    facts.amount = Some(b.offer.amount);
                }
                facts
            })
            .shows_or(|c, v| async move { Ok(preview(&c, &chausar_kernel::op::parse(v)?)?.shown()) }),
        |c: Ctx, i: Bind| async move {
            check_actor(&c)?;
            let agreed = c.agreed()?.ok_or_else(|| Error::new(Code::Denied,
                "The owner reviews the fee reply and the new billing customer together."))?;
            let ws = c.workspace()?;
            let authentication = c.k.ext::<SenderAuthentication>();
            c.write(|tx| {
                let b = binding(tx, ws, &i, authentication.as_deref())?;
                let digest = b.digest();
                let verification = b.sender_shown(digest.clone());
                if agreed.content.as_deref() != Some(digest.as_str())
                    || !agreed.shown.iter().any(|s| {
                        s.label == verification.label && s.text == verification.text && s.digest == verification.digest
                    })
                {
                    return Err(changed());
                }
                writers::check(&c.actor, &b.buyer_type, &b.buyer, true)?;
                let src = Source { source: Some(JOB_SEARCH_FEE_REVIEW_SOURCE.into()) };
                let buyer = objects::create(tx, ws, NewObject {
                    type_: "customer".into(), fields: b.buyer, links: vec![],
                    origin: Some(c.actor.to_string()), state: None,
                }, &src, Managed::No)?;
                if let Some(to) = &buyer.state
                    && !c.k.check_record_stage(tx, ws, &RecordStage {
                        actor: &c.actor, type_: &buyer.type_, fields: &buyer.fields, event: None, reason: None, to,
                    })?.is_empty()
                {
                    return Err(changed());
                }
                let fields = json!({
                    "customer": buyer.id, "fee_agreed_on": b.day, "fee_charge": b.offer.charge,
                    "fee_words": b.offer.quote.sentence,
                    "address": buyer.fields.get("address"), "region": buyer.fields.get("region"),
                    "asked": "nothing", "asked_about": null, "asked_version": null,
                    "asked_sequence": null, "asked_message_version": null
                });
                let fields = serde_json::from_value(fields)?;
                writers::check(&c.actor, &b.client_type, &fields, false)?;
                let client = objects::patch(tx, ws, &i.record, fields, Some(i.version), &src, Managed::No)?;
                Ok(Bound { record: client.id, customer: buyer.id })
            })
        },
    );
}
