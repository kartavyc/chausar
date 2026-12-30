//! Connected services as tools: `<connector>.<verb>` and `mcp.<server>.<tool>`.

mod api_delete;

use crate::adapters::{dev::recovery as github, email, mail::organize};
use crate::connection::{self, Connection, ConnectionState};
use crate::hub::Hub;
use crate::manifest::{Manifest, SignInKind, Verb};
use chausar_kernel::{Code, Ctx, Dispatch, Effect, Error, Facts, Money, Result, ToolSource, ToolSpec};
use chausar_kernel::{external::ReceiptOptions, policy::spending::Payment};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::Arc;

pub struct Tools(pub Arc<Hub>);

pub fn spec(m: &Manifest, v: &Verb) -> ToolSpec {
    // Which account to act through, and the key that makes a call happen once, are the tools' own
    // fields on every verb (`run`, `action_key`): declared, so they are known fields and not refused
    // as ones the verb does not have (safety finding 52).
    let mut input_schema = v.input_schema.clone();
    if let Some(p) = input_schema.get_mut("properties").and_then(Value::as_object_mut) {
        p.entry("connection_id").or_insert_with(
            || json!({"type": "string", "description": "Which connected account to use, when there is more than one."}),
        );
        p.entry("key").or_insert_with(
            || json!({"type": "string", "description": "Same key, same action: repeating the call never does it twice."}),
        );
    }
    ToolSpec {
        name: format!("{}.{}", m.id, v.name),
        title: v.title.clone(),
        description: format!("{} ({})", v.description, m.name),
        effect: v.effect,
        agent: true,
        input_schema,
        output_schema: None,
        idempotent: matches!(v.effect, Effect::Read | Effect::Fetch),
        timeout_secs: v.timeout_secs,
    }
}

/// Connectors that need no account act through a connection that is never stored.
pub fn builtin(ws: &str, m: &Manifest) -> Connection {
    Connection {
        id: format!("builtin_{}", m.id),
        workspace_id: ws.into(),
        connector: m.id.clone(),
        label: m.name.clone(),
        method: SignInKind::None,
        state: ConnectionState::Ready,
        account: None,
        scopes: vec![],
        config: json!({}),
        expires_at: None,
        last_used_at: None,
        last_ok_at: None,
        last_check_at: None,
        problem: None,
        belongs_to: None,
        orphaned: false,
        created_at: 0,
        updated_at: 0,
        removal_review: None,
    }
}

/// The connection a tool call should use, or a clear `auth_required`.
pub fn pick(ctx: &Ctx, m: &Manifest, wanted: Option<&str>) -> Result<Connection> {
    let ws = ctx.workspace()?;
    if let Some(id) = wanted {
        let c = ctx.read(|db| connection::get(db, ws, id))?;
        if c.orphaned {
            return Err(crate::belongs::orphan_error(&c));
        }
        if c.connector != m.id {
            return Err(Error::invalid(format!("That account is {}, not {}.", c.connector, m.name)));
        }
        // Never switch to another account: this one, working, or a clear error about it.
        if !connection::works(&c) {
            let who = c
                .account
                .as_ref()
                .and_then(|a| a.email.clone().or(a.handle.clone()))
                .unwrap_or(c.label.clone());
            return Err(Error::new(
                Code::AuthRequired,
                format!("The {} account {who} is not connected.", m.name),
            )
            .recovery(
                "Ask the owner to repair this account in Connections. Nothing was sent from another account.",
            )
            .data(json!({ "connector": m.id, "connection_id": c.id })));
        }
        return Ok(c);
    }
    if let Some(c) = ctx.read(|db| connection::usable(db, ws, &m.id))? {
        return Ok(c);
    }
    if !m.needs_account() {
        return Ok(builtin(ws, m));
    }
    Err(not_connected(m))
}

