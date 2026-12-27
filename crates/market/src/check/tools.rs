//! What a tool name refers to: an operation registered in this engine, a contract operation from a
//! module this engine does not have yet, a connector tool the playbook declares, or nothing.

use chausar_kernel::{Effect, Kernel};

/// Operation prefixes and the module that owns them (`docs/architecture.md`).
pub const OWNERS: &[(&str, &str)] = &[
    ("agents", "agents"),
    ("conversations", "agents"),
    ("messages", "agents"),
    ("runs", "agents"),
    ("tasks", "agents"),
    ("memory", "agents"),
    ("skills", "agents"),
    ("objects", "business"),
    ("money", "business"),
    ("insights", "business"),
    ("briefings", "business"),
    ("dashboards", "dashboards"),
    ("workflows", "workflows"),
    ("routines", "workflows"),
    ("hooks", "workflows"),
    ("connectors", "connect"),
    ("connections", "connect"),
    ("inbox", "connect"),
    ("calendar", "connect"),
    ("mcp", "connect"),
    ("market", "market"),
    ("playbooks", "market"),
    ("files", "files"),
    ("terminals", "files"),
    ("documents", "files"),
    ("browser", "browser"),
    ("computer", "computer"),
    ("content", "content"),
    ("providers", "providers"),
    ("consent", "outreach"),
    ("suppression", "outreach"),
    ("outreach", "outreach"),
    ("careers", "careers"),
    ("sites", "sites"),
    ("usage", "providers"),
];

/// Modules the assembly has and the checking engine leaves out on purpose
/// ([`super::standins::MODULES`]): what they do is judged from [`CONTRACT`].
pub const LEFT_OUT: &[&str] = &["browser", "computer", "content", "providers", "files", "connect"];

/// Operations named in `docs/contracts.md`, with the effect they are expected to have. Used to
/// tell a typo from an operation whose module has not landed in this engine yet.
pub const CONTRACT: &[(&str, Effect)] = &[
    ("agents.create", Effect::Admin),
    ("agents.update", Effect::Write),
    ("agents.get", Effect::Read),
    ("agents.list", Effect::Read),
    ("agents.draft", Effect::Read),
    ("agents.export", Effect::Read),
    ("agents.import", Effect::Admin),
    ("agents.lead", Effect::Read),
    ("agents.ask", Effect::Write),
    ("conversations.create", Effect::Write),
    ("conversations.list", Effect::Read),
    ("conversations.get", Effect::Read),
    ("messages.send", Effect::Write),
    ("messages.list", Effect::Read),
    ("messages.search", Effect::Read),
    ("runs.get", Effect::Read),
    ("runs.list", Effect::Read),
    ("tasks.create", Effect::Write),
    ("tasks.list", Effect::Read),
    ("tasks.update", Effect::Write),
    ("tasks.get", Effect::Read),
    ("tasks.delegate", Effect::Write),
    ("memory.save", Effect::Write),
    ("memory.search", Effect::Read),
    ("memory.list", Effect::Read),
    ("skills.save", Effect::Write),
    ("skills.list", Effect::Read),
    ("skills.get", Effect::Read),
    ("objects.types", Effect::Read),
    ("objects.type_save", Effect::Write),
    ("objects.create", Effect::Write),
    ("objects.update", Effect::Write),
    ("objects.erase_fields", Effect::Delete),
    ("objects.get", Effect::Read),
    ("objects.link", Effect::Write),
    ("objects.unlink", Effect::Write),
    ("objects.related", Effect::Read),
    ("objects.move", Effect::Write),
    ("objects.history", Effect::Read),
    ("objects.archive", Effect::Write),
    ("objects.merge", Effect::Write),
    ("objects.query", Effect::Read),
    ("money.invoice_create", Effect::Write),
    ("money.invoice_issue", Effect::Publish),
    ("money.invoice_void", Effect::Write),
    ("money.payment_record", Effect::Write),
    ("money.refund_record", Effect::Write),
    ("money.expense_record", Effect::Write),
    ("money.summary", Effect::Read),
    ("money.receivables", Effect::Read),
    ("money.unit_economics", Effect::Read),
    ("insights.list", Effect::Read),
    ("briefings.today", Effect::Read),
    ("briefings.end_of_day", Effect::Read),
    ("workflows.save", Effect::Write),
    ("workflows.get", Effect::Read),
    ("workflows.list", Effect::Read),
    ("workflows.publish", Effect::Admin),
    ("workflows.pause", Effect::Write),
    ("workflows.run", Effect::Write),
    ("workflows.draft", Effect::Write),
    ("routines.save", Effect::Write),
    ("routines.list", Effect::Read),
    ("routines.run_now", Effect::Write),
    ("routines.pause", Effect::Write),
    ("routines.resume", Effect::Admin),
    ("routines.remove", Effect::Write),
    ("connectors.list", Effect::Read),
    ("connections.start", Effect::Admin),
    ("connections.finish", Effect::Admin),
    ("connections.list", Effect::Read),
    ("connections.test", Effect::Fetch),
    ("connections.remove", Effect::Admin),
    ("mcp.add", Effect::Admin),
    ("mcp.list", Effect::Read),
    ("mcp.remove", Effect::Admin),
    ("mcp.test", Effect::Act),
    ("inbox.threads", Effect::Read),
    ("inbox.thread", Effect::Read),
    ("inbox.draft", Effect::Write),
    ("inbox.send", Effect::Send),
    ("inbox.forget_threads", Effect::Delete),
    ("inbox.assign", Effect::Write),
    ("inbox.close", Effect::Write),
    ("calendar.events", Effect::Read),
    ("calendar.free", Effect::Read),
    ("calendar.book", Effect::Write),
    ("calendar.move", Effect::Write),
    ("calendar.cancel", Effect::Write),
    ("dashboards.save", Effect::Write),
    ("dashboards.get", Effect::Read),
    ("dashboards.list", Effect::Read),
    ("dashboards.data", Effect::Read),
    ("dashboards.snapshot", Effect::Write),
    ("dashboards.publish", Effect::Publish),
    ("files.list", Effect::Read),
    ("files.read", Effect::Read),
    ("files.write", Effect::Write),
    ("files.search", Effect::Read),
    ("files.versions", Effect::Read),
    ("files.move", Effect::Write),
    ("files.remove", Effect::Write),
    ("documents.text", Effect::Read),
    ("documents.make", Effect::Write),
    ("browser.open", Effect::Act),
    ("browser.read", Effect::Read),
    ("browser.reader", Effect::Read),
    ("browser.snapshot", Effect::Read),
    ("browser.screenshot", Effect::Read),
    ("content.generate", Effect::Write),
    ("consent.record", Effect::Write),
    ("consent.check", Effect::Read),
    ("consent.history", Effect::Read),
    ("suppression.add", Effect::Write),
    ("suppression.check", Effect::Read),
    ("suppression.list", Effect::Read),
    ("suppression.remove", Effect::Admin),
    ("outreach.preflight", Effect::Read),
    ("outreach.start", Effect::Write),
    ("outreach.approve", Effect::Write),
    ("outreach.revise", Effect::Write),
    ("outreach.skip", Effect::Write),
    ("outreach.stop", Effect::Write),
    ("outreach.pause", Effect::Write),
    ("outreach.resume", Effect::Write),
    ("outreach.get", Effect::Read),
    ("outreach.about", Effect::Read),
    ("outreach.list", Effect::Read),
    ("outreach.health", Effect::Read),
    ("outreach.limits_save", Effect::Admin),
    ("outreach.classify_reply", Effect::Read),
];

