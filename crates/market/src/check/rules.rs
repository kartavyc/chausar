//! Static checks: every section's shape, every reference inside the playbook, every tool against
//! the engine, every expression and template parsed, and the depth a real business needs.

use super::tools::{self, Resolved};
use crate::expr;
use crate::format::*;
use crate::job_search_fee;
use crate::lint::{self, Hit};
use crate::report::{Level, Report, locate};
use crate::runtime;
use crate::template::Template;
use chausar_kernel::{Effect, Kernel};
use std::collections::{BTreeMap, BTreeSet};

pub mod runs;

// The fee operations have a fixed template and update target. Count those effects
// only for an actual tool step in the one playbook the operations accept.
fn uses_job_search_tool(pb: &Playbook, tool: &str) -> bool {
    pb.manifest.id == job_search_fee::PLAYBOOK
        && pb
            .workflows
            .iter()
            .flat_map(|w| &w.definition.nodes)
            .any(|n| n.kind == "tool" && n.config.get("tool").and_then(|v| v.as_str()) == Some(tool))
}

pub struct Ctx<'a> {
    pub pb: &'a Playbook,
    pub k: &'a Kernel,
    pub r: &'a mut Report,
    /// What each workflow step's call really does, by `workflow:node`, asked of the engine.
    pub effects: &'a BTreeMap<String, chausar_kernel::Effect>,
}

const ID: fn(&str) -> bool = |s| {
    !s.is_empty()
        && s.len() <= 64
        && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
        && s.chars().next().is_some_and(|c| c.is_ascii_lowercase())
};

impl Ctx<'_> {
    fn line(&self, file: &str, path: &str) -> Option<usize> {
        self.pb.files.get(file).and_then(|t| locate(t, path))
    }
    fn err(
        &mut self,
        code: &str,
        file: &str,
        path: &str,
        msg: impl Into<String>,
    ) -> &mut crate::report::Problem {
        let line = self.line(file, path);
        self.r.push(Level::Error, code, file, line, path, msg)
    }
    fn warn(
        &mut self,
        code: &str,
        file: &str,
        path: &str,
        msg: impl Into<String>,
    ) -> &mut crate::report::Problem {
        let line = self.line(file, path);
        self.r.push(Level::Warning, code, file, line, path, msg)
    }
    fn blocked(
        &mut self,
        code: &str,
        file: &str,
        path: &str,
        msg: impl Into<String>,
    ) -> &mut crate::report::Problem {
        let line = self.line(file, path);
        self.r.push(Level::Blocked, code, file, line, path, msg)
    }
    fn lint(&mut self, file: &str, path: &str, hits: Vec<Hit>) {
        for h in hits {
            let base = self.line(file, path).unwrap_or(1);
            let line = if path.is_empty() { h.line } else { base + h.line - 1 };
            let code = match h.rule {
                lint::Rule::Price => "states_price",
                lint::Rule::Promise => "makes_promise",
                lint::Rule::Secret => "contains_secret",
            };
            self.r.push(Level::Error, code, file, Some(line), path, lint::explain(&h));
        }
    }
    fn unique<'b>(&mut self, file: &str, list: &str, ids: impl Iterator<Item = &'b str>) {
        let mut seen = BTreeSet::new();
        for (i, id) in ids.enumerate() {
            if !ID(id) {
                self.err("bad_id", file, &format!("{list}.{i}.id"), format!("\"{id}\" is not a valid id: lowercase letters, digits, - and _ only, starting with a letter."));
            }
            if !seen.insert(id.to_string()) {
                self.err("duplicate_id", file, &format!("{list}.{i}"), format!("\"{id}\" is used twice."));
            }
        }
    }
    fn min(&mut self, file: &str, path: &str, have: usize, need: usize, what: &str) {
        if have < need {
            self.err(
                "too_shallow",
                file,
                path,
                format!("Only {have} {what}; a working business needs at least {need}."),
            )
            .fix("See \"What makes a playbook shallow\" in docs/guides/playbooks.md.");
        }
    }

    fn type_of(&self, name: &str) -> Option<&ObjectType> {
        self.pb.objects.types.iter().find(|t| t.name == name)
    }
    fn has_field(&self, ty: &str, field: &str) -> bool {
        self.type_of(ty).is_some_and(|t| t.fields.iter().any(|f| f.name == field))
    }
    fn agent(&self, id: &str) -> bool {
        self.pb.team.agents.iter().any(|a| a.id == id)
    }
    fn message(&self, id: &str) -> bool {
        self.pb.messages.iter().any(|m| m.meta.id == id)
    }
    fn param(&self, id: &str) -> Option<&Parameter> {
        self.pb.manifest.parameters.iter().find(|p| p.id == id)
    }
    fn connectors(&self) -> Vec<(String, Vec<String>)> {
        self.pb.connectors.connectors.iter().map(|c| (c.id.clone(), c.tools.clone())).collect()
    }

    /// Names a rule about a record of `ty` may read: its fields, the answers, its stage, today,
    /// what outreach has sent about it, and each related record's fields and stage under the
    /// relation's name. The live operations and scenarios give exactly these.
    fn record_roots(&self, ty: &str) -> Vec<(&'static str, Option<Vec<String>>)> {
        let names = self.field_names(ty).unwrap_or_default();
        let mut out: Vec<(&'static str, Option<Vec<String>>)> = vec![
            ("fields", Some(names)),
            ("params", self.param_names()),
            ("state", None),
            ("today", None),
            ("now", None),
            ("timezone", None),
            ("currency", None),
            (
                "outreach",
                Some(["sent", "last_sent_on", "waiting", "replied", "stopped"].map(String::from).to_vec()),
            ),
            // The connected accounts the owner marked as this record's, such as a client's mailbox.
            ("mailboxes", None),
        ];
        if let Some(t) = self.pb.objects.types.iter().find(|t| t.name == ty) {
            for f in t.fields.iter().filter(|f| f.kind == "relation") {
                let mut theirs = f.to.as_deref().and_then(|to| self.field_names(to)).unwrap_or_default();
                theirs.push("state".into());
                // Leaked once per relation, for the life of the check.
                out.push((Box::leak(f.name.clone().into_boxed_str()), Some(theirs)));
            }
        }
        out
    }
    /// Parse an expression and check every name it reads. `roots` maps a root name to the names
    /// allowed under it (`None` means anything).
    fn expr(&mut self, file: &str, path: &str, src: &str, roots: &[(&str, Option<Vec<String>>)]) {
        let e = match expr::parse(src) {
            Ok(e) => e,
            Err(m) => {
                self.err("bad_expression", file, path, format!("\"{src}\": {m}"))
                    .fix("Expressions use names like fields.x, numbers, \"text\", and/or/not, comparisons and the functions in the guide.");
                return;
            }
        };
        for p in expr::paths(&e) {
            let mut parts = p.splitn(3, '.');
            let root = parts.next().unwrap_or("");
            let name = parts.next();
            match roots.iter().find(|(r, _)| *r == root) {
                None => {
                    let allowed: Vec<&str> = roots.iter().map(|r| r.0).collect();
                    self.err(
                        "unknown_name",
                        file,
                        path,
                        format!("\"{p}\" is not available here. Use one of: {}.", allowed.join(", ")),
                    );
                }
                Some((_, Some(names))) => {
                    if let Some(n) = name
                        && !names.iter().any(|x| x == n)
                    {
                        self.err("unknown_name", file, path, format!("\"{p}\": there is no {root}.{n}."));
                    }
                }
                Some((_, None)) => {}
            }
        }
    }
    fn field_names(&self, ty: &str) -> Option<Vec<String>> {
        self.type_of(ty).map(|t| t.fields.iter().map(|f| f.name.clone()).collect())
    }
    fn param_names(&self) -> Option<Vec<String>> {
        Some(self.pb.manifest.parameters.iter().map(|p| p.id.clone()).collect())
    }

    /// A tool used by an agent, workflow, permission or research step.
    fn tool(&mut self, file: &str, path: &str, name: &str) -> Option<Effect> {
        if name.ends_with(".*") {
            if !tools::pattern_known(self.k, name)
                && !self.connectors().iter().any(|(c, _)| format!("{c}.*") == name)
            {
                self.err("unknown_tool", file, path, format!("\"{name}\" does not match any area of tools."));
            }
            return None;
        }
        match tools::resolve(self.k, name, &self.connectors()) {
            Resolved::Registered(e) => Some(e),
            Resolved::NotInstalled { module, effect } => {
                self.blocked("module_missing", file, path, format!("{name} belongs to the {module} module, which this engine does not have yet; it could not be checked."))
                    .fix(format!("Run the check again on an engine with the {module} module."));
                Some(effect)
            }
            Resolved::Connector { effect, .. } => Some(effect),
            Resolved::Unknown { hint } => {
                let p = self.err("unknown_tool", file, path, format!("There is no tool called \"{name}\"."));
                p.fix(hint.unwrap_or_else(|| "Use a registered operation, or declare the connector and its tools in connectors.yaml.".into()));
                None
            }
        }
    }
}

/// How a prospect is told they can stop hearing from us.
static OPT_OUT: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"(?i)unsubscribe|reply\W{0,3}stop\b").expect("opt-out pattern")
});