/// Something leaving for the outside world never picks between accounts by itself.
fn choose_one(ctx: &Ctx, m: &Manifest, mailbox_organization: bool) -> Result<()> {
    let ws = ctx.workspace()?;
    let ok: Vec<_> = ctx
        .read(|db| connection::list(db, ws, Some(&m.id)))?
        .into_iter()
        .filter(|c| connection::works(c) && connection::free(c))
        .collect();
    if ok.len() > 1 {
        let choices: Vec<Value> = ok
            .iter()
            .map(|c| json!({ "connection_id": c.id, "account": crate::who::account_name(c) }))
            .collect();
        let (message, recovery) = if mailbox_organization {
            ("More than one IMAP account is connected.".into(), "Choose the mailbox with connection_id.")
        } else {
            (
                format!("More than one {} account could send this.", m.name),
                "Say which one with connection_id. Nothing was sent.",
            )
        };
        return Err(Error::invalid(message)
            .recovery(recovery)
            .data(json!({ "field": "connection_id", "choices": choices })));
    }
    Ok(())
}

pub fn not_connected(m: &Manifest) -> Error {
    Error::new(Code::AuthRequired, format!("{} is not connected yet.", m.name))
        .recovery(format!(
            "Ask the owner to connect {} (connections.start with connector \"{}\"). Work waiting on connection:{} continues once it is ready.",
            m.name, m.id, m.id
        ))
        .data(json!({ "connector": m.id, "enables": m.enables, "cost": m.cost }))
}

/// Same input, same real-world action: the key is a digest of the tool and its input unless
/// the caller supplies one.
pub fn action_key(tool: &str, input: &Value) -> String {
    if let Some(k) = input.get("key").and_then(Value::as_str).filter(|k| !k.is_empty()) {
        return format!("{tool}:{k}");
    }
    format!("{tool}:{}", hex::encode(&Sha256::digest(format!("{tool}\n{input}").as_bytes())[..12]))
}

/// "a@x.com, b@y.com; c@z.com" as three addresses.
pub fn split_addresses(s: &str) -> Vec<String> {
    s.split([',', ';']).map(|a| a.trim().to_string()).filter(|a| !a.is_empty()).collect()
}

/// An input field by name, or nested with dots (`event.attendees`).
pub(crate) fn field<'a>(input: &'a Value, f: &str) -> Option<&'a Value> {
    input.pointer(&format!("/{}", f.replace('.', "/")))
}

pub fn facts_for(m: &Manifest, v: &Verb, input: &Value) -> Facts {
    let s = |f: &Option<String>| {
        f.as_ref().and_then(|f| field(input, f)).map(|x| match x {
            Value::String(s) => s.clone(),
            Value::Array(a) => a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "),
            other => other.to_string(),
        })
    };
    let amount = v
        .facts
        .amount
        .as_ref()
        .and_then(|f| field(input, f))
        .and_then(|a| serde_json::from_value::<Money>(a.clone()).ok())
        .or_else(|| v.price.clone());
    // Every address it reaches, each bare: rules compare them one by one.
    let mut everyone: Vec<String> = Vec::new();
    let mut add = |x: Option<&Value>| match x {
        Some(Value::String(t)) => everyone.extend(split_addresses(t)),
        Some(Value::Array(a)) => {
            everyone.extend(a.iter().filter_map(Value::as_str).flat_map(split_addresses))
        }
        Some(Value::Null) | None => {}
        Some(other) => everyone.push(other.to_string()),
    };
    // One field, or several separated by commas (an email and a phone the provider also uses).
    for f in v.facts.recipient.iter().flat_map(|f| f.split(',')) {
        add(field(input, f.trim()));
    }
    if v.facts.recipient.is_some() {
        add(input.get("cc"));
        add(input.get("bcc"));
    }
    let mut it = everyone.into_iter();
    let recipient = it.next();
    let recipients: Vec<String> = it.collect();
    let summary = match (&recipient, &amount) {
        (Some(r), Some(a)) => format!("{}: {} for {}", v.title, r, a.display()),
        (Some(r), None) => format!("{}: {}", v.title, r),
        (None, Some(a)) => format!("{}: {}", v.title, a.display()),
        (None, None) => format!("{} with {}", v.title, m.name),
    };
    Facts {
        recipient,
        recipients,
        payment: (v.effect == Effect::Spend).then(|| {
            // Use the same key as run_checked. A customer's payment link
            // names money too, but is a Send and never debits the owner.
            let mut request = input.clone();
            if let Some(o) = request.as_object_mut() {
                o.remove("connection_id");
            }
            Payment {
                amount: amount.clone(),
                key: Some(action_key(&format!("{}.{}", m.id, v.name), &request)),
            }
        }),
        amount,
        object_id: s(&v.facts.object_id),
        connector: Some(m.id.clone()),
        summary: Some(summary),
        ..Default::default()
    }
}