/// Verbs that, on a connector tool, reach the outside world.
const SENDING: &[&str] =
    &["send", "reply", "forward", "post", "publish", "book", "invite", "share", "submit", "issue"];
const SPENDING: &[&str] = &["pay", "charge", "buy", "purchase", "order", "transfer"];

#[derive(Debug, Clone, PartialEq)]
pub enum Resolved {
    /// Registered in this engine.
    Registered(Effect),
    /// In the contract, owned by a module this engine does not have.
    NotInstalled { module: &'static str, effect: Effect },
    /// A tool of a connector the playbook declares.
    Connector { connector: String, effect: Effect },
    /// Unknown.
    Unknown { hint: Option<String> },
}

pub fn module_of(name: &str) -> Option<&'static str> {
    let area = name.split('.').next()?;
    OWNERS.iter().find(|(p, _)| *p == area).map(|x| x.1)
}

pub fn connector_effect(tool: &str) -> Effect {
    let verb = tool.rsplit('.').next().unwrap_or("");
    if SPENDING.iter().any(|v| verb.starts_with(v)) {
        Effect::Spend
    } else if SENDING.iter().any(|v| verb.starts_with(v)) {
        Effect::Send
    } else if ["list", "get", "read", "search", "find", "fetch", "lookup"].iter().any(|v| verb.starts_with(v))
    {
        Effect::Fetch
    } else {
        Effect::Write
    }
}

/// Resolve a concrete tool name (not a pattern).
pub fn resolve(k: &Kernel, name: &str, connectors: &[(String, Vec<String>)]) -> Resolved {
    if let Some(op) = k.ops().get(name) {
        return Resolved::Registered(op.spec.effect);
    }
    if let Some((_, e)) = CONTRACT.iter().find(|(n, _)| *n == name) {
        let module = module_of(name).unwrap_or("unknown");
        // Left out of the checking engine on purpose, so nothing a scenario does can reach the
        // world. The assembly has them, and tests/contract.rs holds this list to it.
        if LEFT_OUT.contains(&module) {
            return Resolved::Registered(*e);
        }
        return Resolved::NotInstalled { module, effect: *e };
    }
    let area = name.split('.').next().unwrap_or("");
    if let Some((c, tools)) = connectors.iter().find(|(c, _)| c == area) {
        if tools.iter().any(|t| t == name) {
            return Resolved::Connector { connector: c.clone(), effect: connector_effect(name) };
        }
        return Resolved::Unknown {
            hint: Some(format!("Add {name} to the tools of connector {c} in connectors.yaml.")),
        };
    }
    let hint = k
        .ops()
        .iter()
        .map(|o| o.spec.name.clone())
        .chain(CONTRACT.iter().map(|c| c.0.to_string()))
        .find(|n| close(n, name))
        .map(|n| format!("Did you mean {n}?"));
    Resolved::Unknown { hint }
}

/// Whether a pattern such as `objects.*` names anything real or planned.
pub fn pattern_known(k: &Kernel, pattern: &str) -> bool {
    match pattern.strip_suffix(".*") {
        Some(area) => {
            OWNERS.iter().any(|(p, _)| *p == area)
                || k.ops().iter().any(|o| o.spec.name.starts_with(&format!("{area}.")))
        }
        None => false,
    }
}

fn close(a: &str, b: &str) -> bool {
    if a == b || a.split('.').next() != b.split('.').next() {
        return false;
    }
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut d = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in d[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let c = usize::from(a[i - 1] != b[j - 1]);
            d[i][j] = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + c);
        }
    }
    d[a.len()][b.len()] <= 2
}