/// A playbook that contacts people outside the business goes through outreach (consent,
/// suppression, limits, per-text approval), not through inbox.send in a loop.
fn outreach(c: &mut Ctx) {
    let contacts =
        c.pb.messages
            .iter()
            .any(|m| matches!(m.meta.audience, Audience::Prospect | Audience::ClientCustomer));
    if !contacts {
        return;
    }
    for (i, a) in c.pb.team.agents.clone().iter().enumerate() {
        for (j, t) in a.tools.iter().enumerate() {
            if t == "inbox.send" || t == "inbox.*" {
                c.err("send_without_outreach", "team.yaml", &format!("agents.{i}.tools.{j}"), format!("{} contacts people outside the business with {t}.", a.name))
                    .fix("Use outreach.start and outreach.approve: they check consent, do-not-contact lists and limits, and send only text the owner saw.");
            }
        }
    }
    for w in c.pb.workflows.clone() {
        for (i, n) in w.definition.nodes.iter().enumerate() {
            if n.config.get("tool").and_then(|v| v.as_str()) == Some("inbox.send") {
                c.err("send_without_outreach", &format!("workflows/{}.json", w.id), &format!("definition.nodes.{i}"), "Messages to prospects or a client's customers go through outreach.start, not inbox.send.");
            }
        }
    }
    let uses = serde_json::to_string(&(&c.pb.team, &c.pb.workflows)).unwrap_or_default();
    if !uses.contains("outreach.") {
        c.r.push(Level::Error, "send_without_outreach", "team.yaml", None, "", "The playbook writes to prospects or a client's customers, but nothing uses outreach.*. Sequences, consent and do-not-contact checks belong there.");
    }
}

pub fn run(c: &mut Ctx) {
    outreach(c);
    approvals(c);
    filled(c);
    manifest(c);
    business(c);
    objects(c);
    sales(c);
    team(c);
    connectors(c);
    routines(c);
    workflows(c);
    delivery(c);
    billing(c);
    measure(c);
    messages(c);
    samples(c);
    tests(c);
    runs::run(c);
}

/// Approving is a person's act: no permission, agent or routine may hold an approve operation.
fn approvals(c: &mut Ctx) {
    let perms = c.pb.manifest.permissions.clone();
    for (i, p) in perms.iter().enumerate() {
        if p.rule != crate::format::PermissionRule::Deny {
            for t in p.tools.iter().filter(|t| is_approval(t)) {
                c.err(
                    "approve_by_machine",
                    "playbook.yaml",
                    &format!("permissions.{i}.tools"),
                    format!(
                        "{} lets agents or workflows use {t}. Approval is a person's act; take it out.",
                        p.id
                    ),
                );
            }
        }
    }
    let agents = c.pb.team.agents.clone();
    for (i, a) in agents.iter().enumerate() {
        for t in a.tools.iter().filter(|t| is_approval(t)) {
            c.err(
                "approve_by_machine",
                "team.yaml",
                &format!("agents.{i}.tools"),
                format!("{} has {t}. Agents prepare; the owner approves.", a.name),
            );
        }
    }
}

fn manifest(c: &mut Ctx) {
    let f = "playbook.yaml";
    let m = c.pb.manifest.clone();
    if m.format != FORMAT {
        c.err("format", f, "format", format!("This engine reads format {FORMAT}, not {}.", m.format));
    }
    if !ID(&m.id) {
        c.err("bad_id", f, "id", "The id uses lowercase letters, digits and dashes.");
    }
    if semver::Version::parse(&m.version).is_err() {
        c.err("bad_version", f, "version", format!("\"{}\" is not a version like 1.0.0.", m.version));
    }
    match semver::VersionReq::parse(&m.requires.engine) {
        Err(_) => {
            c.err(
                "bad_requirement",
                f,
                "requires.engine",
                format!("\"{}\" is not a version requirement like >=0.1.", m.requires.engine),
            );
        }
        Ok(req) => {
            let here = semver::Version::parse(env!("CARGO_PKG_VERSION")).expect("crate version");
            if !req.matches(&here) {
                c.err(
                    "incompatible",
                    f,
                    "requires.engine",
                    format!("It needs engine {} but this is {here}.", m.requires.engine),
                );
            }
        }
    }
    for (i, module) in m.requires.modules.iter().enumerate() {
        if !tools::OWNERS.iter().any(|(_, o)| o == module) {
            c.err(
                "unknown_module",
                f,
                &format!("requires.modules.{i}"),
                format!("There is no module called {module}."),
            );
        }
    }
    if m.summary.len() > 240 {
        c.warn("long_summary", f, "summary", "Keep the summary to one sentence.");
    }
    c.lint(f, "summary", lint::customer_text(&m.summary));
    c.unique(f, "parameters", m.parameters.iter().map(|p| p.id.as_str()));
    for (i, p) in m.parameters.iter().enumerate() {
        let at = format!("parameters.{i}");
        if matches!(p.kind, ParamKind::Money | ParamKind::Percent) && p.default.is_some() {
            c.err(
                "priced_default",
                f,
                &format!("{at}.default"),
                format!(
                    "{} has a default. Prices and shares are set by the owner, never by the playbook.",
                    p.id
                ),
            );
        }
        if p.kind == ParamKind::Select && p.options.len() < 2 {
            c.err("select_options", f, &format!("{at}.options"), "A choice needs at least two options.");
        }
        if p.required && p.sample.is_none() && p.default.is_none() {
            c.err(
                "needs_sample",
                f,
                &at,
                format!("{} needs a sample answer so the validator can run the playbook.", p.id),
            );
        }
        if let Some(s) = &p.sample
            && matches!(
                p.kind,
                ParamKind::Money
                    | ParamKind::Number
                    | ParamKind::Integer
                    | ParamKind::Percent
                    | ParamKind::Hours
            )
            && runtime::number(s).is_none()
        {
            c.err(
                "bad_sample",
                f,
                &format!("{at}.sample"),
                format!("The sample for {} is not a number.", p.id),
            );
        }
    }
    c.unique(f, "permissions", m.permissions.iter().map(|p| p.id.as_str()));
    for (i, p) in m.permissions.iter().enumerate() {
        let at = format!("permissions.{i}");
        for (j, a) in p.agents.iter().enumerate() {
            if !c.agent(a) {
                c.err(
                    "unknown_agent",
                    f,
                    &format!("{at}.agents.{j}"),
                    format!("There is no agent {a} in team.yaml."),
                );
            }
        }
        let mut external = p.effects.iter().any(|e| e.leaves_chausar());
        for (j, t) in p.tools.iter().enumerate() {
            if let Some(e) = c.tool(f, &format!("{at}.tools.{j}"), t) {
                external |= e.leaves_chausar();
            }
        }
        let _ = external;
        if p.why.len() < 20 {
            c.err(
                "unexplained_permission",
                f,
                &format!("{at}.why"),
                "Say why the business needs this, in a sentence the owner can judge.",
            );
        }
    }
    // What a playbook may never ask for, in the same words installing refuses it with.
    for (file, path, msg) in crate::install::grants::problems(c.k, c.pb) {
        c.err("grant_refused", &file, &path, msg).fix(
            "Installing refuses this. Narrow it to named tools and named agents, with limits the owner sets.",
        );
    }
    c.unique(f, "sources", m.sources.iter().map(|s| s.id.as_str()));
    let today = today();
    for (i, s) in m.sources.iter().enumerate() {
        if s.url.is_none() {
            c.warn(
                "source_url",
                f,
                &format!("sources.{i}"),
                format!("Source {} has no address; say where a reader can find it.", s.id),
            );
        }
        if let Some(d) = &s.review_by
            && d.as_str() < today.as_str()
        {
            c.warn(
                "stale_source",
                f,
                &format!("sources.{i}.review_by"),
                format!("Source {} was due for review on {d}.", s.id),
            )
            .fix("Read it again, update what depends on it, and move review_by forward.");
        }
    }
    c.min(f, "sources", m.sources.len(), 3, "sources");
}