/// What a WhatsApp send with a template says, read from the account, or `None` when it carries no
/// template. Refuses words that differ and a template whose words cannot be read.
pub(crate) async fn template_words(
    ctx: &Ctx,
    connector: &str,
    verb: &str,
    connection_id: &str,
    input: &Value,
) -> Result<Option<String>> {
    if connector != "whatsapp" || verb != "send" {
        return Ok(None);
    }
    let Some(t) = input.get("template").filter(|t| !t.is_null()) else { return Ok(None) };
    let t: crate::inbox::send::Template = serde_json::from_value(t.clone())
        .map_err(|_| Error::invalid("A template needs a name, a language and the values for its blanks."))?;
    let text = input.get("text").and_then(Value::as_str).unwrap_or_default();
    crate::wording::settle(
        ctx,
        connection_id,
        connector,
        &crate::wording::Asked { name: &t.name, language: &t.language, params: &t.params },
        text,
    )
    .await
    .map(Some)
}

/// What a send or publish verb shows, from what the verb declares and the input it was given: to,
/// from, subject, the words (a template's as it says them filled in from the account), every file,
/// and every other field in words, so a verb added later cannot ask without its content. What
/// cannot be read is refused. The second part is the hash of everything that leaves.
pub(crate) async fn send_shown(
    ctx: &Ctx,
    m: &Manifest,
    verb: &Verb,
    input: &Value,
    base: &Facts,
) -> Result<(Vec<chausar_kernel::shown::Shown>, String)> {
    use chausar_kernel::shown::Shown;
    use sha2::Digest;
    let wanted = input.get("connection_id").and_then(Value::as_str);
    let row = match wanted {
        Some(id) => crate::who::account(ctx, id),
        None => crate::who::only_account(ctx, &m.id),
    };
    let mut out = vec![];
    let to: Vec<String> = base.recipient.iter().chain(base.recipients.iter()).cloned().collect();
    let mut handled: Vec<String> = ["connection_id", "key"].map(String::from).to_vec();
    let direct = email::direct(&m.id, &verb.name);
    if direct {
        // Policy sees everyone. The owner also needs to see which addresses
        // will be visible to each recipient.
        let send: email::Send = crate::connector::parse(input.clone())?;
        send.check()?;
        out.push(Shown::new("To", send.to));
        if let Some(cc) = send.cc.filter(|s| !s.trim().is_empty()) {
            out.push(Shown::new("Cc", cc));
        }
        if let Some(bcc) = send.bcc.filter(|s| !s.trim().is_empty()) {
            out.push(Shown::new("Bcc", bcc));
        }
        handled.extend(["cc".into(), "bcc".into()]);
    } else if !to.is_empty() {
        out.push(Shown::new("To", to.join(", ")));
    }
    out.push(Shown::new(
        "From",
        row.as_ref().map_or_else(|| "No account chosen yet".to_string(), crate::who::account_name),
    ));
    for f in verb.facts.recipient.iter().flat_map(|f| f.split(',')) {
        handled.push(f.trim().to_string());
    }
    let mut filled_words = None;
    if let Some(f) = &verb.facts.subject
        && let Some(s) = input.get(f).and_then(Value::as_str).filter(|s| !s.trim().is_empty())
    {
        out.push(Shown::new("Subject", s));
        handled.push(f.clone());
    }
    // A template says what it says, read from the account; words beside it that differ are refused.
    if let Some(row) = &row
        && let Some(said) = template_words(ctx, &m.id, &verb.name, &row.id, input).await?
    {
        out.push(Shown::new("Message", said.clone()));
        if let Some(t) = input.get("template") {
            out.push(Shown::new(
                "Template",
                format!(
                    "{} ({})",
                    t["name"].as_str().unwrap_or_default(),
                    t["language"].as_str().unwrap_or("en")
                ),
            ));
            for (n, p) in t["params"].as_array().into_iter().flatten().enumerate() {
                out.push(Shown::new(format!("Template value {}", n + 1), p.as_str().unwrap_or_default()));
            }
        }
        filled_words = Some(said);
        handled.extend(["template".to_string(), verb.facts.words.clone().unwrap_or_else(|| "text".into())]);
    } else if input.get("template").is_some_and(|t| !t.is_null()) && m.id == "whatsapp" {
        return Err(Error::invalid(
            "Say which WhatsApp account the template is from, so its words can be read.",
        ));
    } else if let Some(f) = &verb.facts.words
        && let Some(w) = input.get(f).and_then(Value::as_str).filter(|w| !w.trim().is_empty())
    {
        out.push(Shown::new("Message", w));
        handled.push(f.clone());
    }
    // Files, with their bytes.
    for a in input.get("attachments").and_then(Value::as_array).into_iter().flatten() {
        use base64::Engine;
        let name = a["name"].as_str().unwrap_or("file");
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(a["base64"].as_str().unwrap_or_default())
            .map_err(|_| {
                Error::invalid(format!("The file \"{name}\" cannot be read, so nobody was asked."))
            })?;
        out.push(Shown::file(name, bytes.len() as u64, &hex::encode(sha2::Sha256::digest(&bytes))));
        handled.push("attachments".into());
    }
    // Whatever else is given, in words.
    let rest: Value = input
        .as_object()
        .map(|o| {
            o.iter().filter(|(k, _)| !handled.contains(k)).map(|(k, v)| (k.clone(), v.clone())).collect()
        })
        .unwrap_or_default();
    out.extend(chausar_kernel::shown::input_in_words(&rest));
    let content = if direct && let Some(row) = &row {
        email::content(row, input)
    } else if m.id == "github"
        && let Some(row) = &row
    {
        if github::marked(ctx, &verb.name) {
            out.push(Shown::new(
                "GitHub",
                "Chausar adds a unique reference to the Markdown source to check delivery.",
            ));
        }
        github::content(ctx, row, &verb.name, input)
    } else {
        crate::content_hash(&json!({ "input": input, "words": filled_words }))
    };
    Ok((out, content))
}

