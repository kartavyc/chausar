//! The sum behind a way to earn. The model names what it assumes; every result is worked out here, in
//! whole minor units, wherever it is shown. A figure the person sees was never written by a model.

use crate::words::{self, Num};
use chausar_kernel::{Error, Money, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Where an assumption comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "PlanBasis")]
pub enum Basis {
    /// A page or file that was opened says so. Needs `claim`.
    Source,
    /// The person said so. Needs `fact`.
    Person,
    /// Nobody knows yet; it is a reasoned guess and shown as one.
    #[default]
    Estimate,
}

/// What an assumption rests on, in the same words for every kind of number.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
#[schemars(rename = "PlanGrounds")]
pub struct Grounds {
    pub basis: Basis,
    /// For `source`: which of the claims says it, counted from 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub claim: Option<u32>,
    /// For `person`: the fact's id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fact: Option<String>,
    /// Why this number and not another, in a few words.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// An amount as it was typed: `1500` or `1500.50`. Models send numbers as often as text; both are
/// kept as text, so no digit is lost on the way.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(from = "Either", into = "String")]
#[schemars(with = "Either", rename = "PlanTyped")]
pub struct Typed(pub String);
#[derive(Deserialize, JsonSchema)]
#[serde(untagged)]
#[schemars(rename = "PlanTyped")]
pub enum Either {
    Text(String),
    Number(serde_json::Number),
}
impl From<Either> for Typed {
    fn from(e: Either) -> Typed {
        Typed(match e {
            Either::Text(t) => t,
            Either::Number(n) => n.to_string(),
        })
    }
}
impl From<Typed> for String {
    fn from(t: Typed) -> String {
        t.0
    }
}
impl From<&str> for Typed {
    fn from(t: &str) -> Typed {
        Typed(t.into())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "PlanAmount")]
pub struct Amount {
    /// In the figures' currency, such as `1500`.
    pub amount: Typed,
    #[serde(flatten)]
    pub on: Grounds,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "PlanCount")]
pub struct Count {
    pub number: f64,
    #[serde(flatten)]
    pub on: Grounds,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "PlanCost")]
pub struct Cost {
    /// What is paid for, such as "Printed worksheets".
    pub what: String,
    pub amount: Typed,
    #[serde(flatten)]
    pub on: Grounds,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Paid {
    /// Each customer pays once; `customers` is how many are served in a month.
    #[default]
    Once,
    /// Each customer pays every month; `customers` is how many pay in a month.
    Monthly,
}

/// What is assumed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "PlanFigures")]
pub struct Figures {
    /// `INR` when left out.
    #[serde(default = "rupees")]
    pub currency: String,
    #[serde(default)]
    pub paid: Paid,
    /// What one customer pays.
    pub price: Amount,
    /// Customers in a month, once it is going.
    pub customers: Count,
    /// Hours of the person's own work for one customer in a month.
    pub hours_each: Count,
    /// Hours a month spent finding customers and on everything else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hours_other: Option<Count>,
    /// What one customer costs: material, travel, fees.
    #[serde(default)]
    pub costs_each: Vec<Cost>,
    /// What is paid every month, customers or not.
    #[serde(default)]
    pub costs_monthly: Vec<Cost>,
    /// What is paid once, before the first customer.
    #[serde(default)]
    pub costs_start: Vec<Cost>,
}
fn rupees() -> String {
    "INR".into()
}

/// One month, worked out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "PlanMonth")]
pub struct Month {
    pub customers: u32,
    pub income: Money,
    pub costs: Money,
    /// Income less all costs, before tax.
    pub left: Money,
    /// Tenths of an hour, so that nothing is rounded on the way.
    pub hours_tenths: i64,
    /// What an hour brings. Left out when there are no hours.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub an_hour: Option<Money>,
}
/// Everything that follows from the assumptions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "PlanSums")]
pub struct Sums {
    /// What one customer leaves after what that customer costs.
    pub one_left: Money,
    pub one_costs: Money,
    pub one_hours_tenths: i64,
    pub month: Month,
    /// The same month with half as many customers. Always worked out, because first guesses about
    /// customers are usually too high.
    pub half: Month,
    pub monthly_costs: Money,
    pub start_costs: Money,
    /// Customers a month that pay for the monthly costs. Left out when no number ever does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_cover_costs: Option<u32>,
    /// Months like the one above until the costs of starting are back. Left out when never.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub months_to_pay_back: Option<u32>,
    /// Against what the person wants, when they said it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<GoalSum>,
    /// What these numbers say against it, found by code.
    pub warnings: Vec<Warning>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "PlanGoalSum")]