fn today() -> String {
    let days = chausar_kernel::Clock::System.now() / 86_400_000;
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

fn business(c: &mut Ctx) {
    let f = "business.yaml";
    let b = c.pb.business.clone();
    c.min(f, "customer.signals", b.customer.signals.len(), 2, "customer signals");
    c.min(f, "customer.not_for", b.customer.not_for.len(), 1, "\"not for\" lines");
    c.min(f, "problem.alternatives", b.problem.alternatives.len(), 1, "alternatives");
    for (i, m) in b.outcome.measured_by.iter().enumerate() {
        if !c.pb.measure.metrics.iter().any(|x| &x.id == m) {
            c.err(
                "unknown_metric",
                f,
                &format!("outcome.measured_by.{i}"),
                format!("There is no metric {m} in measure.yaml."),
            );
        }
    }
    c.lint(f, "outcome.statement", lint::customer_text(&b.outcome.statement));
    c.lint(f, "offer", lint::customer_text(&serde_norway::to_string(&b.offer).unwrap_or_default()));
    c.lint(f, "problem", lint::internal_text(&serde_norway::to_string(&b.problem).unwrap_or_default()));
    c.min(f, "offer.deliverables", b.offer.deliverables.len(), 2, "deliverables");
    c.min(f, "offer.excludes", b.offer.excludes.len(), 1, "exclusions");
    c.unique(f, "pricing.components", b.pricing.components.iter().map(|p| p.id.as_str()));
    for (i, p) in b.pricing.components.iter().enumerate() {
        let at = format!("pricing.components.{i}.price");
        match c.param(&p.price).map(|x| (x.kind, x.default.is_some())) {
            None => {
                c.err(
                    "unknown_parameter",
                    f,
                    &at,
                    format!("There is no parameter {} in playbook.yaml.", p.price),
                );
            }
            Some((k, _)) if !matches!(k, ParamKind::Money | ParamKind::Percent) => {
                c.err("price_kind", f, &at, format!("{} must be a money or percent parameter.", p.price));
            }
            _ => {}
        }
        if p.kind == PriceKind::PerUnit && p.unit.is_none() {
            c.err("price_unit", f, &format!("pricing.components.{i}"), "Say what one unit is.");
        }
        if let Some(pm) = &p.part_month {
            let at = format!("pricing.components.{i}.part_month");
            let ok = c.param(pm).is_some_and(|x| {
                x.kind == ParamKind::Select
                    && x.options.iter().any(|o| o == "full")
                    && x.options.iter().any(|o| o == "by_days")
                    && x.options.len() == 2
            });
            if p.kind != PriceKind::Recurring {
                c.err(
                    "part_month",
                    f,
                    &at,
                    format!("{} is not a monthly price, so it has no part months.", p.label),
                );
            } else if !ok {
                c.err("part_month", f, &at, format!("{pm} must be a select question with the options full and by_days."))
                    .fix("Ask the owner how a month a client starts or leaves partway through is charged: options [full, by_days].");
            }
        } else if p.kind == PriceKind::Recurring {
            c.err(
                "part_month",
                f,
                &format!("pricing.components.{i}"),
                format!("{}: say how a month a client starts or leaves partway through is charged.", p.label),
            )
            .fix("Add part_month naming a select question with the options full and by_days, and say the answer in the proposal.");
        }
    }
    c.lint(f, "pricing", lint::internal_text(&serde_norway::to_string(&b.pricing).unwrap_or_default()));
    // Economics.
    let e = &b.economics;
    c.min(f, "economics.assumptions", e.assumptions.len(), 4, "assumptions");
    c.min(f, "economics.formulas", e.formulas.len(), 3, "formulas");
    c.unique(f, "economics.assumptions", e.assumptions.iter().map(|a| a.id.as_str()));
    c.unique(f, "economics.formulas", e.formulas.iter().map(|a| a.id.as_str()));
    let sources: BTreeSet<String> = c.pb.manifest.sources.iter().map(|s| s.id.clone()).collect();
    for (i, a) in e.assumptions.iter().enumerate() {
        let at = format!("economics.assumptions.{i}");
        if runtime::number(&a.value).is_none() {
            c.err("bad_assumption", f, &format!("{at}.value"), format!("{} must be a plain number.", a.id));
        }
        if a.source == "estimate" {
            if a.note.as_deref().is_none_or(|n| n.len() < 15) {
                c.err(
                    "unexplained_estimate",
                    f,
                    &at,
                    format!(
                        "{} is an estimate: explain in note how it was estimated and how to check it.",
                        a.id
                    ),
                );
            }
        } else if !sources.contains(&a.source) {
            c.err(
                "unknown_source",
                f,
                &format!("{at}.source"),
                format!("There is no source {} in playbook.yaml.", a.source),
            );
        }
    }
    let assumptions: Vec<String> = e.assumptions.iter().map(|a| a.id.clone()).collect();
    let mut earlier: Vec<String> = Vec::new();
    for (i, x) in e.formulas.iter().enumerate() {
        c.expr(
            f,
            &format!("economics.formulas.{i}.expr"),
            &x.expr,
            &[("a", Some(assumptions.clone())), ("params", c.param_names()), ("f", Some(earlier.clone()))],
        );
        earlier.push(x.id.clone());
    }
    let params = runtime::sample_answers(c.pb, &BTreeMap::new());
    for (i, line) in runtime::economics(c.pb, &params).into_iter().enumerate() {
        if let Some(p) = line.problem {
            c.err(
                "formula_fails",
                f,
                &format!("economics.formulas.{i}.expr"),
                format!("{} cannot be computed with the sample answers: {p}", line.id),
            );
        }
    }
    // Limits.
    c.min(f, "limits", b.limits.len(), 2, "industry limits");
    c.unique(f, "limits", b.limits.iter().map(|l| l.id.as_str()));
    for (i, l) in b.limits.iter().enumerate() {
        for (j, s) in l.sources.iter().enumerate() {
            if !sources.contains(s) {
                c.err(
                    "unknown_source",
                    f,
                    &format!("limits.{i}.sources.{j}"),
                    format!("There is no source {s}."),
                );
            }
        }
        if l.sources.is_empty() && l.kind != LimitKind::Ethics {
            c.err(
                "unsourced_limit",
                f,
                &format!("limits.{i}"),
                "A legal, tax, platform or privacy rule needs a source.",
            );
        }
        for (j, k) in l.enforced_by.iter().enumerate() {
            if !c.pb.delivery.checks.iter().any(|x| &x.id == k) {
                c.err(
                    "unknown_check",
                    f,
                    &format!("limits.{i}.enforced_by.{j}"),
                    format!("There is no check {k} in delivery.yaml."),
                );
            }
        }
    }
}

const BUILTIN_TYPES: &[&str] = &[
    "person",
    "organisation",
    "lead",
    "customer",
    "opportunity",
    "service",
    "offer",
    "project",
    "deliverable",
    "contract",
    "order",
    "appointment",
    "expense",
    "invoice",
    "payment",
    "consent",
    "evidence",
    "commitment",
    "note",
];

fn objects(c: &mut Ctx) {
    let f = "objects.yaml";
    let types = c.pb.objects.types.clone();
    c.min(f, "types", types.len(), 2, "object types");
    let mut seen = BTreeSet::new();
    for (i, t) in types.iter().enumerate() {
        let at = format!("types.{i}");
        if !ID(&t.name) || t.name.contains('-') {
            c.err(
                "bad_id",
                f,
                &format!("{at}.name"),
                "Type names use lowercase letters, digits and underscores.",
            );
        }
        if BUILTIN_TYPES.contains(&t.name.as_str()) {
            c.err("builtin_type", f, &format!("{at}.name"), format!("{} is a built-in type. Give the playbook's type its own name, such as a short prefix plus the noun.", t.name));
        }
        if !seen.insert(t.name.clone()) {
            c.err("duplicate_id", f, &at, format!("Type {} is defined twice.", t.name));
        }
        let mut names = BTreeSet::new();
        for (j, fl) in t.fields.iter().enumerate() {
            let fat = format!("{at}.fields.{j}");
            if !names.insert(fl.name.clone()) {
                c.err("duplicate_id", f, &fat, format!("Field {} appears twice.", fl.name));
            }
            if !FIELD_KINDS.contains(&fl.kind.as_str()) {
                c.err(
                    "field_kind",
                    f,
                    &format!("{fat}.kind"),
                    format!("{} is not a field kind. Use one of: {}.", fl.kind, FIELD_KINDS.join(", ")),
                );
            }
            if (fl.kind == "select" || fl.kind == "multi_select") && fl.options.is_empty() {
                c.err("select_options", f, &format!("{fat}.options"), "A choice field needs options.");
            }
            if fl.kind == "relation" {
                match &fl.to {
                    None => {
                        c.err(
                            "relation_target",
                            f,
                            &fat,
                            "A relation says which type it points at with `to`.",
                        );
                    }
                    Some(to)
                        if !types.iter().any(|x| &x.name == to) && !BUILTIN_TYPES.contains(&to.as_str()) =>
                    {
                        c.err("relation_target", f, &format!("{fat}.to"), format!("There is no type {to}."));
                    }
                    _ => {}
                }
            }
            if fl.kind == "computed" && fl.expr.is_none() {
                c.err("computed_expr", f, &fat, "A computed field needs expr.");
            }
        }
        for (j, fl) in t.fields.iter().enumerate() {
            if let Some(e) = &fl.expr {
                c.expr(
                    f,
                    &format!("{at}.fields.{j}.expr"),
                    e,
                    &[("fields", Some(names.iter().cloned().collect()))],
                );
            }
        }
        if !names.contains(&t.title_field) {
            c.err(
                "title_field",
                f,
                &format!("{at}.title_field"),
                format!("{} is not one of its fields.", t.title_field),
            );
        }
        if let Some(s) = &t.states {
            let info = chausar_kernel::machine::MachineInfo {
                name: t.name.clone(),
                table: t.name.clone(),
                states: s
                    .states
                    .iter()
                    .map(|x| chausar_kernel::machine::StateInfo {
                        name: x.name.clone(),
                        terminal: x.terminal,
                        explain: x.explain.clone(),
                    })
                    .collect(),
                events: s
                    .transitions
                    .iter()
                    .map(|x| x.event.clone())
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect(),
                transitions: s
                    .transitions
                    .iter()
                    .map(|x| (x.from.clone(), x.event.clone(), x.to.clone()))
                    .collect(),
            };
            for p in info.audit() {
                c.err("state_machine", f, &format!("{at}.states"), p);
            }
            let states: BTreeSet<&str> = s.states.iter().map(|x| x.name.as_str()).collect();
            for (j, tr) in s.transitions.iter().enumerate() {
                let tat = format!("{at}.states.transitions.{j}");
                for end in [&tr.from, &tr.to] {
                    if !states.contains(end.as_str()) {
                        c.err("unknown_state", f, &tat, format!("{end} is not one of {}'s states.", t.name));
                    }
                }
                if let Some(g) = &tr.guard {
                    c.expr(f, &format!("{tat}.guard"), g, &c.record_roots(&t.name));
                }
                for b in &tr.by {
                    if !["owner", "agent", "client", "system"].contains(&b.as_str()) {
                        c.err("bad_actor", f, &tat, format!("{b} is not owner, agent, client or system."));
                    }
                }
            }
        }
    }
    if !types.iter().any(|t| t.states.is_some()) {
        c.err(
            "too_shallow",
            f,
            "types",
            "No type has states. A business moves work through stages; give the main ones a state machine.",
        );
    }
}

fn type_field(c: &mut Ctx, file: &str, path: &str, tf: &str) {
    match tf.split_once('.') {
        Some((t, fl)) if c.type_of(t).is_some() => {
            if !c.has_field(t, fl) {
                c.err("unknown_field", file, path, format!("{t} has no field {fl}."));
            }
        }
        Some((t, _)) => {
            c.err("unknown_type", file, path, format!("There is no type {t} in objects.yaml."));
        }
        None => {
            c.err("unknown_field", file, path, format!("Write \"{tf}\" as type.field."));
        }
    }
}

fn sales(c: &mut Ctx) {
    let f = "sales.yaml";
    let s = c.pb.sales.clone();
    c.min(f, "channels", s.channels.len(), 2, "acquisition channels");
    c.unique(f, "channels", s.channels.iter().map(|x| x.id.as_str()));
    let declared: Vec<String> = c.pb.connectors.connectors.iter().map(|x| x.id.clone()).collect();
    for (i, ch) in s.channels.iter().enumerate() {
        for (j, n) in ch.needs.iter().enumerate() {
            if !declared.contains(n) {
                c.err(
                    "unknown_connector",
                    f,
                    &format!("channels.{i}.needs.{j}"),
                    format!("{n} is not declared in connectors.yaml."),
                );
            }
        }
        for (j, m) in ch.messages.iter().enumerate() {
            if !c.message(m) {
                c.err(
                    "unknown_message",
                    f,
                    &format!("channels.{i}.messages.{j}"),
                    format!("There is no message {m}."),
                );
            }
        }
        c.min(f, &format!("channels.{i}.limits"), ch.limits.len(), 1, "limits on this channel");
    }
    c.min(f, "research", s.research.len(), 3, "prospect research steps");
    for (i, r) in s.research.iter().enumerate() {
        for (j, tf) in r.fills.iter().enumerate() {
            type_field(c, f, &format!("research.{i}.fills.{j}"), tf);
        }
        for (j, t) in r.tools.iter().enumerate() {
            c.tool(f, &format!("research.{i}.tools.{j}"), t);
        }
    }
    let q = &s.qualification;
    match c.field_names(&q.object_type) {
        None => {
            c.err("unknown_type", f, "qualification.type", format!("There is no type {}.", q.object_type));
        }
        Some(_) => {
            for (list, rules) in [("rules", &q.rules), ("disqualify", &q.disqualify)] {
                for (i, rl) in rules.iter().enumerate() {
                    c.expr(
                        f,
                        &format!("qualification.{list}.{i}.when"),
                        &rl.when,
                        &c.record_roots(&q.object_type),
                    );
                }
            }
        }
    }
    c.min(f, "qualification.rules", q.rules.len(), 3, "qualification rules");
    c.min(f, "qualification.disqualify", q.disqualify.len(), 1, "disqualifying rules");
    if q.tiers.windows(2).any(|w| w[0].min <= w[1].min) {
        c.err("tier_order", f, "qualification.tiers", "List tiers from the highest minimum to the lowest.");
    }
    c.min(f, "process", s.process.len(), 3, "sales stages");
    for (i, st) in s.process.iter().enumerate() {
        let at = format!("process.{i}");
        match st.state.split_once('.') {
            Some((t, state)) => match c.type_of(t).map(|x| x.states.clone()) {
                None => {
                    c.err("unknown_type", f, &format!("{at}.state"), format!("There is no type {t}."));
                }
                Some(None) => {
                    c.err("unknown_state", f, &format!("{at}.state"), format!("{t} has no states."));
                }
                Some(Some(ss)) if !ss.states.iter().any(|x| x.name == state) => {
                    c.err("unknown_state", f, &format!("{at}.state"), format!("{t} has no state {state}."));
                }
                _ => {}
            },
            None => {
                c.err("unknown_state", f, &format!("{at}.state"), "Write the state as type.state.");
            }
        }
        if !c.agent(&st.owner) && !["owner", "prospect", "client"].contains(&st.owner.as_str()) {
            c.err(
                "unknown_agent",
                f,
                &format!("{at}.owner"),
                format!("{} is not an agent, owner, prospect or client.", st.owner),
            );
        }
        for (j, m) in st.messages.iter().enumerate() {
            if !c.message(m) {
                c.err(
                    "unknown_message",
                    f,
                    &format!("{at}.messages.{j}"),
                    format!("There is no message {m}."),
                );
            }
        }
    }
    let o = &s.onboarding;
    if !c.message(&o.message) {
        c.err("unknown_message", f, "onboarding.message", format!("There is no message {}.", o.message));
    }
    c.min(f, "onboarding.form", o.form.len(), 4, "onboarding questions");
    for (i, fl) in o.form.iter().enumerate() {
        if !c.has_field(&o.object_type, &fl.field) {
            c.err(
                "unknown_field",
                f,
                &format!("onboarding.form.{i}.field"),
                format!("{} has no field {}.", o.object_type, fl.field),
            );
        }
        if let Some(v) = &fl.valid {
            c.expr(f, &format!("onboarding.form.{i}.valid"), v, &[("value", None)]);
            if let Ok(x) = expr::run(v, &serde_json::json!({"value": fl.sample}))
                && !x.truthy()
            {
                c.err(
                    "sample_invalid",
                    f,
                    &format!("onboarding.form.{i}.sample"),
                    format!("The sample for {} does not pass its own rule.", fl.field),
                );
            }
        }
    }
    for (list, plays) in [("retention", &s.retention), ("upsell", &s.upsell)] {
        c.min(f, list, plays.len(), 1, list);
        for (i, p) in plays.iter().enumerate() {
            if let Some(m) = &p.message
                && !c.message(m)
            {
                c.err(
                    "unknown_message",
                    f,
                    &format!("{list}.{i}.message"),
                    format!("There is no message {m}."),
                );
            }
        }
    }
    c.lint(f, "", lint::internal_text(&c.pb.files["sales.yaml"]));
}

fn team(c: &mut Ctx) {
    let f = "team.yaml";
    let agents = c.pb.team.agents.clone();
    c.min(f, "agents", agents.len(), 2, "agents");
    c.unique(f, "agents", agents.iter().map(|a| a.id.as_str()));
    let skills: BTreeSet<String> = c.pb.skills.iter().map(|s| s.id.clone()).collect();
    for (i, a) in agents.iter().enumerate() {
        let at = format!("agents.{i}");
        c.min(f, &format!("{at}.responsibilities"), a.responsibilities.len(), 2, "responsibilities");
        c.min(f, &format!("{at}.never"), a.never.len(), 1, "\"never\" rules");
        if !AUTONOMY.contains(&a.autonomy.as_str()) {
            c.err(
                "autonomy",
                f,
                &format!("{at}.autonomy"),
                format!("{} is not one of {}.", a.autonomy, AUTONOMY.join(", ")),
            );
        }
        let path = if a.instructions.starts_with("instructions/") {
            a.instructions.clone()
        } else {
            format!("instructions/{}", a.instructions)
        };
        match c.pb.files.get(&path).cloned() {
            None => {
                c.err("missing_file", f, &format!("{at}.instructions"), format!("{path} does not exist."));
            }
            Some(text) => {
                if text.len() < 600 {
                    c.err("too_shallow", &path, "", "Instructions this short cannot run a role. Say how to do the work, what to check, when to stop and ask, and what good looks like.");
                }
                c.lint(&path, "", lint::internal_text(&text));
            }
        }
        for (j, t) in a.tools.iter().enumerate() {
            c.tool(f, &format!("{at}.tools.{j}"), t);
        }
        for (j, s) in a.skills.iter().enumerate() {
            if !skills.contains(s) {
                c.err(
                    "unknown_skill",
                    f,
                    &format!("{at}.skills.{j}"),
                    format!("There is no skills/{s}/SKILL.md."),
                );
            }
        }
    }
    for s in &c.pb.skills.clone() {
        let file = format!("skills/{}/SKILL.md", s.id);
        c.lint(&file, "", lint::internal_text(&c.pb.files[&file]));
        if !agents.iter().any(|a| a.skills.contains(&s.id)) {
            c.warn("unused_skill", &file, "", format!("No agent uses the skill {}.", s.id));
        }
    }
}

fn connectors(c: &mut Ctx) {
    let f = "connectors.yaml";
    let list = c.pb.connectors.connectors.clone();
    c.unique(f, "connectors", list.iter().map(|x| x.id.as_str()));
    let catalogue = c.k.ops().get("connectors.list").is_some();
    for (i, x) in list.iter().enumerate() {
        let at = format!("connectors.{i}");
        if x.manual.len() < 30 {
            c.err(
                "no_manual_path",
                f,
                &format!("{at}.manual"),
                "Say how the work gets done before this is connected, step by step.",
            );
        }
        for (j, t) in x.tools.iter().enumerate() {
            if t.split('.').next() != Some(x.id.as_str()) {
                c.err(
                    "connector_tool",
                    f,
                    &format!("{at}.tools.{j}"),
                    format!("{t} does not start with {}.", x.id),
                );
            }
        }
        if !catalogue {
            c.blocked("module_missing", f, &at, format!("Whether \"{}\" is in the connector catalogue could not be checked: the connect module is not in this engine.", x.id));
        }
    }
}

fn routines(c: &mut Ctx) {
    let f = "routines.yaml";
    let list = c.pb.routines.routines.clone();
    c.unique(f, "routines", list.iter().map(|x| x.id.as_str()));
    for (i, r) in list.iter().enumerate() {
        let at = format!("routines.{i}");
        let s = &r.schedule;
        let other = ["cron", "every", "at", "weekly", "working_days", "daily", "monthly"]
            .iter()
            .any(|k| s.get(*k).is_some());
        if s.get("crons").is_some() == other {
            c.err(
                "schedule",
                f,
                &format!("{at}.schedule"),
                "Choose crons on its own, or use cron, every, at, weekly, working_days, daily or monthly.",
            );
        }
        let d = &r.action;
        if let Some(a) = d.get("agent").and_then(|v| v.as_str()) {
            if !c.agent(a) {
                c.err("unknown_agent", f, &format!("{at}.do"), format!("There is no agent {a}."));
            }
            if d.get("prompt").and_then(|v| v.as_str()).is_none_or(|p| p.len() < 20) {
                c.err(
                    "routine_prompt",
                    f,
                    &format!("{at}.do"),
                    "Tell the agent what to do in a full sentence.",
                );
            }
        } else if let Some(w) = d.get("workflow").and_then(|v| v.as_str()) {
            if !c.pb.workflows.iter().any(|x| x.id == w) {
                c.err("unknown_workflow", f, &format!("{at}.do"), format!("There is no workflow {w}."));
            }
        } else if let Some(op) = d.get("op").and_then(|v| v.as_str()) {
            c.tool(f, &format!("{at}.do.op"), op);
        } else {
            c.err(
                "routine_do",
                f,
                &format!("{at}.do"),
                "do names an agent with a prompt, a workflow, or an op.",
            );
        }
    }
}

/// True for operations that approve something on a person's behalf, such as outreach.approve.
pub fn is_approval(op: &str) -> bool {
    // Answering an approval or a workflow's question for a person is approving too.
    matches!(op, "approvals.answer" | "workflows.answer")
        || op.rsplit('.').next().is_some_and(|v| v == "approve" || v.starts_with("approve_"))
}

/// Market-level rules for workflows. The workflow module judges the definition itself when the
/// check installs it; these rules cover what only the playbook knows: its agents, messages and
/// checks, sending without approval, approvals by machines, unread checks and replies.
fn workflows(c: &mut Ctx) {
    let wfs = c.pb.workflows.clone();
    if wfs.is_empty() {
        c.err(
            "too_shallow",
            "workflows",
            "",
            "There are no workflows. The repeatable parts of delivery must be executable.",
        );
    }
    let mut ids = BTreeSet::new();
    for w in &wfs {
        let file =
            c.pb.files
                .keys()
                .find(|p| p.starts_with("workflows/") && c.pb.files[*p].contains(&format!("\"{}\"", w.id)))
                .cloned()
                .unwrap_or_else(|| format!("workflows/{}.json", w.id));
        if !ids.insert(w.id.clone()) {
            c.err("duplicate_id", &file, "id", format!("Workflow {} is defined twice.", w.id));
        }
        let d = &w.definition;
        let nodes: BTreeMap<String, String> =
            d.nodes.iter().map(|n| (n.id.clone(), n.kind.clone())).collect();
        let triggers: Vec<String> =
            nodes.iter().filter(|(_, k)| *k == "trigger").map(|(id, _)| id.clone()).collect();
        // Everything reachable, and what is reachable without passing a human node.
        let walk = |from: &[String], stop_at_human: bool| {
            let mut seen: BTreeSet<String> = BTreeSet::new();
            let mut stack: Vec<String> = from.to_vec();
            while let Some(n) = stack.pop() {
                if !seen.insert(n.clone()) {
                    continue;
                }
                if stop_at_human && nodes.get(&n).is_some_and(|k| k == "human") {
                    continue;
                }
                for e in d.edges.iter().filter(|e| e.from == n) {
                    stack.push(e.to.clone());
                }
            }
            seen
        };
        let ungated = walk(&triggers, true);
        let readers: Vec<(String, String, String)> = d
            .nodes
            .iter()
            .filter(|n| n.kind == "condition" || n.kind == "switch")
            .map(|n| (n.id.clone(), n.kind.clone(), n.config.to_string()))
            .collect();
        for (i, n) in d.nodes.iter().enumerate() {
            let at = format!("definition.nodes.{i}");
            if n.kind == "agent"
                && let Some(a) = n.config.get("agent_id").and_then(|v| v.as_str())
                && !c.agent(a)
            {
                c.err("unknown_agent", &file, &at, format!("There is no agent {a} in team.yaml."));
            }
            let tool = n.config.get("tool").and_then(|v| v.as_str()).map(str::to_string);
            if let Some(t) = &tool {
                c.tool(&file, &at, t);
                if is_approval(t) {
                    c.err("approve_by_machine", &file, &at, format!("{} approves on a person's behalf. Approval is a person's act: leave {t} to the owner in outreach or in the approvals list.", n.id));
                }
                // What this call really does, as written; the operation's least effect only
                // when the engine cannot judge the call before it runs.
                let effect = c.effects.get(&format!("{}:{}", w.id, n.id)).copied().or(
                    match tools::resolve(c.k, t, &c.connectors()) {
                        Resolved::Registered(e)
                        | Resolved::NotInstalled { effect: e, .. }
                        | Resolved::Connector { effect: e, .. } => Some(e),
                        Resolved::Unknown { .. } => None,
                    },
                );
                if t == "playbooks.form_apply" && ungated.contains(&n.id) {
                    c.err("ungated_form", &file, &at, format!("{} stores answers read from someone's email, but a path reaches it without the owner confirming them.", n.id))
                        .fix("Put a person's step before it on every path, with a choice to store the answers.");
                }
                if effect.is_some_and(|e| e.leaves_chausar()) && ungated.contains(&n.id) {
                    c.err("ungated_send", &file, &at, format!("{} reaches the outside world, but a path reaches it without a person's approval.", n.id))
                        .fix("Prepare it with outreach.start (approval each), or put a human node before it on every path.");
                }
                let reads_me = |r: &(String, String, String)| r.2.contains(&format!("nodes.{}.output", n.id));
                if t == "playbooks.run_check" && !readers.iter().any(reads_me) {
                    c.err("unread_check", &file, &at, format!("{} runs a check, but no condition or switch reads its result, so a failure changes nothing.", n.id))
                        .fix(format!("Add a condition on nodes.{}.output.pass and stop on no.", n.id));
                }
                if t == "outreach.classify_reply" {
                    let on_kind = readers
                        .iter()
                        .any(|r| r.1 == "switch" && r.2.contains(&format!("nodes.{}.output.kind", n.id)));
                    if !on_kind {
                        c.err("reply_kind_ignored", &file, &at, "Route replies on kind first (bounce, auto, complaint, stop, reply). Kind always wins over intent.");
                    }
                    for r in readers.iter().filter(|r| r.2.contains(&format!("nodes.{}.output.intent", n.id)))
                    {
                        let other: Vec<String> = d
                            .edges
                            .iter()
                            .filter(|e| e.from == r.0 && e.port.as_deref() == Some("other"))
                            .map(|e| e.to.clone())
                            .collect();
                        let owner =
                            walk(&other, false).iter().any(|x| nodes.get(x).is_some_and(|k| k == "human"));
                        if !owner {
                            c.err("unread_intent", &file, &at, format!("When {} cannot read a reply (intent is empty), the reply must reach the owner: draw the other way out of {} to a human step.", n.id, r.0));
                        }
                    }
                }
            }
            // References to other nodes' outputs.
            let text = n.config.to_string();
            for cap in text.split("nodes.").skip(1) {
                let id: String = cap.chars().take_while(|ch| ch.is_alphanumeric() || *ch == '_').collect();
                if !id.is_empty() && !nodes.contains_key(&id) {
                    c.err("unknown_node", &file, &at, format!("It reads nodes.{id}, which does not exist."));
                }
            }
            let input = n.config.get("input");
            let named = |k: &str| input.and_then(|i| i.get(k)).and_then(|v| v.as_str()).map(str::to_string);
            let tool = n.config.get("tool").and_then(|v| v.as_str());
            if n.kind == "tool" && tool == Some(job_search_fee::QUOTE) && !c.message(job_search_fee::MESSAGE)
            {
                c.err(
                    "unknown_message",
                    &file,
                    &at,
                    format!("There is no message {}.", job_search_fee::MESSAGE),
                );
            }
            // The bind operation's message is the incoming email ID, not a template.
            if let Some(m) = named("message")
                && !(n.kind == "tool" && tool == Some(job_search_fee::TOOL))
                && !c.message(&m)
            {
                c.err("unknown_message", &file, &at, format!("There is no message {m}."));
            }
            for m in input.and_then(|i| i.get("sequence")).and_then(|v| v.as_array()).into_iter().flatten() {
                if let Some(m) = m.as_str().filter(|m| !c.message(m)) {
                    c.err("unknown_message", &file, &at, format!("There is no message {m}."));
                }
            }
            if let Some(k) = named("check")
                && !c.pb.delivery.checks.iter().any(|x| x.id == k)
            {
                c.err("unknown_check", &file, &at, format!("There is no check {k}."));
            }
        }
    }
    if !wfs.iter().any(|w| w.definition.nodes.len() >= 5) {
        c.err(
            "too_shallow",
            "workflows",
            "",
            "No workflow has five or more steps. Model the real delivery, not a single action.",
        );
    }
}

fn delivery(c: &mut Ctx) {
    let f = "delivery.yaml";
    let d = c.pb.delivery.clone();
    c.min(f, "steps", d.steps.len(), 4, "production steps");
    c.unique(f, "steps", d.steps.iter().map(|x| x.id.as_str()));
    c.unique(f, "checks", d.checks.iter().map(|x| x.id.as_str()));
    for (i, s) in d.steps.iter().enumerate() {
        let at = format!("steps.{i}");
        if s.owner.trim().is_empty() {
            c.err("no_owner", f, &at, "Every step needs an owner: an agent id, owner or client.");
        } else if !c.agent(&s.owner) && !["owner", "client"].contains(&s.owner.as_str()) {
            c.err(
                "unknown_agent",
                f,
                &format!("{at}.owner"),
                format!("{} is not an agent, owner or client.", s.owner),
            );
        }
        if let Some(w) = &s.workflow {
            match w.split_once('#') {
                Some((wf, node)) => match c.pb.workflows.iter().find(|x| x.id == wf) {
                    None => {
                        c.err(
                            "unknown_workflow",
                            f,
                            &format!("{at}.workflow"),
                            format!("There is no workflow {wf}."),
                        );
                    }
                    Some(x) if !x.definition.nodes.iter().any(|n| n.id == node) => {
                        c.err(
                            "unknown_node",
                            f,
                            &format!("{at}.workflow"),
                            format!("{wf} has no node {node}."),
                        );
                    }
                    _ => {}
                },
                None => {
                    c.err(
                        "unknown_workflow",
                        f,
                        &format!("{at}.workflow"),
                        "Write it as workflow_id#node_id.",
                    );
                }
            }
        }
        for (j, k) in s.checks.iter().enumerate() {
            if !d.checks.iter().any(|x| &x.id == k) {
                c.err("unknown_check", f, &format!("{at}.checks.{j}"), format!("There is no check {k}."));
            }
        }
        if s.if_fails.trim().len() < 20 {
            c.err(
                "no_failure_path",
                f,
                &format!("{at}.if_fails"),
                "Say what happens when this step cannot be done: who is told and what they do.",
            );
        }
        if s.how.trim().len() < 20 {
            c.err(
                "too_shallow",
                f,
                &format!("{at}.how"),
                "Say how the step is done by hand, so the owner can do it or check it.",
            );
        }
    }
    c.min(f, "checks", d.checks.len(), 3, "quality checks");
    let rules = d.checks.iter().filter(|x| x.kind == CheckKind::Rule).count();
    c.min(f, "checks", rules, 2, "deterministic checks");
    for (i, k) in d.checks.iter().enumerate() {
        let at = format!("checks.{i}");
        match k.kind {
            CheckKind::Rule => match &k.rule {
                None => {
                    c.err("check_rule", f, &at, "A rule check needs rule.");
                }
                Some(rule) => {
                    let roots: Vec<(&str, Option<Vec<String>>)> = if k.applies_to == "message" {
                        vec![
                            ("text", None),
                            ("subject", None),
                            ("channel", None),
                            ("audience", None),
                            ("params", c.param_names()),
                            ("fields", None),
                            ("record", None),
                        ]
                    } else {
                        match c.field_names(&k.applies_to) {
                            Some(_) => {
                                let mut roots = c.record_roots(&k.applies_to);
                                if crate::final_notice::required(c.pb, &k.id)
                                    && let Some((_, Some(fields))) =
                                        roots.iter_mut().find(|(root, _)| *root == "outreach")
                                {
                                    fields.push("final_notice_confirmed".into());
                                }
                                roots
                            }
                            None => {
                                c.err(
                                    "unknown_type",
                                    f,
                                    &format!("{at}.applies_to"),
                                    format!("{} is not a type or message.", k.applies_to),
                                );
                                continue;
                            }
                        }
                    };
                    c.expr(f, &format!("{at}.rule"), rule, &roots);
                }
            },
            CheckKind::Judge => {
                if k.rubric.as_ref().is_none_or(|r| r.len() < 2) {
                    c.err("check_rubric", f, &at, "A judge check needs a rubric of at least two criteria.");
                }
            }
        }
    }
    c.min(f, "evidence", d.evidence.len(), 2, "kinds of evidence");
    for (i, e) in d.evidence.iter().enumerate() {
        for (j, s) in e.required_for.iter().enumerate() {
            if !d.steps.iter().any(|x| &x.id == s) {
                c.err(
                    "unknown_step",
                    f,
                    &format!("evidence.{i}.required_for.{j}"),
                    format!("There is no step {s}."),
                );
            }
        }
    }
    c.min(f, "exceptions", d.exceptions.len(), 4, "exceptions");
    for (i, x) in d.exceptions.iter().enumerate() {
        if !c.agent(&x.handled_by) && x.handled_by != "owner" {
            c.err(
                "unknown_agent",
                f,
                &format!("exceptions.{i}.handled_by"),
                format!("{} is not an agent or owner.", x.handled_by),
            );
        }
    }
    c.min(f, "first_delivery", d.first_delivery.len(), 4, "first-delivery steps");
    c.lint(f, "", lint::internal_text(&c.pb.files[f]));
}

fn billing(c: &mut Ctx) {
    let f = "billing.yaml";
    let b = c.pb.billing.clone();
    c.min(f, "invoices", b.invoices.len(), 1, "invoice rules");
    for (i, inv) in b.invoices.iter().enumerate() {
        let at = format!("invoices.{i}");
        let billable = ["customer", "organisation", "person", "lead"];
        let ty = inv.billed.object_type.clone();
        match &inv.billed.bill_to {
            None if !billable.contains(&ty.as_str()) => {
                c.err("bill_to", f, &format!("{at}.for"), format!("A {ty} cannot be the customer on an invoice. Say which relation field on it points at the customer, organisation, person or lead billed, with bill_to."));
            }
            Some(field) => {
                let target = c
                    .type_of(&ty)
                    .and_then(|t| t.fields.iter().find(|x| &x.name == field))
                    .and_then(|x| if x.kind == "relation" { x.to.clone() } else { None });
                if !target.as_deref().is_some_and(|t| billable.contains(&t)) {
                    c.err(
                        "bill_to",
                        f,
                        &format!("{at}.for.bill_to"),
                        format!(
                            "{ty}.{field} must be a relation to a customer, organisation, person or lead."
                        ),
                    );
                }
            }
            None => {}
        }
        for (j, comp) in inv.components.iter().enumerate() {
            if !c.pb.business.pricing.components.iter().any(|x| &x.id == comp) {
                c.err(
                    "unknown_component",
                    f,
                    &format!("{at}.components.{j}"),
                    format!("There is no pricing component {comp}."),
                );
            }
        }
        if !c.message(&inv.message) {
            c.err(
                "unknown_message",
                f,
                &format!("{at}.message"),
                format!("There is no message {}.", inv.message),
            );
        }
        let shared = inv.components.iter().any(|x| {
            c.pb.business
                .pricing
                .components
                .iter()
                .any(|p| &p.id == x && matches!(p.kind, PriceKind::Share | PriceKind::PerUnit))
        });
        match (&inv.quantity, shared) {
            (Some(q), _) => match c.pb.measure.metrics.iter().find(|m| &m.id == q) {
                None => {
                    c.err("unknown_metric", f, &format!("{at}.quantity"), format!("There is no metric {q}. A quantity is a metric, worked out in code for the client and the month."));
                }
                Some(m) => {
                    if inv.every == Every::Month && m.period.is_none() {
                        c.err(
                            "metric_not_periodic",
                            f,
                            &format!("{at}.quantity"),
                            format!("{q} has no period, so it cannot say what happened in the month billed."),
                        );
                    }
                    if m.per.is_none() {
                        c.err(
                            "metric_not_per_record",
                            f,
                            &format!("{at}.quantity"),
                            format!(
                                "{q} is not counted per {}, so every client would be billed the same.",
                                inv.billed.object_type
                            ),
                        );
                    }
                }
            },
            (None, true) => {
                c.err(
                    "no_quantity",
                    f,
                    &format!("{at}.quantity"),
                    "A share or per-unit price needs a quantity metric.",
                );
            }
            _ => {}
        }
        if c.type_of(&inv.billed.object_type).is_none() {
            c.err(
                "unknown_type",
                f,
                &format!("{at}.for.type"),
                format!("There is no type {}.", inv.billed.object_type),
            );
        }
        if let Some(r) = &inv.billed.rule {
            let mut roots = c.record_roots(&inv.billed.object_type);
            roots.push(("metrics", None));
            roots.push(("record", None));
            c.expr(f, &format!("{at}.for.if"), &r.clone(), &roots);
        }
    }
    if let Some(p) = &b.due_days
        && c.param(p).is_none()
    {
        c.err("unknown_param", f, "due_days", format!("There is no parameter {p}."));
    }
    c.lint(f, "", lint::internal_text(&c.pb.files[f]));
}

fn measure(c: &mut Ctx) {
    let f = "measure.yaml";
    let m = c.pb.measure.clone();
    c.min(f, "metrics", m.metrics.len(), 4, "metrics");
    c.unique(f, "metrics", m.metrics.iter().map(|x| x.id.as_str()));
    for (i, x) in m.metrics.iter().enumerate() {
        let at = format!("metrics.{i}");
        match (&x.query, &x.expr) {
            (Some(_), None) => {}
            (None, Some(e)) => match crate::expr::parse(e) {
                Ok(p) => {
                    for path in crate::expr::paths(&p) {
                        let ok =
                            path.strip_prefix("m.").is_some_and(|id| m.metrics.iter().any(|y| y.id == id));
                        if !ok {
                            c.err(
                                "unknown_metric",
                                f,
                                &format!("{at}.expr"),
                                format!("{path} is not a metric (write m.<metric id>)."),
                            );
                        }
                    }
                }
                Err(e) => {
                    c.err("bad_expression", f, &format!("{at}.expr"), e);
                }
            },
            _ => {
                c.err(
                    "metric_source",
                    f,
                    &at,
                    "A metric has either a query or an expr, not both and not neither.",
                );
            }
        }
        if let Some(b) = &x.bands {
            if b.labels.len() != b.edges.len() + 1 {
                c.err("bands", f, &format!("{at}.bands"), "Bands need one label more than edges.");
            }
            if x.query.is_none() {
                c.err(
                    "bands",
                    f,
                    &format!("{at}.bands"),
                    "Bands group a query's results; this metric has no query.",
                );
            }
        }
        if let Some(t) = &x.target {
            match c.param(t).map(|p| p.kind) {
                None => {
                    c.err(
                        "unknown_parameter",
                        f,
                        &format!("{at}.target"),
                        format!("There is no parameter {t}."),
                    );
                }
                Some(k) => {
                    let unit = x.unit.to_lowercase();
                    let fits = match k {
                        ParamKind::Percent => unit == "percent",
                        ParamKind::Money => {
                            unit.len() == 3 && unit.chars().all(|ch| ch.is_ascii_alphabetic())
                        }
                        ParamKind::Integer | ParamKind::Number | ParamKind::Hours => {
                            unit != "percent" && unit.len() != 3
                        }
                        _ => false,
                    };
                    if !fits {
                        c.err("target_kind", f, &format!("{at}.target"), format!("{t} is a {} answer but {} is measured in {}; a target must be in the metric's own unit.", crate::check::kind_param(k), x.id, x.unit));
                    }
                }
            }
        }
    }
    c.min(f, "dashboards", m.dashboards.len(), 1, "dashboards");
    for (i, d) in m.dashboards.iter().enumerate() {
        for (p, page) in d.pages.iter().enumerate() {
            for (w, wd) in page.widgets.iter().enumerate() {
                let at = format!("dashboards.{i}.pages.{p}.widgets.{w}");
                if !WIDGET_KINDS.contains(&wd.kind.as_str()) {
                    c.err(
                        "widget_kind",
                        f,
                        &format!("{at}.kind"),
                        format!("{} is not a widget kind.", wd.kind),
                    );
                }
                match (&wd.metric, &wd.query) {
                    (Some(mid), _) if !m.metrics.iter().any(|x| &x.id == mid) => {
                        c.err(
                            "unknown_metric",
                            f,
                            &format!("{at}.metric"),
                            format!("There is no metric {mid}."),
                        );
                    }
                    (None, Some(_)) => {}
                    (None, None) if wd.kind != "text" => {
                        c.err("widget_data", f, &at, "A widget shows a metric or a query.");
                    }
                    _ => {}
                }
            }
        }
    }
    c.min(f, "improvement", m.improvement.len(), 2, "improvement loops");
    for (i, imp) in m.improvement.iter().enumerate() {
        for (j, r) in imp.reads.iter().enumerate() {
            if !m.metrics.iter().any(|x| &x.id == r) {
                c.err(
                    "unknown_metric",
                    f,
                    &format!("improvement.{i}.reads.{j}"),
                    format!("There is no metric {r}."),
                );
            }
        }
        if !c.agent(&imp.who) && imp.who != "owner" {
            c.err(
                "unknown_agent",
                f,
                &format!("improvement.{i}.who"),
                format!("{} is not an agent or owner.", imp.who),
            );
        }
    }
}

fn messages(c: &mut Ctx) {
    let msgs = c.pb.messages.clone();
    c.min("messages", "", msgs.len(), 4, "message templates");
    let mut seen = BTreeSet::new();
    let mut used: BTreeSet<String> = BTreeSet::new();
    if uses_job_search_tool(c.pb, job_search_fee::QUOTE) {
        used.insert(job_search_fee::MESSAGE.to_owned());
    }
    let all = serde_json::to_string(&(&c.pb.sales, &c.pb.billing, &c.pb.workflows, &c.pb.tests))
        .unwrap_or_default();
    for m in &msgs {
        if !seen.insert(m.meta.id.clone()) {
            c.err("duplicate_id", &m.path, "id", format!("Message {} is defined twice.", m.meta.id));
        }
        if all.contains(&format!("\"{}\"", m.meta.id))
            || (c.pb.manifest.id == "job-search-service" && m.meta.id == crate::final_notice::MESSAGE)
        {
            used.insert(m.meta.id.clone());
        }
        let t = match Template::parse(&m.body) {
            Ok(t) => t,
            Err(e) => {
                c.r.push(
                    Level::Error,
                    "bad_template",
                    &m.path,
                    Some(m.body_line + e.line - 1),
                    "",
                    e.message,
                );
                continue;
            }
        };
        let declared: BTreeSet<String> =
            m.meta.variables.iter().map(|v| v.split('.').next().unwrap_or("").to_string()).collect();
        let mut paths = t.paths();
        if let Some(s) = &m.meta.subject {
            match Template::parse(s) {
                Ok(st) => paths.extend(st.paths()),
                Err(e) => {
                    c.r.push(Level::Error, "bad_template", &m.path, None, "subject", e.message);
                }
            }
        }
        for p in paths {
            let root = p.split('.').next().unwrap_or("");
            if root == "params" {
                let id = p.split('.').nth(1).unwrap_or("");
                if c.param(id).is_none() {
                    c.r.push(
                        Level::Error,
                        "unknown_parameter",
                        &m.path,
                        None,
                        "",
                        format!("{{{{ {p} }}}}: there is no parameter {id}."),
                    );
                }
            } else if !declared.contains(root) {
                c.r.push(
                    Level::Error,
                    "undeclared_variable",
                    &m.path,
                    Some(1),
                    "variables",
                    format!("{{{{ {p} }}}} is used but {root} is not listed in variables."),
                );
            }
        }
        let customer = !matches!(m.meta.audience, Audience::Owner);
        let hits = if customer { lint::customer_text(&m.body) } else { lint::internal_text(&m.body) };
        for h in hits {
            c.r.push(
                Level::Error,
                "message_text",
                &m.path,
                Some(m.body_line + h.line - 1),
                "",
                lint::explain(&h),
            );
        }
        if customer && m.meta.approval == ApprovalRule::Never {
            c.r.push(Level::Error, "unapproved_message", &m.path, Some(1), "approval", "A message to someone outside the business cannot skip approval entirely; use first_per_recipient at most.");
        }
        if m.meta.audience == Audience::Prospect
            && m.meta.channel == Channel::Email
            && !OPT_OUT.is_match(&m.body)
        {
            c.r.push(
                Level::Error,
                "no_opt_out",
                &m.path,
                None,
                "",
                "A first message to a prospect must say how to stop hearing from us.",
            );
        }
    }
    for m in &msgs {
        if !used.contains(&m.meta.id) {
            c.r.push(
                Level::Warning,
                "unused_message",
                &m.path,
                Some(1),
                "",
                format!("Nothing uses the message {}.", m.meta.id),
            );
        }
    }
}

fn samples(c: &mut Ctx) {
    let s = c.pb.samples.clone();
    c.min("samples", "", s.len(), 1, "sample deliverables");
    for x in &s {
        if x.text.len() < 400 {
            c.r.push(
                Level::Error,
                "too_shallow",
                &x.path,
                None,
                "",
                "A sample deliverable shows the real thing at full length, with invented data.",
            );
        }
        for h in lint::rendered(&x.text) {
            c.r.push(Level::Error, "sample_text", &x.path, Some(h.line), "", lint::explain(&h));
        }
    }
}

fn tests(c: &mut Ctx) {
    repeat_run(c);
    let ts = c.pb.tests.clone();
    c.min("tests", "", ts.len(), 3, "test scenarios");
    for k in REQUIRED_KINDS {
        if !ts.iter().any(|t| t.kind == *k) {
            c.r.push(
                Level::Error,
                "missing_scenario",
                "tests",
                None,
                "",
                format!("There is no {} scenario.", crate::check::kind_name(*k)),
            );
        }
    }
    let mut ids = BTreeSet::new();
    for t in &ts {
        if !ids.insert(t.id.clone()) {
            c.err("duplicate_id", &t.path, "id", format!("Scenario {} is defined twice.", t.id));
        }
        for (i, fx) in t.fixtures.iter().enumerate() {
            if !c.pb.files.contains_key(fx) {
                c.err("missing_file", &t.path, &format!("fixtures.{i}"), format!("{fx} does not exist."));
            }
        }
        for k in t.answers.keys() {
            if c.param(k).is_none() {
                c.err(
                    "unknown_parameter",
                    &t.path,
                    &format!("answers.{k}"),
                    format!("There is no parameter {k}."),
                );
            }
        }
        if t.steps.is_empty() {
            c.err("empty_scenario", &t.path, "steps", "A scenario needs steps with expected results.");
        }
        for (i, st) in t.steps.iter().enumerate() {
            let empty = match st {
                TestStep::Economics { expect } => expect.is_empty(),
                TestStep::Qualify { expect, .. } => {
                    expect.tier.is_none() && expect.points.is_none() && expect.disqualified.is_none()
                }
                TestStep::Render { expect, .. } => {
                    expect.contains.is_empty() && expect.absent.is_empty() && expect.refused.is_none()
                }
                _ => false,
            };
            if empty {
                c.err(
                    "asserts_nothing",
                    &t.path,
                    &format!("steps.{i}"),
                    "This step expects nothing, so it cannot fail.",
                );
            }
        }
    }
    // Also what the playbook's workflows render and check: every workflow must run in a
    // scenario (an error otherwise), so a message or check one of them uses is run there.
    let used_by_workflows = |tool: &str, key: &str| -> BTreeSet<String> {
        c.pb.workflows
            .iter()
            .flat_map(|w| w.definition.nodes.iter())
            .filter(|n| n.config.get("tool").and_then(|v| v.as_str()) == Some(tool))
            .filter_map(|n| {
                n.config.pointer(&format!("/input/{key}")).and_then(|v| v.as_str()).map(str::to_string)
            })
            .collect()
    };
    let mut rendered: BTreeSet<String> = ts
        .iter()
        .flat_map(|t| t.steps.iter())
        .filter_map(|s| match s {
            TestStep::Render { message, .. } => Some(message.clone()),
            _ => None,
        })
        .collect();
    rendered.extend(used_by_workflows("playbooks.render", "message"));
    if uses_job_search_tool(c.pb, job_search_fee::QUOTE) {
        rendered.insert(job_search_fee::MESSAGE.to_owned());
    }
    rendered.extend(
        c.pb.workflows
            .iter()
            .flat_map(|w| w.definition.nodes.iter())
            .filter(|n| n.config.get("tool").and_then(|v| v.as_str()) == Some("playbooks.render"))
            .filter_map(|n| n.config.pointer("/input/sequence").and_then(|v| v.as_array()).cloned())
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_string)),
    );
    for m in &c.pb.messages {
        if !rendered.contains(&m.meta.id) {
            c.r.push(
                Level::Warning,
                "untested_message",
                &m.path,
                Some(1),
                "",
                format!("No scenario renders {}; its template is not proven with sample data.", m.meta.id),
            );
        }
    }
    let mut checked: BTreeSet<String> = ts
        .iter()
        .flat_map(|t| t.steps.iter())
        .filter_map(|s| match s {
            TestStep::Check { id, .. } => Some(id.clone()),
            _ => None,
        })
        .collect();
    checked.extend(used_by_workflows("playbooks.run_check", "check"));
    for (i, k) in c.pb.delivery.checks.clone().iter().enumerate() {
        if k.kind == CheckKind::Rule && !checked.contains(&k.id) {
            c.warn(
                "untested_check",
                "delivery.yaml",
                &format!("checks.{i}"),
                format!("No scenario runs the check {}.", k.id),
            );
        }
    }
}

