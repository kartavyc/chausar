//! Exact money. Integer minor units only; no floating point anywhere near an amount.

use crate::error::{Error, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

mod price_sentence;

/// GSTIN check: format plus the mod-36 checksum. Returns the two-digit state code.
pub fn gstin_state(gstin: &str) -> Result<String> {
    const A: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let g = gstin.trim().to_ascii_uppercase();
    let b = g.as_bytes();
    let shape = b.len() == 15
        && b[..2].iter().all(u8::is_ascii_digit)
        && b[2..7].iter().all(u8::is_ascii_uppercase)
        && b[7..11].iter().all(u8::is_ascii_digit)
        && b[11].is_ascii_uppercase()
        && (b[12].is_ascii_uppercase() || (b'1'..=b'9').contains(&b[12]))
        && b[13] == b'Z'
        && (b[14].is_ascii_uppercase() || b[14].is_ascii_digit());
    if !shape {
        return Err(Error::invalid(format!("\"{gstin}\" is not a GSTIN.")));
    }
    let mut sum = 0u32;
    for (i, ch) in b[..14].iter().enumerate() {
        let code = A.iter().position(|a| a == ch).unwrap_or(0) as u32;
        let p = code * if i % 2 == 0 { 1 } else { 2 };
        sum += p / 36 + p % 36;
    }
    let check = A[((36 - sum % 36) % 36) as usize];
    if check != b[14] {
        return Err(Error::invalid(format!("\"{gstin}\" has a wrong check character.")));
    }
    Ok(g[..2].to_string())
}

/// Amounts stay inside JavaScript's exact integer range so the UI never loses a paisa.
pub const MAX_MINOR: i64 = 9_007_199_254_740_991;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Money {
    /// Amount in the currency's smallest unit (paise, cents).
    pub minor: i64,
    /// ISO 4217 code, upper case.
    pub currency: String,
}

/// Digits after the decimal point for a currency.
pub fn exponent(currency: &str) -> u32 {
    match currency {
        "JPY" | "KRW" | "VND" | "CLP" | "ISK" | "UGX" | "XAF" | "XOF" => 0,
        "BHD" | "KWD" | "OMR" | "JOD" | "TND" => 3,
        _ => 2,
    }
}

/// How people write a currency next to an amount, the longer ways first.
fn marks(code: &str) -> impl Iterator<Item = &str> {
    let known: &[&str] = match code {
        "INR" => &["rupees", "₹", "rs.", "rs"],
        "USD" => &["us$", "$"],
        "EUR" => &["€"],
        "GBP" => &["£"],
        _ => &[],
    };
    known.iter().copied().chain([code])
}
fn starts_with(s: &str, mark: &str) -> bool {
    s.get(..mark.len()).is_some_and(|x| x.eq_ignore_ascii_case(mark))
}
fn ends_with(s: &str, mark: &str) -> bool {
    s.len().checked_sub(mark.len()).and_then(|n| s.get(n..)).is_some_and(|x| x.eq_ignore_ascii_case(mark))
}

impl Money {
    pub fn new(minor: i64, currency: &str) -> Result<Self> {
        let currency = currency.trim().to_ascii_uppercase();
        if currency.len() != 3 || !currency.chars().all(|c| c.is_ascii_uppercase()) {
            return Err(Error::invalid("Use a three-letter currency code, such as INR."));
        }
        if minor.abs() > MAX_MINOR {
            return Err(Error::invalid("That amount is too large."));
        }
        Ok(Self { minor, currency })
    }
    pub fn zero(currency: &str) -> Result<Self> {
        Self::new(0, currency)
    }
    /// Reads an amount that somebody typed or that stands in a file: `1,00,000.50`, `₹499`, `Rs. 50/-`,
    /// `INR 20`, `-20`, `−20`, `(20.00)`. What cannot be read for certain is refused, never guessed:
    /// other words, another currency, two numbers, commas that group no thousands (`12,50`), and more
    /// decimals than the currency has.
    pub fn parse(text: &str, currency: &str) -> Result<Self> {
        let code = currency.trim().to_ascii_uppercase();
        let exp = exponent(&code) as usize;
        let bad = || Error::invalid(format!("\"{text}\" is not an amount."));
        let mut s = text.trim();
        let (mut neg, mut signed, mut marked) = (false, false, false);
        if let Some(inner) = s.strip_prefix('(').and_then(|x| x.strip_suffix(')')) {
            (s, neg, signed) = (inner.trim(), true, true);
        }
        // The sign and the currency may come in either order, each once.
        loop {
            if let Some(rest) = s.strip_prefix(['-', '\u{2212}', '+']).filter(|_| !signed) {
                (neg, signed) = (!s.starts_with('+'), true);
                s = rest.trim_start();
            } else if let Some(n) =
                marks(&code).find(|m| starts_with(s, m)).map(|m| m.len()).filter(|_| !marked)
            {
                marked = true;
                s = s[n..].trim_start();
            } else {
                break;
            }
        }
        if code == "INR" {
            s = s.strip_suffix("/-").unwrap_or(s).trim_end();
        }
        if let Some(m) = marks(&code).find(|m| ends_with(s, m)).filter(|_| !marked) {
            s = s[..s.len() - m.len()].trim_end();
        }
        let (whole, frac) = s.split_once('.').unwrap_or((s, ""));
        let digits = |t: &str| t.bytes().all(|b| b.is_ascii_digit());
        let groups: Vec<&str> = whole.split([',', ' ', '\u{a0}', '\u{202f}']).collect();
        let grouped = match groups.as_slice() {
            [_] => true,
            [first, middle @ .., last] => {
                (1..=3).contains(&first.len())
                    && middle.iter().all(|g| matches!(g.len(), 2 | 3))
                    && last.len() == 3
            }
            [] => false,
        };
        // Some files write every currency with two decimals: "1,500.00" yen is 1,500 yen.
        let frac = if exp == 0 && frac == "00" { "" } else { frac };
        if (whole.is_empty() && frac.is_empty())
            || !grouped
            || !groups.iter().all(|g| digits(g))
            || !digits(frac)
            || frac.len() > exp
        {
            return Err(bad());
        }
        let minor: i64 = format!("{}{frac:0<exp$}", groups.concat()).parse().map_err(|_| bad())?;
        Self::new(if neg { -minor } else { minor }, &code)
    }
    fn same(&self, other: &Money) -> Result<()> {
        if self.currency == other.currency {
            Ok(())
        } else {
            Err(Error::invalid(format!("Cannot combine {} with {}.", self.currency, other.currency)))
        }
    }
    pub fn add(&self, other: &Money) -> Result<Money> {
        self.same(other)?;
        Money::new(
            self.minor.checked_add(other.minor).ok_or_else(|| Error::invalid("That total is too large."))?,
            &self.currency,
        )
    }
    pub fn sub(&self, other: &Money) -> Result<Money> {
        self.same(other)?;
        Money::new(
            self.minor.checked_sub(other.minor).ok_or_else(|| Error::invalid("That total is too large."))?,
            &self.currency,
        )
    }
    pub fn times(&self, qty: i64) -> Result<Money> {
        Money::new(
            self.minor.checked_mul(qty).ok_or_else(|| Error::invalid("That total is too large."))?,
            &self.currency,
        )
    }
    /// `bps` basis points of this amount (1800 = 18%), rounded half away from zero.
    pub fn bps(&self, bps: i64) -> Result<Money> {
        Money::new(div_round(self.minor as i128 * bps as i128, 10_000)?, &self.currency)
    }
    /// Split without losing a unit: the remainder goes to the first shares.
    pub fn split(&self, parts: usize) -> Result<Vec<Money>> {
        if parts == 0 {
            return Err(Error::invalid("Split into at least one part."));
        }
        let n = parts as i64;
        let (base, rem) = (self.minor.div_euclid(n), self.minor.rem_euclid(n));
        (0..n).map(|i| Money::new(base + i64::from(i < rem), &self.currency)).collect()
    }
    /// Plain text with the grouping the currency's readers expect (lakhs for INR).
    pub fn display(&self) -> String {
        let exp = exponent(&self.currency);
        let pow = 10_u64.pow(exp);
        let abs = self.minor.unsigned_abs();
        let whole = (abs / pow).to_string();
        let mut groups: Vec<String> = Vec::new();
        let mut rest = whole.as_str();
        let mut size = 3;
        while rest.len() > size {
            groups.push(rest[rest.len() - size..].to_string());
            rest = &rest[..rest.len() - size];
            if self.currency == "INR" {
                size = 2;
            }
        }
        groups.push(rest.to_string());
        groups.reverse();
        let sign = if self.minor < 0 { "-" } else { "" };
        let symbol = match self.currency.as_str() {
            "INR" => "₹".to_string(),
            "USD" => "$".to_string(),
            "EUR" => "€".to_string(),
            "GBP" => "£".to_string(),
            c => format!("{c} "),
        };
        let frac = if abs.is_multiple_of(pow) {
            String::new()
        } else {
            format!(".{:0width$}", abs % pow, width = exp as usize)
        };
        format!("{sign}{symbol}{}{frac}", groups.join(","))
    }
}

/// Integer division rounded half away from zero.
pub fn div_round(num: i128, den: i128) -> Result<i64> {
    if den == 0 {
        return Err(Error::invalid("Cannot divide by zero."));
    }
    let (num, den) = if den < 0 { (-num, -den) } else { (num, den) };
    let q = (num.abs() * 2 + den) / (den * 2);
    i64::try_from(if num < 0 { -q } else { q }).map_err(|_| Error::invalid("That total is too large."))
}