pub(crate) fn connector_result(receipt: &str, response: &Value) -> Value {
    let mut out = response.clone();
    if let Some(o) = out.as_object_mut() {
        o.insert("receipt_id".into(), json!(receipt));
        out
    } else {
        json!({ "result": out, "receipt_id": receipt })
    }
}

/// Run a verb on a connection, inside a receipt if the outside world will notice.
pub async fn run(ctx: &Ctx, hub: &Arc<Hub>, row: Connection, verb: &str, input: Value) -> Result<Value> {
    run_checked(ctx, hub, row, verb, input, &|| Ok(())).await
}

/// `run`, with a `last` look made after everything has been prepared, just before something leaves.
pub(crate) async fn run_checked(
    ctx: &Ctx,
    hub: &Arc<Hub>,
    row: Connection,
    verb: &str,
    mut input: Value,
    last: &(dyn Fn() -> Result<()> + Send + Sync),
) -> Result<Value> {
    let (adapter, m) = hub.connector(&row.connector)?;
    let v = m
        .verbs
        .iter()
        .find(|v| v.name == verb)
        .ok_or_else(|| crate::connector::unknown_verb(&m.name, verb))?
        .clone();
    if let Some(o) = input.as_object_mut() {
        o.remove("connection_id");
    }
    // Whoever hands a template to the service, it is sent with the words it says: those are what
    // the receipt keeps, and words written beside it that differ are refused.
    if let Some(said) = Box::pin(template_words(ctx, &m.id, &v.name, &row.id, &input)).await? {
        input["text"] = json!(said);
    }
    let direct = email::direct(&m.id, verb);
    if direct {
        email::sender(&row)?;
    }
    let conn = hub.conn(ctx, row.clone())?;
    let tool = format!("{}.{}", m.id, v.name);
    let carries = crate::addresses::sends(ctx, &m.id, &v, &input);
    let addressed = v.facts.address.is_some();
    let given = input.clone();
    let calendar = matches!(m.id.as_str(), "gcal" | "outlook_calendar");
    // A calendar cancellation changes a remote account, even without guests.
    let out = if v.effect.leaves_chausar() || carries || (calendar && verb == "delete_event") {
        let facts = facts_for(&m, &v, &input);
        let key = action_key(&tool, &input);
        let mut summary = facts.summary.clone().unwrap_or_else(|| v.title.clone());
        // Someone reconciling a lost SMTP reply needs to know about visible
        // copies too. Keep the addresses and blind copies out of the summary.
        if direct && let Some(cc) = input.get("cc").and_then(Value::as_str) {
            let count = split_addresses(cc).len();
            if count > 0 {
                summary.push_str(&format!(", Cc: {count}"));
            }
        }
        // The receipt lists the files that go with it.
        let sent: Vec<String> = input
            .get("attachments")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|a| a["name"].as_str().map(str::to_string))
            .collect();
        if !sent.is_empty() {
            summary = format!("{summary}, with the files {}", sent.join(", "));
        }
        let mut request = input.clone();
        if direct || facts.payment.is_some() {
            request["connection_id"] = json!(row.id);
        }
        let delivery = if direct { email::Delivery::new(&row, &input) } else { None };
        if direct {
            request["mailbox"] = json!(email::binding(&row));
            request["mail_delivery"] = json!(delivery.as_ref().map(email::Delivery::digest));
        }
        let github = m.id == "github";
        if github {
            // Invalid requests must never reserve a delivery key, even for direct owner calls.
            crate::adapters::dev::github_ready(verb, &input)?;
            github::prepare(&conn, verb, &mut request, &mut input)?;
            if let Some(id) = ctx.approval() {
                request["github"]["approval"] = json!(id);
            }
        }
        let options = ReceiptOptions { payment: facts.payment, project: Some(connector_result) };
        let receipt = ctx
            .external_checked(&tool, &key, &summary, request.clone(), options, github.then_some(github::same), || async {
                if github && let Err(e) = github::check_account(&conn, &request) {
                    return Dispatch::Rejected(e);
                }
                if direct && !crate::who::account(ctx, &row.id).is_some_and(|now| {
                    connection::works(&now) && !now.orphaned && email::binding(&now) == email::binding(&row)
                }) {
                    return Dispatch::Rejected(Error::conflict("Check the original email account."));
                }
                if let Some(letter) = &delivery
                    && let Err(e) = letter.check_pending(ctx, &key)
                {
                    return Dispatch::Rejected(e);
                }
                if let Err(e) = last() {
                    return Dispatch::Rejected(e);
                }
                match adapter.call(&conn, &v.name, input.clone()).await {
                    Ok(v) if calendar && verb=="create_event" && v["external_id"].as_str().is_none_or(|s|s.trim().is_empty()) =>
                        Dispatch::Unknown("The calendar did not return an event reference. Check the calendar before trying again.".into()),
                    Ok(v) => Dispatch::Confirmed(v),
                    Err(e) if crate::http::maybe_happened(&e) => {
                        if github && let Ok(answer) = github::lookup(&conn, verb, &request).await {
                            return Dispatch::Confirmed(answer);
                        }
                        Dispatch::Unknown(e.message)
                    }
                    Err(e) => Dispatch::Rejected(e),
                }
            })
            .await?;
        // A confirmed send from an older build had no duplicate-check digest.
        if direct
            && receipt.request.get("mail_delivery").is_none()
            && let Some(fields) = request.as_object_mut()
        {
            fields.remove("mail_delivery");
        }
        if direct && receipt.request != request {
            return Err(Error::conflict("This key was used for a different email or account."));
        }
        Ok(connector_result(&receipt.id, receipt.response.as_ref().unwrap_or(&Value::Null)))
    } else {
        adapter.call(&conn, &v.name, input).await
    };
    if addressed && let Ok(o) = &out {
        crate::addresses::after(ctx, &m.id, &v, &given, o);
    }
    // A stored mail reference does not check that the IMAP connection is still healthy.
    if out.is_ok() && row.method != SignInKind::None && tool != "mail.location" {
        connection::touch_ok(ctx, &row.id);
    }
    out
}