/// The main workflow must be proven to run twice on one day and again the next without sending
/// anything twice.
fn repeat_run(c: &mut Ctx) {
    use crate::format::TestStep;
    let wfs = &c.pb.workflows;
    if wfs.is_empty() {
        return;
    }
    let mains: Vec<&str> = wfs.iter().filter(|w| w.main).map(|w| w.id.as_str()).collect();
    let main = match (mains.as_slice(), wfs.len()) {
        ([m], _) => m.to_string(),
        ([], 1) => wfs[0].id.clone(),
        ([], _) => {
            c.err(
                "no_main_workflow",
                "workflows",
                "",
                "Mark the workflow that delivers the service day to day with main: true.",
            );
            return;
        }
        _ => {
            c.err("no_main_workflow", "workflows", "", "Only one workflow can be the main one.");
            return;
        }
    };
    // Somewhere in a scenario: two runs at one time, then the clock moved on (a later day, or later
    // hours for work that runs every hour), a run then, and what was sent counted after that run.
    // The story may have other days before and after.
    let proven = c.pb.tests.iter().any(|t| {
        let is_run = |s: &TestStep| matches!(s, TestStep::Workflow { id, .. } if *id == main);
        let is_day = |s: &TestStep| {
            matches!(s, TestStep::NextDay { .. } | TestStep::NextHours { .. } | TestStep::ClockTo { .. })
        };
        let approves = t.steps.iter().any(|s| matches!(s, TestStep::Approve { .. }));
        let mut same_day = 0;
        let mut twice_then_day = false;
        let mut ok = false;
        for (i, s) in t.steps.iter().enumerate() {
            if is_day(s) {
                twice_then_day = twice_then_day || same_day >= 2;
                same_day = 0;
            } else if is_run(s) {
                same_day += 1;
                if twice_then_day && t.steps[i..].iter().any(|x| matches!(x, TestStep::Sent { .. })) {
                    ok = true;
                }
            }
        }
        approves && ok
    });
    if !proven {
        c.err("no_repeat_run", "tests", "", format!("No scenario proves {main} can run again safely: run it, approve as the owner, run it again at once, move the clock on (next_day, next_hours or clock_to), run it again, and assert what was sent."));
    }
}

