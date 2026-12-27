//! `business.yaml`, `billing.yaml` and `measure.yaml`: the commercial core and how it is measured.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Business {
    pub customer: Customer,
    pub problem: Problem,
    pub outcome: Outcome,
    pub offer: Offer,
    pub pricing: Pricing,
    pub economics: Economics,
    /// Regulated work, platform rules and ethics that bound the business.
    pub limits: Vec<Limit>,
    /// Check before you rely on this: what the author could not confirm from an official text,
    /// and why. Shown to the owner before installing; kept out of anything a customer reads.
    #[serde(default)]
    pub check_before_relying: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Customer {
    /// Who buys, specifically enough to find them.
    pub who: String,
    pub size: String,
    /// Where they are.
    #[serde(rename = "where", default)]
    pub region: Option<String>,
    /// Visible signs that someone has the problem now.
    pub signals: Vec<String>,
    /// Who this is not for, and why.
    pub not_for: Vec<String>,
    /// The person who decides and the person who uses the result, if different.
    #[serde(default)]
    pub buyer: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub statement: String,
    /// Why it costs them, in their terms. Numbers belong in economics assumptions.
    pub cost: String,
    /// What they do today instead, and why that falls short.
    pub alternatives: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Outcome {
    /// What changes for the customer. No promises: describe the work and how it is measured.
    pub statement: String,
    /// Metric ids from measure.yaml that show it.
    pub measured_by: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Offer {
    pub name: String,
    pub summary: String,
    /// What the customer receives, each one checkable, with what delivers it.
    pub deliverables: Vec<OfferItem>,
    pub includes: Vec<OfferItem>,
    pub excludes: Vec<String>,
    /// How long one engagement or cycle runs.
    pub cycle: String,
    /// A smaller first engagement that proves value.
    #[serde(default)]
    pub pilot: Option<String>,
}

/// A promise in the offer and what keeps it: delivery step, workflow, routine or billing rule
/// ids. A plain sentence with nothing behind it is refused (`offer_unbacked`).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum OfferItem {
    Backed { what: String, by: Vec<String> },
    Plain(String),
}
impl OfferItem {
    pub fn what(&self) -> &str {
        match self {
            OfferItem::Backed { what, .. } | OfferItem::Plain(what) => what,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Pricing {
    /// The shape of pricing, such as monthly retainer plus a per-account fee.
    pub model: String,
    pub components: Vec<PriceComponent>,
    /// What the owner should weigh when setting prices. No figures.
    #[serde(default)]
    pub guidance: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PriceComponent {
    pub id: String,
    pub label: String,
    pub kind: PriceKind,
    /// The owner parameter holding the price (kind money or percent, no default).
    pub price: String,
    /// What one unit is, for per-unit prices.
    #[serde(default)]
    pub unit: Option<String>,
    #[serde(default)]
    pub when: Option<String>,
    /// For a recurring price: the owner's answer (a select with `full` and `by_days`) that says
    /// how a month a client starts or leaves partway through is charged.
    #[serde(default)]
    pub part_month: Option<String>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PriceKind {
    Fixed,
    Recurring,
    PerUnit,
    /// A share of a measured amount (percent parameter).
    Share,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Economics {
    /// Named numbers the formulas use, each labelled as an assumption with where it comes from.
    pub assumptions: Vec<Assumption>,
    /// Formulas over assumptions, parameters and earlier formulas.
    pub formulas: Vec<Formula>,
    /// Which assumptions matter most and how to check them with real records.
    #[serde(default)]
    pub sensitivity: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Assumption {
    pub id: String,
    pub label: String,
    /// A plain number. Money assumptions are in the workspace currency's major unit.
    pub value: Value,
    pub unit: String,
    /// A source id from playbook.yaml, or `estimate` with a reason in `note`.
    pub source: String,
    #[serde(default)]
    pub note: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Formula {
    pub id: String,
    pub label: String,
    /// Expression over `a.<assumption>`, `params.<parameter>` and `f.<formula>`.
    pub expr: String,
    pub unit: String,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Limit {
    pub id: String,
    pub kind: LimitKind,
    /// The rule, stated precisely.
    pub rule: String,
    /// What the playbook does about it.
    pub handling: String,
    /// Source ids.
    pub sources: Vec<String>,
    /// Check ids in delivery.yaml that enforce it in code, when it can be enforced.
    #[serde(default)]
    pub enforced_by: Vec<String>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LimitKind {
    Law,
    Tax,
    Platform,
    Privacy,
    Ethics,
    Professional,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Billing {
    /// Which pricing components are invoiced, when, and with what approval.
    pub invoices: Vec<InvoiceRule>,
    /// Payment terms in plain words; numbers come from parameters.
    pub terms: String,
    /// What happens when the business's own invoice is late.
    pub late: Vec<String>,
    /// Refunds and disputes always go to the owner.
    pub disputes: String,
    #[serde(default)]
    pub tax: Option<String>,
    /// The parameter holding how many days clients have to pay.
    #[serde(default)]
    pub due_days: Option<String>,
    /// The parameter holding how tax is added: none, single, igst, cgst_sgst or zero_rated_lut.
    /// Without it no tax is added, and each draft says so.
    #[serde(default)]
    pub tax_treatment: Option<String>,
    /// The parameter holding the tax rate in percent, for every line.
    #[serde(default)]
    pub tax_rate: Option<String>,
    /// The parameter holding the HSN or SAC code of what is sold, printed on every line when tax is
    /// added (CGST rule 46). Without it no line has a code and the invoice says so.
    #[serde(default)]
    pub service_code: Option<String>,
    /// The yes or no parameter: is tax on this supply payable by the client (reverse charge)?
    #[serde(default)]
    pub reverse_charge: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InvoiceRule {
    pub id: String,
    pub title: String,
    /// When it is raised, in plain words, as the owner reads it.
    #[serde(default)]
    pub when: Option<String>,
    /// How often: `month` bills each calendar month once, `once` bills a record once ever.
    pub every: Every,
    /// Which records are billed, and the rule each must meet for the period.
    #[serde(rename = "for")]
    pub billed: Billed,
    pub components: Vec<String>,
    /// For a share or per-unit component: the metric that gives the amount or the count, worked
    /// out in code for the record and the period.
    #[serde(default)]
    pub quantity: Option<String>,
    /// Template id used to send it.
    pub message: String,
    /// Issuing an invoice is always the owner's decision unless this is false and a standing
    /// permission covers it.
    #[serde(default = "yes")]
    pub approval: bool,
}
fn yes() -> bool {
    true
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Every {
    Month,
    Once,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Billed {
    /// The record type that is billed, such as the client.
    #[serde(rename = "type")]
    pub object_type: String,
    /// A rule over the record that must hold, such as `state == 'active'`. `period.metrics.<id>`
    /// is the metric for the record and the period.
    #[serde(rename = "if", default)]
    pub rule: Option<String>,
    /// The relation field on the record that points at who is billed (a customer, organisation,
    /// person or lead). Leave out when the billed type is itself one of those.
    #[serde(default)]
    pub bill_to: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Measure {
    pub metrics: Vec<Metric>,
    pub dashboards: Vec<Dashboard>,
    pub improvement: Vec<Improvement>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Metric {
    pub id: String,
    pub title: String,
    /// How it is computed from records, in plain words.
    pub definition: String,
    /// An `objects.query` input, run for real by the check. Leave out when `expr` is given.
    #[serde(default)]
    pub query: Option<Value>,
    /// Instead of a query: a formula over other metrics, `m.<id>`, such as
    /// `m.collected / m.billed * 100`.
    #[serde(default)]
    pub expr: Option<String>,
    /// Put the query's groups into bands, such as days overdue in 30-day steps.
    #[serde(default)]
    pub bands: Option<Bands>,
    /// `percent`, `count`, `days`, or a currency code such as `INR` for money.
    pub unit: String,
    /// Whether bigger is better.
    pub good: Direction,
    /// Parameter holding the owner's target, if any.
    #[serde(default)]
    pub target: Option<String>,
    /// Counted for one record: the field of the queried type that points at it, such as
    /// `client`. `playbooks.metric` then takes `record`.
    #[serde(default)]
    pub per: Option<String>,
    /// The date field that puts a row in a period. `playbooks.metric` then takes `from` and
    /// `to`, or `period` such as `2026-12`.
    #[serde(default)]
    pub period: Option<String>,
    /// A rule each row must meet, worked out in code with its related records and what outreach
    /// sent about them, such as `fields.received_on >= invoice.outreach.first_sent_on`.
    #[serde(default)]
    pub filter: Option<String>,
}
/// Bands over a query's groups: `by` is an expression over the group's `key` (for example
/// `days_since(key.due_on)`), `edges` the upper bound of each band but the last.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Bands {
    pub by: String,
    pub edges: Vec<i64>,
    pub labels: Vec<String>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Up,
    Down,
}
/// A dashboard in the dashboards module's format. Widget queries may name a metric with
/// `metric: <id>` instead of repeating its query.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Dashboard {
    pub id: String,
    pub title: String,
    pub pages: Vec<DashboardPage>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DashboardPage {
    pub id: String,
    pub title: String,
    pub widgets: Vec<Widget>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Widget {
    pub id: String,
    pub kind: String,
    pub title: String,
    #[serde(default)]
    pub metric: Option<String>,
    #[serde(default)]
    pub query: Option<Value>,
    #[serde(default)]
    pub options: Value,
    pub layout: Layout,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Layout {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}
pub const WIDGET_KINDS: &[&str] =
    &["stat", "table", "bar", "line", "area", "pie", "funnel", "list", "text", "goal", "queue"];

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Improvement {
    pub id: String,
    /// How often, such as `weekly` or `after every engagement`.
    pub cadence: String,
    /// Metric ids it reads.
    pub reads: Vec<String>,
    /// The question it answers.
    pub question: String,
    /// Who decides on a change: the owner, or an agent id proposing it.
    pub who: String,
    /// What it may change, and what always needs the owner.
    pub may_change: Vec<String>,
}