fn split(name: &str) -> Option<(&str, &str)> {
    name.split_once('.')
}

impl Tools {
    async fn verb_facts(&self, ctx: &Ctx, name: &str, input: &Value) -> Facts {
        let base = self.facts(name, input);
        let Some((c, v)) = split(name) else { return base };
        let Ok((_, m)) = self.0.connector(c) else { return base };
        let Some(verb) = m.verbs.iter().find(|x| x.name == v) else { return base };
        // Cancelling a remote event mails its guests: name them from the stored copy.
        if verb.name == "delete_event"
            && let Some(ext) = input.get("external_id").and_then(Value::as_str)
        {
            let ws = ctx.workspace().map(str::to_string).unwrap_or_default();
            let guests: Vec<String> = ctx
                .read(|c| {
                    Ok(c.query_row(
                        "SELECT attendees FROM cal_events WHERE workspace_id=? AND external_id=?",
                        chausar_kernel::rusqlite::params![ws, ext],
                        |r| r.get::<_, String>(0),
                    )
                    .ok())
                })
                .ok()
                .flatten()
                .and_then(|a| serde_json::from_str(&a).ok())
                .unwrap_or_default();
            let mut f = base;
            f.recipient = guests.first().cloned();
            f.recipients = guests.iter().skip(1).cloned().collect();
            f.summary = Some(if guests.is_empty() {
                format!("{} (guests, if any, are told)", verb.title)
            } else {
                format!("{}, telling {}", verb.title, guests.join(", "))
            });
            return f;
        }
        // Priced calls say how much of the month's allowance is left.
        if verb.price.is_some() {
            let mut f = base;
            let wanted = input.get("connection_id").and_then(Value::as_str);
            let row = match wanted {
                Some(id) => crate::who::account(ctx, id),
                None => crate::who::only_account(ctx, &m.id),
            };
            let left = row
                .as_ref()
                .and_then(|r| crate::allowance::get(ctx, r).ok())
                .and_then(|a| crate::allowance::words(&a));
            let price = f.amount.as_ref().map(|a| a.display()).unwrap_or_default();
            f.summary = Some(match left {
                Some(l) => format!("{} (at most {price}; {l})", verb.title),
                None => format!("{} (at most {price}; no monthly allowance set)", verb.title),
            });
            f.account = row.as_ref().map(crate::who::account_name);
            return f;
        }
        // Only things that reach a person get a name: the recipient fact must be an address.
        if verb.effect < Effect::Send || verb.facts.recipient.is_none() {
            return base;
        }
        let address = base.recipient.clone();
        let account = match input.get("connection_id").and_then(Value::as_str) {
            Some(id) => crate::who::account(ctx, id),
            None => crate::who::only_account(ctx, &m.id),
        };
        let w = crate::who::who(
            ctx,
            crate::who::Sending {
                channel: &m.id,
                address: address.as_deref(),
                account: account.as_ref(),
                what: None,
            },
        )
        .await;
        let shown = w.name.clone().or(address.clone()).unwrap_or_default();
        let mut f = w.into_facts(&m.id);
        // Copies and further addresses are listed in full, never folded into the name.
        f.recipients = base.recipients.clone();
        if !f.recipients.is_empty() {
            let n = f.recipients.len();
            f.summary = f.summary.map(|s| match s.split_once(" from ") {
                Some((a, b)) => format!("{a} and {n} more from {b}"),
                None => format!("{s} and {n} more"),
            });
        }
        if let Some(a) = &base.amount {
            // A payment link: what it is for and whom, rather than "send".
            f.summary = Some(format!("{}: {} for {}", verb.title, shown, a.display()));
            f.amount = base.amount;
        }
        f
    }
}