pub struct GoalSum {
    /// What the person wants in a month.
    pub wanted: Money,
    /// Customers a month that would bring it. Left out when no number ever does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub customers: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hours_tenths: Option<i64>,
}
/// Something the figures say against a way to earn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[schemars(rename = "PlanWarning")]
pub enum Warning {
    /// Each customer costs more than they pay.
    LosesOnEach,
    /// The month as assumed leaves nothing.
    LosesMonthly,
    /// With half the customers the month leaves nothing.
    HalfLeavesNothing,
    /// It takes more hours in a week than the person has.
    TooManyHours { needs_tenths: i64, has: u32 },
    /// The month as assumed brings less than the person wants.
    BelowGoal,
    /// Reaching what they want takes more hours than they have.
    GoalNeedsMoreHours { needs_tenths: i64, has: u32 },
}

/// What the person told us that the sum is held against.
#[derive(Debug, Clone, Default)]
pub struct Wants {
    /// In a month.
    pub income: Option<Money>,
    /// Hours a week.
    pub hours: Option<u32>,
}

fn tenths(n: &Count, what: &str) -> Result<i64> {
    if !n.number.is_finite() || n.number < 0.0 || n.number > 10_000.0 {
        return Err(Error::invalid(format!("{what}: {} is not a number of hours.", n.number)));
    }
    Ok((n.number * 10.0).round() as i64)
}
/// `n` of something, rounded up, when each brings `each`.
fn up(total: i64, each: i64) -> Option<u32> {
    if each <= 0 {
        return None;
    }
    let total = total.max(0);
    u32::try_from(total / each + i64::from(total % each != 0)).ok()
}
/// Four and a third weeks in a month, as tenths of an hour a week.
fn a_week(month_tenths: i64) -> i64 {
    (month_tenths * 12 + 51) / 52
}

impl Figures {
    pub fn money(&self, t: &Typed) -> Result<Money> {
        let m = Money::parse(&t.0, &self.currency)?;
        if m.minor < 0 {
            return Err(Error::invalid(format!("\"{}\" is below nothing.", t.0)));
        }
        Ok(m)
    }
    pub fn total(&self, costs: &[Cost]) -> Result<Money> {
        costs.iter().try_fold(Money::zero(&self.currency)?, |all, c| all.add(&self.money(&c.amount)?))
    }
    /// Every assumption with the number in it, for checking what it rests on.
    pub fn grounds(&self) -> Result<Vec<(String, Num, &Grounds)>> {
        let money = |t: &Typed| self.money(t).map(|m| as_number(&m));
        let count = |n: f64| (n * 1000.0).round() as Num;
        let mut out = vec![
            ("the price".to_string(), money(&self.price.amount)?, &self.price.on),
            ("customers".into(), count(self.customers.number), &self.customers.on),
            ("hours for each".into(), count(self.hours_each.number), &self.hours_each.on),
        ];
        if let Some(h) = &self.hours_other {
            out.push(("other hours".into(), count(h.number), &h.on));
        }
        for c in self.costs_each.iter().chain(&self.costs_monthly).chain(&self.costs_start) {
            out.push((c.what.clone(), money(&c.amount)?, &c.on));
        }
        Ok(out)
    }
    pub fn grounds_mut(&mut self) -> Vec<&mut Grounds> {
        let mut out = vec![&mut self.price.on, &mut self.customers.on, &mut self.hours_each.on];
        out.extend(self.hours_other.as_mut().map(|h| &mut h.on));
        for c in self.costs_each.iter_mut().chain(&mut self.costs_monthly).chain(&mut self.costs_start) {
            out.push(&mut c.on);
        }
        out
    }

