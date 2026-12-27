//! A layout: how one kind of client file becomes records. It holds column names and rules, never a
//! client's rows, so a layout of the workspace can be shown to anyone who may see the workspace.

use crate::types::{FieldKind, TypeDef};
use chausar_kernel::{Error, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "FileLayout")]
pub struct Layout {
    /// The record type the rows become.
    #[serde(rename = "type")]
    pub type_: String,
    /// The sheet of a workbook; the first sheet when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet: Option<String>,
    /// Every column of the file, each read into a field or, without `field`, known and left out. A
    /// file with a column not named here, or without one named here, is refused.
    pub columns: Vec<Column>,
    /// How dates are written when a cell does not say: `dmy` (03/04/2026 is 3 April), `mdy` or `ymd`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dates: Option<DateOrder>,
    /// How amounts are written, unless a column says otherwise.
    #[serde(default, skip_serializing_if = "is_plain")]
    pub amounts: Amounts,
    /// Rows to leave out, besides empty rows and rows of totals.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub leave_out: Vec<LeaveOut>,
    /// Fields that together say which record a row is. Needed for `long` and `on_existing`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub key: Vec<String>,
    /// What to do with a row whose key a record already has.
    #[serde(default)]
    pub on_existing: OnExisting,
    /// Fields the caller gives for the whole file, such as the client and the month.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub set: Vec<String>,
    /// Which of `set` is the client the file is from. A layout of one client is used only for them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_field: Option<String>,
    /// Relations filled by finding a record by one of its fields.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<LinkBy>,
    /// Several rows of one thing, each with a kind of amount, become one record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub long: Option<Long>,
}
fn is_plain(a: &Amounts) -> bool {
    *a == Amounts::Plain
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "LayoutColumn")]
pub struct Column {
    /// The column's name as the file has it.
    pub name: String,
    /// The field it becomes. Leave out for a column that is known and not read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amounts: Option<Amounts>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dates: Option<DateOrder>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DateOrder {
    Dmy,
    Mdy,
    Ymd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Amounts {
    /// `1,250.00`, `-20`, `(20.00)`, `₹499`.
    #[default]
    Plain,
    /// `500.00 DR` is money going out and `500.00 CR` money coming in, as on a customer's statement.
    DrOut,
    /// `500.00 DR` is money coming in, as in a ledger kept from the bank's side.
    DrIn,
    /// `1.234,50`: the comma is the decimal sign.
    DecimalComma,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LeaveOut {
    pub column: String,
    /// `empty`, or `{"equals": "Opening"}`, or `{"starts_with": "Total"}`.
    pub when: When,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum When {
    Empty,
    Equals(String),
    StartsWith(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OnExisting {
    /// The whole file is refused, with the rows named.
    #[default]
    Refuse,
    /// Those rows are left out and counted.
    Skip,
    /// The record takes the row's values.
    Update,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LinkBy {
    /// A relation field of the record type.
    pub field: String,
    /// The field of the other record that is looked up, such as `order_id`.
    pub by: String,
    /// The field of this record whose value is looked for.
    pub from: String,
    /// `list` (default): a row that matches nothing is kept without the link and listed. `refuse`.
    #[serde(default)]
    pub unmatched: Unmatched,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Unmatched {
    #[default]
    List,
    Refuse,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Long {
    /// The columns that together say what kind of amount a row holds, such as `amount-type` and
    /// `amount-description`. Their values are joined with " / ".
    pub name_columns: Vec<String>,
    /// The column with the amount.
    pub value_column: String,
    /// Each kind of amount and the money field it is added to; `null` for a kind that is known and
    /// left out. A kind not listed refuses the file.
    pub fields: BTreeMap<String, Option<String>>,
}

impl Layout {
    pub fn column(&self, name: &str) -> Option<&Column> {
        let n = norm(name);
        self.columns.iter().find(|c| norm(&c.name) == n)
    }
    /// Checks the layout against the record type; every mistake at once, in one message.
    pub fn check(&self, t: &TypeDef) -> Result<()> {
        let mut bad: Vec<String> = Vec::new();
        let live = |k: &str| t.field(k).filter(|f| !f.removed);
        let mut seen = std::collections::BTreeSet::new();
        if self.columns.is_empty() {
            bad.push("Name the file's columns.".into());
        }
        for c in &self.columns {
            if !seen.insert(norm(&c.name)) {
                bad.push(format!("The column \"{}\" is named twice.", c.name));
            }
            let Some(k) = &c.field else { continue };
            match live(k) {
                None => bad.push(format!("{} have no field called \"{k}\".", t.plural)),
                Some(f)
                    if matches!(
                        f.kind,
                        FieldKind::Relation | FieldKind::Computed | FieldKind::Json | FieldKind::File
                    ) =>
                {
                    bad.push(format!(
                        "\"{k}\" cannot be read from a column; relations are filled with links."
                    ))
                }
                Some(_) => {}
            }
        }
        let read: Vec<&str> = self.columns.iter().filter_map(|c| c.field.as_deref()).collect();
        if let Some(l) = &self.long {
            for n in l.name_columns.iter().chain([&l.value_column]) {
                if self.column(n).is_none() {
                    bad.push(format!("\"{n}\" is not one of the layout's columns."));
                }
            }
            for k in l.fields.values().flatten() {
                match live(k) {
                    Some(f) if f.kind == FieldKind::Money => {}
                    Some(_) => {
                        bad.push(format!("\"{k}\" is not a money field, so amounts cannot be added to it."))
                    }
                    None => bad.push(format!("{} have no field called \"{k}\".", t.plural)),
                }
            }
            if self.key.is_empty() {
                bad.push(
                    "Say which fields are the key, so the rows of one record can be put together.".into(),
                );
            }
        }
        for k in &self.set {
            if live(k).is_none() {
                bad.push(format!("{} have no field called \"{k}\".", t.plural));
            }
            if read.contains(&k.as_str()) {
                bad.push(format!("\"{k}\" is both read from the file and given by the caller."));
            }
        }
        if let Some(c) = &self.client_field
            && !self.set.contains(c)
        {
            bad.push(format!("The client field \"{c}\" must be one of the fields the caller gives."));
        }
        for k in &self.key {
            if !read.contains(&k.as_str()) && !self.set.contains(k) {
                bad.push(format!(
                    "The key field \"{k}\" is neither read from the file nor given by the caller."
                ));
            }
        }
        for o in &self.leave_out {
            if self.column(&o.column).is_none() {
                bad.push(format!("\"{}\" is not one of the layout's columns.", o.column));
            }
        }
        for l in &self.links {
            match live(&l.field) {
                Some(f) if f.kind == FieldKind::Relation && f.to.len() == 1 => {}
                Some(_) => bad.push(format!("\"{}\" is not a relation to one kind of record.", l.field)),
                None => {
                    let k = &l.field;
                    bad.push(format!("{} have no field called \"{k}\".", t.plural))
                }
            }
            if !read.contains(&l.from.as_str()) && !self.set.contains(&l.from) {
                bad.push(format!("The link looks for \"{}\", which is neither read nor given.", l.from));
            }
        }
        if bad.is_empty() { Ok(()) } else { Err(Error::invalid(bad.join(" "))) }
    }
}

/// Column names compared without case, spaces or punctuation, as the reader finds headers.
pub fn norm(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}