#[async_trait::async_trait]
impl ToolSource for Tools {
    async fn tools(&self, ctx: &Ctx) -> Result<Vec<ToolSpec>> {
        // A native connector can be a different account at the same service.
        // No fallback even if the chosen server has since gone away.
        match crate::mcp::choice::selected(ctx) {
            Ok(Some(_)) => return crate::mcp::tool_specs(ctx, &self.0),
            Ok(None) => {}
            // A helper has no connected tools. This is ordinary discovery,
            // not a connection failure. Actual calls still return an error.
            Err(e) if e.code == Code::Conflict => return Ok(vec![]),
            Err(e) => return Err(e),
        }
        let ws = ctx.workspace()?;
        let connected: Vec<String> = ctx
            .read(|db| connection::list(db, ws, None))?
            .into_iter()
            .filter(connection::works)
            .map(|c| c.connector)
            .collect();
        let mut out = Vec::new();
        for m in self.0.manifests() {
            if !m.needs_account() || connected.contains(&m.id) {
                out.extend(m.verbs.iter().map(|v| spec(m, v)));
            }
        }
        out.extend(crate::mcp::tool_specs(ctx, &self.0)?);
        Ok(out)
    }
    async fn find(&self, ctx: &Ctx, name: &str) -> Result<Option<ToolSpec>> {
        if name.starts_with("mcp.") {
            crate::mcp::choice::verify(ctx, name)?;
            crate::mcp::selection::verify(ctx, name)?;
            crate::mcp::catalog::verify_named(ctx, &self.0, name).await?;
            return Ok(crate::mcp::tool_specs(ctx, &self.0)?.into_iter().find(|t| t.name == name));
        }
        let Some((c, v)) = split(name) else { return Ok(None) };
        let Ok((_, m)) = self.0.connector(c) else { return Ok(None) };
        let Some(verb) = m.verbs.iter().find(|x| x.name == v) else { return Ok(None) };
        crate::mcp::choice::verify(ctx, name)?;
        Ok(Some(spec(&m, verb)))
    }
    fn facts(&self, name: &str, input: &Value) -> Facts {
        if name.starts_with("mcp.") {
            return crate::mcp::facts(name, input);
        }
        let Some((c, v)) = split(name) else { return Facts::default() };
        let Ok((_, m)) = self.0.connector(c) else { return Facts::default() };
        m.verbs.iter().find(|x| x.name == v).map(|x| facts_for(&m, x, input)).unwrap_or_default()
    }
    async fn facts_in(&self, ctx: &Ctx, name: &str, input: &Value) -> Facts {
        let mut f = self.verb_facts(ctx, name, input).await;
        if let Some(review) = organize::review(ctx, name, input) {
            match review {
                Ok(facts) => return facts,
                Err(e) => {
                    f.unread = Some(e);
                    return f;
                }
            }
        }
        if name.starts_with("mcp.") {
            let server = ctx.workspace().ok().and_then(|ws| {
                ctx.read(|db| crate::mcp::list(db, ws)).ok()?.into_iter().find_map(|server| {
                    let tool = server.tools.iter().find(|tool| tool.tool == name)?;
                    if tool.effect == Effect::Spend {
                        // MCP input and server descriptions cannot certify a maximum price.
                        f.payment = Some(Payment { amount: None, key: None });
                    }
                    crate::mcp::email::review(ctx, &server, tool, input, &mut f);
                    if server.account_of.is_some() {
                        // A person needs the account label on the request as well as the receipt.
                        // The decision still binds to this tool's distinct access ID.
                        f.summary = Some(format!("Use {} on {}", tool.name, server.title));
                    }
                    crate::mcp::routing::review(&server, tool, input, &mut f);
                    api_delete::review(ctx, &server, tool, input, &mut f);
                    f.object_id = tool.access_id.clone();
                    f.approval_source = Some(server.id.clone());
                    Some(server)
                })
            });
            if let Some(server) = server.filter(crate::mcp_place::binds_tool_approval) {
                crate::mcp_place::review_program(ctx, &server, input, &mut f).await;
            }
            return f;
        }
        // What a person reads before a message or post leaves: every part of it, in one place.
        if let Some((c, v)) = split(name)
            && let Ok((_, m)) = self.0.connector(c)
            && let Some(verb) = m.verbs.iter().find(|x| x.name == v)
            && matches!(verb.effect, Effect::Send | Effect::Publish)
        {
            match send_shown(ctx, &m, verb, input, &f).await {
                Ok((shown, content)) => {
                    f.shown = shown;
                    f.content = Some(content);
                }
                Err(e) => f.unread = Some(e),
            }
        }
        // A new address that could carry data out is a send to its site.
        match split(name).and_then(|(c, v)| Some((self.0.connector(c).ok()?.1, v))) {
            Some((m, v)) => match m.verbs.iter().find(|x| x.name == v) {
                Some(verb) => crate::addresses::facts(ctx, verb, input, f),
                None => f,
            },
            None => f,
        }
    }
    async fn ready(&self, ctx: &Ctx, name: &str, input: &Value) -> Result<()> {
        crate::mcp::choice::verify(ctx, name)?;
        // Who it reaches is read from named fields; a list would hide them.
        if input.is_array() {
            return Err(Error::invalid("Give the input as named fields, not a list."));
        }
        if name.starts_with("mcp.") {
            return Ok(());
        }
        let Some((c, v)) = split(name) else { return Ok(()) };
        let (_, m) = self.0.connector(c)?;
        let Some(verb) = m.verbs.iter().find(|x| x.name == v) else { return Ok(()) };
        if name == "web.fetch" {
            crate::adapters::web::public_url(crate::connector::field(input, "url")?)?;
        }
        if m.id == "github" {
            crate::adapters::dev::github_ready(v, input)?;
        }
        let wanted = input.get("connection_id").and_then(Value::as_str);
        let mailbox_organization = organize::needs_one_account(name);
        if wanted.is_none() && (verb.effect >= Effect::Send || mailbox_organization) && m.needs_account() {
            choose_one(ctx, &m, mailbox_organization)?;
        }
        let row = pick(ctx, &m, wanted)?;
        if let Some(review) = organize::review(ctx, name, input) {
            return review.map(|_| ());
        }
        if email::direct(&m.id, &verb.name) {
            email::sender(&row)?;
            return crate::connector::parse::<email::Send>(input.clone())?.check();
        }
        // Nobody is asked about a template message whose words cannot be read or are not its own.
        template_words(ctx, &m.id, &verb.name, &row.id, input).await.map(|_| ())
    }
    async fn call(&self, ctx: &Ctx, name: &str, input: Value) -> Result<Value> {
        if name.starts_with("mcp.") {
            if api_delete::reserved(name) {
                return api_delete::call(ctx, &self.0, name, input).await;
            }
            return crate::mcp::call_tool(ctx, &self.0, name, input).await;
        }
        crate::mcp::choice::verify(ctx, name)?;
        let (c, v) = split(name).ok_or_else(|| Error::not_found("tool", name))?;
        let (_, m) = self.0.connector(c)?;
        let wanted = input.get("connection_id").and_then(Value::as_str).map(str::to_string);
        let verb = m.verbs.iter().find(|x| x.name == v).ok_or_else(|| Error::not_found("tool", name))?;
        let mailbox_organization = organize::needs_one_account(name);
        if wanted.is_none() && (verb.effect >= Effect::Send || mailbox_organization) && m.needs_account() {
            choose_one(ctx, &m, mailbox_organization)?;
        }
        let row = pick(ctx, &m, wanted.as_deref())?;
        if email::direct(c, v)
            && let Some(agreed) = ctx.agreed()?
            && agreed.content != Some(email::content(&row, &input))
        {
            return Err(Error::conflict("The message changed after it was agreed, so nothing was sent."));
        }
        if c == "github"
            && verb.effect.leaves_chausar()
            && let Some(agreed) = ctx.agreed()?
            && agreed.content != Some(github::content(ctx, &row, v, &input))
        {
            return Err(Error::conflict("The GitHub account or action changed. Check the original receipt."));
        }
        let selected = row.id.clone();
        let mail = (name == "mail.send" && ctx.approval().is_some()).then(|| row.clone());
        let last = || match &mail {
            Some(row) => crate::inbox::member_mail::direct_delivery(ctx, row),
            None => Ok(()),
        };
        run_checked(ctx, &self.0, row, v, input, &last).await.map_err(|mut e| {
            // A provider may reject a token after selection. Bind repair to the actual account.
            if e.code == Code::AuthRequired
                && let Some(data) = e.data.as_mut().and_then(Value::as_object_mut)
                && data.get("connector").and_then(Value::as_str) == Some(c)
            {
                data.insert("connection_id".into(), json!(selected));
            }
            e
        })
    }
}