/// A field a rule reads must be filled by something in the playbook: research, the onboarding
/// form, a delivery step's `produces`, a workflow that writes it, or a computed field. A rule
/// reading a field nobody fills is always false, or always true, which is worse.
fn filled(c: &mut Ctx) {
    use std::collections::BTreeSet;
    let pb = c.pb;
    let mut have: BTreeSet<(String, String)> = BTreeSet::new();
    let split = |s: &str| s.split_once('.').map(|(a, b)| (a.to_string(), b.to_string()));
    for r in &pb.sales.research {
        have.extend(r.fills.iter().filter_map(|f| split(f)));
    }
    let o = &pb.sales.onboarding;
    have.extend(o.form.iter().map(|f| (o.object_type.clone(), f.field.clone())));
    for s in &pb.delivery.steps {
        have.extend(s.produces.iter().filter_map(|f| split(f)));
    }
    for t in &pb.objects.types {
        for f in t.fields.iter().filter(|f| f.kind == "computed" || f.kind == "relation") {
            have.insert((t.name.clone(), f.name.clone()));
        }
    }
    for w in &pb.workflows {
        for n in &w.definition.nodes {
            let input = n.config.get("input");
            let ty = input.and_then(|i| i.get("type")).and_then(|v| v.as_str());
            if let (Some(ty), Some(fs)) =
                (ty, input.and_then(|i| i.get("fields")).and_then(|v| v.as_object()))
            {
                have.extend(fs.keys().map(|k| (ty.to_string(), k.clone())));
            }
        }
    }
    // (file, path, type the rule is about, expression)
    let mut reads: Vec<(String, String, String, String)> = Vec::new();
    let qt = pb.sales.qualification.object_type.clone();
    for (i, r) in pb.sales.qualification.rules.iter().enumerate() {
        reads.push((
            "sales.yaml".into(),
            format!("qualification.rules.{i}.when"),
            qt.clone(),
            r.when.clone(),
        ));
    }
    for (i, r) in pb.sales.qualification.disqualify.iter().enumerate() {
        reads.push((
            "sales.yaml".into(),
            format!("qualification.disqualify.{i}.when"),
            qt.clone(),
            r.when.clone(),
        ));
    }
    for (i, k) in pb.delivery.checks.iter().enumerate() {
        if let Some(rule) = &k.rule
            && pb.objects.types.iter().any(|t| t.name == k.applies_to)
        {
            reads.push((
                "delivery.yaml".into(),
                format!("checks.{i}.rule"),
                k.applies_to.clone(),
                rule.clone(),
            ));
        }
    }
    for t in &pb.objects.types {
        for (i, tr) in t.states.iter().flat_map(|s| s.transitions.iter()).enumerate() {
            if let Some(g) = &tr.guard {
                reads.push((
                    "objects.yaml".into(),
                    format!("types.{}.transitions.{i}", t.name),
                    t.name.clone(),
                    g.clone(),
                ));
            }
        }
    }
    let mut seen = BTreeSet::new();
    for (file, path, ty, src) in reads {
        let Ok(e) = crate::expr::parse(&src) else { continue };
        for p in crate::expr::paths(&e) {
            let parts: Vec<&str> = p.split('.').collect();
            let (owner, field) = match parts.as_slice() {
                ["fields", f, ..] => (ty.clone(), f.to_string()),
                [rel, f, ..] => {
                    let to = pb
                        .objects
                        .types
                        .iter()
                        .find(|t| t.name == ty)
                        .and_then(|t| t.fields.iter().find(|x| x.name == *rel && x.kind == "relation"))
                        .and_then(|x| x.to.clone());
                    match to {
                        Some(to) if *f != "state" => (to, f.to_string()),
                        _ => continue,
                    }
                }
                _ => continue,
            };
            let known =
                pb.objects.types.iter().any(|t| t.name == owner && t.fields.iter().any(|x| x.name == field));
            if known
                && !have.contains(&(owner.clone(), field.clone()))
                && seen.insert((owner.clone(), field.clone()))
            {
                c.err("unfilled_field", &file, &path, format!("{owner}.{field} is read here, but nothing in the playbook fills it."))
                    .fix("Name it in a research step's fills, the onboarding form, a delivery step's produces (type.field), or a workflow that writes it.");
            }
        }
    }
}
