//! Exact pricing. Integer minor units, half-up basis-point rounding, carried over from the old
//! engine's golden tests (`docs/legacy/business-rules.md` section 2).

use chausar_kernel::{Error, Money, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Half-up rounding of a basis-point product: `(n + 5000) / 10000`, away from zero for negatives.
pub fn half(n: i128) -> Result<i64> {
    chausar_kernel::money::div_round(n, 10_000)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Treatment {
    /// No tax on this document.
    #[default]
    None,
    /// One tax at the line's rate (VAT, sales tax, or GST on a quote).
    Single,
    /// India, supply to another state.
    Igst,
    /// India, supply within the state: two equal halves.
    CgstSgst,
    /// India, export under a letter of undertaking: zero tax.
    ZeroRatedLut,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct LineInput {
    pub description: String,
    /// Price of one unit in minor units (paise, cents). Or give `unit` as typed text.
    #[serde(default)]
    pub unit_minor: Option<i64>,
    /// Price of one unit as typed, such as "2,499.00".
    #[serde(default)]
    pub unit: Option<String>,
    #[serde(default = "one")]
    pub qty: i64,
    #[serde(default)]
    pub discount_bps: i64,
    #[serde(default)]
    pub tax_bps: i64,
    #[serde(default)]
    pub service: Option<String>,
    /// SAC or HSN code, when the owner keeps them.
    #[serde(default)]
    pub code: Option<String>,
}
fn one() -> i64 {
    1
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TaxLine {
    /// `Tax`, `IGST`, `CGST`, `SGST`.
    pub label: String,
    pub rate_bps: i64,
    pub amount: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Line {
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    pub unit_minor: i64,
    pub qty: i64,
    pub discount_bps: i64,
    pub tax_bps: i64,
    pub subtotal: i64,
    pub discount: i64,
    pub taxable: i64,
    pub tax: i64,
    pub total: i64,
    pub tax_lines: Vec<TaxLine>,
}

/// Totals of a document. `tax` is always the sum of `tax_lines`, never recomputed from the total.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Totals {
    pub subtotal: i64,
    pub discount: i64,
    pub taxable: i64,
    pub tax: i64,
    pub total: i64,
    pub tax_lines: Vec<TaxLine>,
}

fn checked(a: i64, b: i64) -> Result<i64> {
    a.checked_add(b).ok_or_else(|| Error::invalid("That total is too large."))
}

pub fn line(i: &LineInput, currency: &str, t: Treatment) -> Result<Line> {
    let unit = match (i.unit_minor, &i.unit) {
        (Some(m), _) => m,
        (None, Some(s)) => Money::parse(s, currency)?.minor,
        (None, None) => return Err(Error::invalid(format!("Give a price for \"{}\".", i.description))),
    };
    if unit < 0 {
        return Err(
            Error::invalid("A price cannot be below zero.").recovery("Use a credit note to give money back.")
        );
    }
    if !(1..=10_000).contains(&i.qty) {
        return Err(Error::invalid("Quantity must be between 1 and 10,000."));
    }
    if !(0..=10_000).contains(&i.discount_bps) || !(0..=10_000).contains(&i.tax_bps) {
        return Err(Error::invalid(
            "Discounts and tax rates are between 0 and 10,000 basis points (0% to 100%).",
        ));
    }
    if i.description.trim().is_empty() {
        return Err(Error::invalid("Each line needs a description."));
    }
    let subtotal = unit.checked_mul(i.qty).ok_or_else(|| Error::invalid("That total is too large."))?;
    let discount = half(subtotal as i128 * i.discount_bps as i128)?;
    let taxable = subtotal - discount;
    let rate = i.tax_bps as i128;
    let tax_lines = match t {
        Treatment::None if i.tax_bps != 0 => {
            return Err(Error::invalid("This document has no tax, so lines cannot carry a tax rate.")
                .recovery("Choose a tax treatment, or set the rate to 0."));
        }
        Treatment::None => vec![],
        Treatment::Single => {
            vec![TaxLine { label: "Tax".into(), rate_bps: i.tax_bps, amount: half(taxable as i128 * rate)? }]
        }
        Treatment::Igst => {
            vec![TaxLine { label: "IGST".into(), rate_bps: i.tax_bps, amount: half(taxable as i128 * rate)? }]
        }
        Treatment::CgstSgst => {
            // Each half rounds on its own; the pair can be one less than a single tax would be.
            let h = i64::try_from((taxable as i128 * rate + 10_000) / 20_000)
                .map_err(|_| Error::invalid("That total is too large."))?;
            vec![
                TaxLine { label: "CGST".into(), rate_bps: i.tax_bps / 2, amount: h },
                TaxLine { label: "SGST".into(), rate_bps: i.tax_bps - i.tax_bps / 2, amount: h },
            ]
        }
        Treatment::ZeroRatedLut => {
            vec![TaxLine { label: "IGST (zero rated, LUT)".into(), rate_bps: 0, amount: 0 }]
        }
    };
    let tax = tax_lines.iter().map(|l| l.amount).sum::<i64>();
    Ok(Line {
        description: i.description.trim().into(),
        service: i.service.clone(),
        code: i.code.clone(),
        unit_minor: unit,
        qty: i.qty,
        discount_bps: i.discount_bps,
        tax_bps: i.tax_bps,
        subtotal,
        discount,
        taxable,
        tax,
        total: checked(taxable, tax)?,
        tax_lines,
    })
}

pub fn totals(lines: &[Line]) -> Result<Totals> {
    let mut t = Totals::default();
    for l in lines {
        t.subtotal = checked(t.subtotal, l.subtotal)?;
        t.discount = checked(t.discount, l.discount)?;
        t.taxable = checked(t.taxable, l.taxable)?;
        for x in &l.tax_lines {
            match t.tax_lines.iter_mut().find(|y| y.label == x.label && y.rate_bps == x.rate_bps) {
                Some(y) => y.amount = checked(y.amount, x.amount)?,
                None => t.tax_lines.push(x.clone()),
            }
        }
    }
    t.tax = t.tax_lines.iter().map(|l| l.amount).sum();
    t.total = checked(t.taxable, t.tax)?;
    Ok(t)
}

pub fn price(inputs: &[LineInput], currency: &str, t: Treatment) -> Result<(Vec<Line>, Totals)> {
    if inputs.is_empty() || inputs.len() > 200 {
        return Err(Error::invalid("A document has between 1 and 200 lines."));
    }
    let lines = inputs.iter().map(|i| line(i, currency, t)).collect::<Result<Vec<_>>>()?;
    let tot = totals(&lines)?;
    Ok((lines, tot))
}

/// `num/den` of every figure, each rounded half up on its own; tax stays the sum of its parts.
pub fn scale(t: &Totals, num: i64, den: i64) -> Result<Totals> {
    let s = |x: i64| chausar_kernel::money::div_round(x as i128 * num as i128, den as i128);
    let subtotal = s(t.subtotal)?;
    let taxable = s(t.taxable)?;
    let tax_lines = t
        .tax_lines
        .iter()
        .map(|l| Ok(TaxLine { label: l.label.clone(), rate_bps: l.rate_bps, amount: s(l.amount)? }))
        .collect::<Result<Vec<_>>>()?;
    let tax = tax_lines.iter().map(|l| l.amount).sum::<i64>();
    Ok(Totals { subtotal, discount: subtotal - taxable, taxable, tax, total: taxable + tax, tax_lines })
}
/// What is left of `whole` after `parts`, figure by figure, so the parts always add up exactly.
pub fn remainder(whole: &Totals, parts: &[Totals]) -> Totals {
    let mut r = whole.clone();
    for p in parts {
        r.subtotal -= p.subtotal;
        r.discount -= p.discount;
        r.taxable -= p.taxable;
        for x in &p.tax_lines {
            if let Some(y) = r.tax_lines.iter_mut().find(|y| y.label == x.label && y.rate_bps == x.rate_bps) {
                y.amount -= x.amount;
            }
        }
    }
    r.tax = r.tax_lines.iter().map(|l| l.amount).sum();
    r.total = r.taxable + r.tax;
    r
}

/// Canonical integer text at the boundary: digits only, no sign, no leading zero, not empty.
pub fn canonical_minor(text: &str) -> Result<i64> {
    let ok = !text.is_empty()
        && text.chars().all(|c| c.is_ascii_digit())
        && !(text.len() > 1 && text.starts_with('0'));
    if !ok {
        return Err(Error::invalid(format!("\"{text}\" is not an amount in minor units.")));
    }
    text.parse().map_err(|_| Error::invalid("That amount is too large."))
}

/// Which tax applies, in the old engine's order. The owner chooses; this only suggests.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct TaxContext {
    pub registered: bool,
    pub rate_bps: i64,
    /// ISO country of the business, such as IN.
    pub country: String,
    #[serde(default)]
    pub quote_stage: bool,
    #[serde(default)]
    pub client_country: Option<String>,
    #[serde(default)]
    pub lut_confirmed: bool,
    #[serde(default)]
    pub business_state: Option<String>,
    #[serde(default)]
    pub client_state: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct TaxSuggestion {
    pub treatment: Treatment,
    pub label: String,
    pub notes: Vec<String>,
}
pub fn suggest(c: &TaxContext) -> TaxSuggestion {
    let s =
        |t: Treatment, l: &str, notes: Vec<String>| TaxSuggestion { treatment: t, label: l.into(), notes };
    if !c.registered || c.rate_bps == 0 {
        return s(Treatment::None, "No tax", vec![]);
    }
    if c.country != "IN" {
        return s(Treatment::Single, "Tax", vec![]);
    }
    if c.quote_stage {
        return s(Treatment::Single, &format!("GST at {}", pct(c.rate_bps)), vec![]);
    }
    if c.client_country.as_deref().is_some_and(|x| x != "IN") {
        return if c.lut_confirmed {
            s(Treatment::ZeroRatedLut, "Zero rated under LUT", vec![])
        } else {
            s(Treatment::Igst, "IGST", vec![])
        };
    }
    match (&c.business_state, &c.client_state) {
        (Some(b), Some(cs)) if b != cs => s(Treatment::Igst, "IGST", vec![]),
        (_, None) => {
            s(Treatment::CgstSgst, "CGST and SGST", vec!["Place of supply taken as your own state.".into()])
        }
        _ => s(Treatment::CgstSgst, "CGST and SGST", vec![]),
    }
}
/// `1800` as "18%", `1250` as "12.5%".
pub fn pct(bps: i64) -> String {
    let (w, f) = (bps / 100, bps % 100);
    if f == 0 { format!("{w}%") } else { format!("{w}.{}%", format!("{f:02}").trim_end_matches('0')) }
}

pub use chausar_kernel::money::gstin_state;

#[cfg(test)]
mod golden {
    use super::*;
    fn li(unit: i64, qty: i64, tax: i64) -> LineInput {
        LineInput {
            description: "Work".into(),
            unit_minor: Some(unit),
            unit: None,
            qty,
            discount_bps: 0,
            tax_bps: tax,
            service: None,
            code: None,
        }
    }
    fn one(unit: i64, qty: i64, tax: i64, t: Treatment) -> Line {
        line(&li(unit, qty, tax), "INR", t).unwrap()
    }

    #[test]
    fn legacy_numbers() {
        let s = one(249_900, 1, 1800, Treatment::Single);
        assert_eq!((s.tax, s.total), (44_982, 294_882));
        let s = one(249_900, 1, 1800, Treatment::Igst);
        assert_eq!((s.tax, s.total), (44_982, 294_882));
        let s = one(249_900, 1, 1800, Treatment::CgstSgst);
        assert_eq!(s.tax_lines.iter().map(|l| l.amount).collect::<Vec<_>>(), vec![22_491, 22_491]);
        assert_eq!(s.total, 294_882);
        let s = one(249_900, 1, 1800, Treatment::ZeroRatedLut);
        assert_eq!((s.tax, s.total), (0, 249_900));
        let s = one(105, 1, 1800, Treatment::Single);
        assert_eq!((s.tax, s.total), (19, 124));
        let s = one(105, 1, 1800, Treatment::CgstSgst);
        assert_eq!((s.tax, s.total), (18, 123), "two halves of 9 sum to one less");
        let s = line(&li(3333, 3, 825), "USD", Treatment::Single).unwrap();
        assert_eq!((s.subtotal, s.tax, s.total), (9999, 825, 10_824));
        let s = line(&li(5000, 2, 1000), "JPY", Treatment::Single).unwrap();
        assert_eq!((s.subtotal, s.tax, s.total), (10_000, 1000, 11_000));
        let s = one(1, 1, 5000, Treatment::Single);
        assert_eq!((s.tax, s.total), (1, 2), "a tie rounds up");
        let mut d = li(100_000, 2, 1800);
        d.discount_bps = 1000;
        let s = line(&d, "INR", Treatment::Single).unwrap();
        assert_eq!((s.discount, s.taxable, s.tax, s.total), (20_000, 180_000, 32_400, 212_400));
        let s = one(100, 10_000, 10_000, Treatment::Single);
        assert_eq!(s.total, 2_000_000);
        let (_, t) = price(
            &[li(249_900, 1, 1800), li(249_900, 1, 1800), li(249_900, 1, 1800)],
            "INR",
            Treatment::Single,
        )
        .unwrap();
        assert_eq!((t.tax, t.total), (134_946, 884_646), "three months");
        let s = line(&li(15_000, 1, 0), "USD", Treatment::None).unwrap();
        assert_eq!(s.total, 15_000);
        let typed = LineInput { unit_minor: None, unit: Some("125".into()), ..li(0, 1, 0) };
        assert_eq!(line(&typed, "USD", Treatment::None).unwrap().total, 12_500);
        for bad in ["-1", "10.5", "007", ""] {
            assert!(canonical_minor(bad).is_err(), "{bad}");
        }
        assert_eq!(canonical_minor("294882").unwrap(), 294_882);
        assert!(line(&li(100, 1, 1800), "INR", Treatment::None).is_err(), "no tax means rate 0");
        assert!(line(&li(100, 0, 0), "INR", Treatment::None).is_err());
        assert!(line(&li(100, 10_001, 0), "INR", Treatment::None).is_err());
    }

    #[test]
    fn parts_add_up() {
        let (_, whole) = price(&[li(249_900, 3, 1800)], "INR", Treatment::CgstSgst).unwrap();
        let adv = scale(&whole, 3333, 10_000).unwrap();
        let mid = scale(&whole, 2500, 10_000).unwrap();
        let fin = remainder(&whole, &[adv.clone(), mid.clone()]);
        for (a, b) in
            [(adv.total + mid.total + fin.total, whole.total), (adv.tax + mid.tax + fin.tax, whole.tax)]
        {
            assert_eq!(a, b);
        }
        assert_eq!(adv.taxable + adv.tax, adv.total);
    }

    #[test]
    fn tax_choice_and_gstin() {
        let base = TaxContext {
            registered: true,
            rate_bps: 1800,
            country: "IN".into(),
            quote_stage: false,
            client_country: None,
            lut_confirmed: false,
            business_state: Some("29".into()),
            client_state: Some("27".into()),
        };
        assert_eq!(suggest(&base).treatment, Treatment::Igst);
        assert_eq!(
            suggest(&TaxContext { client_state: Some("29".into()), ..base.clone() }).treatment,
            Treatment::CgstSgst
        );
        let unknown = suggest(&TaxContext { client_state: None, ..base.clone() });
        assert_eq!(unknown.notes, vec!["Place of supply taken as your own state.".to_string()]);
        assert_eq!(
            suggest(&TaxContext { client_country: Some("US".into()), lut_confirmed: true, ..base.clone() })
                .treatment,
            Treatment::ZeroRatedLut
        );
        assert_eq!(
            suggest(&TaxContext { client_country: Some("US".into()), ..base.clone() }).treatment,
            Treatment::Igst
        );
        assert_eq!(suggest(&TaxContext { registered: false, ..base.clone() }).treatment, Treatment::None);
        assert_eq!(
            suggest(&TaxContext { country: "GB".into(), ..base.clone() }).treatment,
            Treatment::Single
        );
        assert_eq!(suggest(&TaxContext { quote_stage: true, ..base }).label, "GST at 18%");
        assert_eq!(pct(1250), "12.5%");
        assert_eq!(gstin_state("29ZZZZZ9999Z1Z4").unwrap(), "29");
        assert_eq!(gstin_state("27ZZZZZ9999Z1Z8").unwrap(), "27");
        assert!(gstin_state("29ZZZZZ9999Z1Z5").is_err());
    }
}