    pub fn work_out(&self, wants: &Wants) -> Result<Sums> {
        let price = self.money(&self.price.amount)?;
        if price.minor == 0 {
            return Err(Error::invalid("A way to earn needs a price above nothing."));
        }
        if self.customers.number < 1.0
            || self.customers.number > 100_000.0
            || self.customers.number.fract() != 0.0
        {
            return Err(Error::invalid("Give the customers in a month as a whole number, at least 1."));
        }
        if self.costs_each.len() + self.costs_monthly.len() + self.costs_start.len() > 40 {
            return Err(Error::invalid("Put the costs together; more than forty lines help nobody."));
        }
        if let Some(c) = self
            .costs_each
            .iter()
            .chain(&self.costs_monthly)
            .chain(&self.costs_start)
            .find(|c| c.what.trim().is_empty())
        {
            return Err(Error::invalid(format!("Say what the cost of {} is for.", c.amount.0)));
        }
        let customers = self.customers.number as u32;
        let one_costs = self.total(&self.costs_each)?;
        let monthly_costs = self.total(&self.costs_monthly)?;
        let start_costs = self.total(&self.costs_start)?;
        let one_left = price.sub(&one_costs)?;
        let one_hours = tenths(&self.hours_each, "Hours for each customer")?;
        let other = self.hours_other.as_ref().map_or(Ok(0), |h| tenths(h, "Other hours"))?;
        let month = |n: u32| -> Result<Month> {
            let income = price.times(n.into())?;
            let costs = one_costs.times(n.into())?.add(&monthly_costs)?;
            let left = income.sub(&costs)?;
            let hours_tenths = one_hours * i64::from(n) + other;
            let an_hour = (hours_tenths > 0)
                .then(|| {
                    Money::new(
                        (i128::from(left.minor) * 10 / i128::from(hours_tenths)) as i64,
                        &self.currency,
                    )
                })
                .transpose()?;
            Ok(Month { customers: n, income, costs, left, hours_tenths, an_hour })
        };
        let (full, half) = (month(customers)?, month(customers / 2)?);
        let goal = match &wants.income {
            Some(w) if w.currency == price.currency => {
                let n = up(w.minor.saturating_add(monthly_costs.minor), one_left.minor);
                Some(GoalSum {
                    wanted: w.clone(),
                    customers: n,
                    hours_tenths: n.map(|n| one_hours * i64::from(n) + other),
                })
            }
            _ => None,
        };
        let mut warnings = vec![];
        if one_left.minor <= 0 {
            warnings.push(Warning::LosesOnEach);
        } else if full.left.minor <= 0 {
            warnings.push(Warning::LosesMonthly);
        } else if half.left.minor <= 0 {
            warnings.push(Warning::HalfLeavesNothing);
        }
        if let Some(has) = wants.hours {
            let needs = a_week(full.hours_tenths);
            if needs > i64::from(has) * 10 {
                warnings.push(Warning::TooManyHours { needs_tenths: needs, has });
            } else if let Some(needs) = goal.as_ref().and_then(|g| g.hours_tenths).map(a_week)
                && needs > i64::from(has) * 10
            {
                warnings.push(Warning::GoalNeedsMoreHours { needs_tenths: needs, has });
            }
        }
        if goal.as_ref().is_some_and(|g| full.left.minor < g.wanted.minor) {
            warnings.push(Warning::BelowGoal);
        }
        Ok(Sums {
            to_cover_costs: up(monthly_costs.minor, one_left.minor),
            months_to_pay_back: if start_costs.minor == 0 {
                Some(0)
            } else {
                up(start_costs.minor, full.left.minor)
            },
            one_left,
            one_costs,
            one_hours_tenths: one_hours,
            month: full,
            half,
            monthly_costs,
            start_costs,
            goal,
            warnings,
        })
    }
}
/// An amount as people write it, in thousandths, as `words::numbers` reads it.
pub fn as_number(m: &Money) -> Num {
    i128::from(m.minor) * 1000 / 10i128.pow(chausar_kernel::money::exponent(&m.currency))
}
impl Sums {
    /// Every amount in here may be repeated in words.
    pub fn trace(&self, t: &mut crate::honest::Traced) {
        for m in [&self.month, &self.half] {
            [&m.income, &m.costs, &m.left].into_iter().chain(m.an_hour.as_ref()).for_each(|x| t.money(x));
        }
        for m in [&self.one_left, &self.one_costs, &self.monthly_costs, &self.start_costs] {
            t.money(m);
        }
        if let Some(g) = &self.goal {
            t.money(&g.wanted);
        }
    }
}
/// Whether a number an assumption states can be read in a text.
pub fn says(text: &str, n: Num) -> bool {
    words::numbers(text).contains(&n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use serde_json::json;

    fn inr(rupees: i64) -> Money {
        Money::new(rupees * 100, "INR").expect("money")
    }
    fn tuition(customers: u32) -> Figures {
        serde_json::from_value(json!({
            "paid": "monthly",
            "price": {"amount": "1500", "basis": "estimate"},
            "customers": {"number": customers},
            "hours_each": {"number": 2.5},
            "hours_other": {"number": 6},
            "costs_each": [{"what": "Worksheets", "amount": "100"}],
            "costs_monthly": [{"what": "Room", "amount": "2,000"}],
            "costs_start": [{"what": "Whiteboard", "amount": "3000"}],
        }))
        .expect("figures")
    }

    #[test]
    fn a_month_is_worked_out_to_the_paisa() {
        let s = tuition(10).work_out(&Wants { income: Some(inr(20_000)), hours: Some(8) }).expect("sums");
        assert_eq!(s.one_left, inr(1400));
        assert_eq!(s.month.income, inr(15_000));
        assert_eq!(s.month.costs, inr(3_000));
        assert_eq!(s.month.left, inr(12_000));
        assert_eq!(s.month.hours_tenths, 310);
        assert_eq!(s.month.an_hour.as_ref().expect("hours").minor, 38_709, "never rounded up");
        assert_eq!((s.half.customers, s.half.left.clone()), (5, inr(5_000)));
        assert_eq!(s.to_cover_costs, Some(2));
        assert_eq!(s.months_to_pay_back, Some(1));
        let g = s.goal.expect("a goal");
        assert_eq!(g.customers, Some(16), "16 x 1,400 is 22,400; 15 would leave 19,000");
        assert_eq!(
            s.warnings,
            [Warning::GoalNeedsMoreHours { needs_tenths: 107, has: 8 }, Warning::BelowGoal]
        );
    }
    #[test]
    fn numbers_that_speak_against_it_are_said() {
        let mut f = tuition(10);
        f.costs_each[0].amount = "1600".into();
        let s = f.work_out(&Wants::default()).expect("sums");
        assert_eq!(s.warnings, [Warning::LosesOnEach]);
        assert_eq!((s.to_cover_costs, s.months_to_pay_back), (None, None));
        assert!(s.goal.is_none());
        let s = tuition(2).work_out(&Wants { income: None, hours: Some(1) }).expect("sums");
        assert!(s.warnings.contains(&Warning::HalfLeavesNothing));
        assert!(matches!(s.warnings[1], Warning::TooManyHours { has: 1, .. }));
    }
    #[test]
    fn what_makes_no_sense_is_refused() {
        for (path, v) in [
            ("/price/amount", json!("0")),
            ("/price/amount", json!("-5")),
            ("/price/amount", json!("a lot")),
            ("/customers/number", json!(0)),
            ("/customers/number", json!(2.5)),
            ("/hours_each/number", json!(-1)),
        ] {
            let mut f = serde_json::to_value(tuition(4)).expect("json");
            *f.pointer_mut(path).expect(path) = v.clone();
            let f: Figures = serde_json::from_value(f).expect("shape");
            assert!(f.work_out(&Wants::default()).is_err(), "{path} = {v}");
        }
    }
    proptest! {
        /// Whatever is assumed, the parts add up.
        #[test]
        fn it_always_adds_up(price in 1i64..10_000_000, each in 0i64..10_000_000, monthly in 0i64..10_000_000, n in 1u32..5000, hours in 0u32..400) {
            let m = |minor: i64| format!("{}.{:02}", minor / 100, minor % 100);
            let f: Figures = serde_json::from_value(json!({
                "price": {"amount": m(price)}, "customers": {"number": n}, "hours_each": {"number": f64::from(hours) / 10.0},
                "costs_each": [{"what": "a", "amount": m(each)}], "costs_monthly": [{"what": "b", "amount": m(monthly)}],
            })).expect("figures");
            let s = f.work_out(&Wants::default()).expect("sums");
            prop_assert_eq!(s.month.left.minor, (price - each) * i64::from(n) - monthly);
            prop_assert_eq!(s.month.income.minor - s.month.costs.minor, s.month.left.minor);
            prop_assert_eq!(s.month.hours_tenths, i64::from(hours) * i64::from(n));
            if let Some(k) = s.to_cover_costs {
                prop_assert!((price - each) * i64::from(k) >= monthly);
                prop_assert!(k == 0 || (price - each) * i64::from(k - 1) < monthly);
            }
        }
    }
}
