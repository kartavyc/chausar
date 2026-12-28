//! List prices, only for models whose price is published, read from the pages below on 2026-12-16.
//! A model that is not here has an unknown cost, never an estimate.
//!
//! - <https://developers.openai.com/api/docs/pricing> (standard tier)
//! - <https://platform.claude.com/docs/en/about-claude/pricing> (5-minute cache writes)
//! - <https://aistudio.google.com/docs/pricing> (paid standard tier)

use chausar_kernel::Ms;

/// Who publishes the price. Only their own address charges it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seller {
    OpenAi,
    Anthropic,
    Google,
}

/// Tokens of one request, split the way they are charged.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tokens {
    /// Read at the full price.
    pub fresh: u64,
    pub cached: u64,
    /// Read and stored in the provider's cache.
    pub written: u64,
    /// Including reasoning.
    pub output: u64,
}
impl Tokens {
    pub fn input(&self) -> u64 {
        self.fresh + self.cached + self.written
    }
}

/// Thousandths of a dollar per million tokens: input, cache read, cache write, output. Zero in the
/// cache columns means no such price is published.
type Rate = [u64; 4];
struct Price {
    seller: Seller,
    model: &'static str,
    /// Applies until this moment, when a change has been announced.
    until: Option<Ms>,
    base: Rate,
    /// For the whole request when its input is longer than this many tokens.
    long: Option<(u64, Rate)>,
}

const fn p(seller: Seller, model: &'static str, base: Rate) -> Price {
    Price { seller, model, until: None, base, long: None }
}
const fn l(seller: Seller, model: &'static str, base: Rate, over: u64, long: Rate) -> Price {
    Price { seller, model, until: None, base, long: Some((over, long)) }
}
/// 2027-01-01T00:00:00Z.
const Y2027: Ms = 1_798_761_600_000;
const K272: u64 = 272_000;
use Seller::{Anthropic as A, Google as G, OpenAi as O};

#[rustfmt::skip]
const PRICES: &[Price] = &[
    l(O, "gpt-6.3-astra", [8_000, 400, 10_000, 40_000], K272, [16_000, 800, 20_000, 60_000]),
    l(O, "gpt-6.2-astra", [8_000, 400, 10_000, 40_000], K272, [16_000, 800, 20_000, 60_000]),
    l(O, "gpt-6-astra", [10_000, 1_000, 12_500, 50_000], K272, [20_000, 2_000, 25_000, 75_000]),
    l(O, "gpt-6.2-sol", [2_000, 100, 2_500, 10_000], K272, [4_000, 200, 5_000, 15_000]),
    l(O, "gpt-6.1-sol", [2_000, 100, 2_500, 10_000], K272, [4_000, 200, 5_000, 15_000]),
    l(O, "gpt-6-sol", [2_000, 200, 2_500, 10_000], K272, [4_000, 400, 5_000, 15_000]),
    l(O, "gpt-6.1-terra", [1_000, 50, 1_250, 5_000], K272, [2_000, 100, 2_500, 7_500]),
    l(O, "gpt-6-luna", [100, 10, 125, 500], K272, [200, 20, 250, 750]),
    l(O, "gpt-5.6-sol", [5_000, 500, 6_250, 30_000], K272, [10_000, 1_000, 12_500, 45_000]),
    l(O, "gpt-5.6-terra", [2_000, 200, 2_500, 12_000], K272, [4_000, 400, 5_000, 18_000]),
    l(O, "gpt-5.6-luna", [200, 20, 250, 1_200], K272, [400, 40, 500, 1_800]),
    l(O, "gpt-5.5", [5_000, 500, 0, 30_000], K272, [10_000, 1_000, 0, 45_000]),
    l(O, "gpt-5.4", [2_500, 250, 0, 15_000], K272, [5_000, 500, 0, 22_500]),
    p(O, "gpt-5.4-mini", [750, 75, 0, 4_500]),
    p(O, "gpt-5.4-nano", [200, 20, 0, 1_250]),
    p(O, "gpt-5.2", [1_750, 175, 0, 14_000]),
    p(O, "gpt-5.1", [1_250, 125, 0, 10_000]),
    p(O, "gpt-4.1", [2_000, 500, 0, 8_000]),
    p(O, "gpt-4.1-mini", [400, 100, 0, 1_600]),
    p(O, "gpt-4o", [2_500, 1_250, 0, 10_000]),
    p(O, "gpt-4o-mini", [150, 75, 0, 600]),
    p(A, "claude-fable-5-2", [8_000, 200, 10_000, 40_000]),
    p(A, "claude-mythos-5-2", [8_000, 200, 10_000, 40_000]),
    p(A, "claude-fable-5-1", [10_000, 250, 12_500, 50_000]),
    p(A, "claude-mythos-5-1", [10_000, 250, 12_500, 50_000]),
    p(A, "claude-fable-5", [10_000, 1_000, 12_500, 50_000]),
    p(A, "claude-mythos-5", [10_000, 1_000, 12_500, 50_000]),
    p(A, "claude-opus-5-5", [4_000, 200, 5_000, 20_000]),
    p(A, "claude-opus-5", [5_000, 500, 6_250, 25_000]),
    p(A, "claude-opus-4-8", [5_000, 500, 6_250, 25_000]),
    p(A, "claude-opus-4-7", [5_000, 500, 6_250, 25_000]),
    p(A, "claude-opus-4-6", [5_000, 500, 6_250, 25_000]),
    p(A, "claude-opus-4-5", [5_000, 500, 6_250, 25_000]),
    p(A, "claude-sonnet-5-5", [2_000, 100, 2_500, 10_000]),
    p(A, "claude-sonnet-5", [2_000, 200, 2_500, 10_000]),
    p(A, "claude-sonnet-4-6", [3_000, 300, 3_750, 15_000]),
    l(A, "claude-haiku-5-5", [100, 10, 125, 500], 100_000, [500, 50, 625, 2_500]),
    p(A, "claude-haiku-4-5", [1_000, 100, 1_250, 5_000]),
    p(G, "gemini-4-carbon", [4_000, 200, 0, 20_000]),
    p(G, "gemini-4-neon", [3_000, 150, 0, 15_000]),
    p(G, "gemini-4-hydrogen", [1_500, 75, 0, 7_500]),
    l(G, "gemini-3.1-pro-preview", [2_000, 200, 0, 12_000], 200_000, [4_000, 400, 0, 18_000]),
    Price { until: Some(Y2027), ..p(G, "gemini-3.8-flash", [750, 75, 0, 3_750]) },
    p(G, "gemini-3.8-flash", [1_500, 150, 0, 7_500]),
    Price { until: Some(Y2027), ..p(G, "gemini-3.6-flash", [750, 75, 0, 3_750]) },
    p(G, "gemini-3.6-flash", [1_500, 150, 0, 7_500]),
    p(G, "gemini-3.5-flash-lite", [300, 30, 0, 2_500]),
];

/// `gpt-5.2` also covers `gpt-5.2-2025-12-11` and `claude-haiku-4-5-20251001`, but not `gpt-5.2-pro`.
pub(crate) fn same_model(listed: &str, asked: &str) -> bool {
    asked.strip_prefix(listed).is_some_and(|rest| {
        rest.is_empty()
            || rest.strip_prefix('-').is_some_and(|d| {
                d.len() >= 8 && d.starts_with("20") && d.chars().all(|c| c.is_ascii_digit() || c == '-')
            })
    })
}

/// List price of one request in millionths of a dollar, rounded up. `None` when it is not known.
pub(crate) fn cost(seller: Seller, model: &str, t: &Tokens, now: Ms, one_hour: bool) -> Option<u64> {
    let price = PRICES
        .iter()
        .find(|p| p.seller == seller && same_model(p.model, model) && p.until.is_none_or(|u| now < u))?;
    let rate = match &price.long {
        Some((over, long)) if t.input() > *over => long,
        _ => &price.base,
    };
    if (t.cached > 0 && rate[1] == 0) || (t.written > 0 && rate[2] == 0) {
        return None;
    }
    // All Anthropic breakpoints in one request use the same TTL.
    let write = if seller == Seller::Anthropic && one_hour { rate[0] * 2 } else { rate[2] };
    let sum = t.fresh * rate[0] + t.cached * rate[1] + t.written * write + t.output * rate[3];
    Some(sum.div_ceil(1000))
}

/// Maximum standard-tier price for the request, including any published longer
/// context rate and any announced increase while the request could be in flight.
pub(crate) fn maximum(seller: Seller, model: &str, input: u64, output: u64, now: Ms) -> Option<u64> {
    PRICES
        .iter()
        .filter(|p| p.seller == seller && same_model(p.model, model) && p.until.is_none_or(|u| now < u))
        .flat_map(|p| std::iter::once(p.base).chain(p.long.map(|(_, rate)| rate)))
        .map(|rate| (input * rate[0].max(rate[1]).max(rate[2]) + output * rate[3]).div_ceil(1000))
        .max()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn cost(seller: Seller, model: &str, t: &Tokens, now: Ms) -> Option<u64> {
        super::cost(seller, model, t, now, false)
    }
    #[test]
    fn documented_prices_only() {
        // The worked example on Anthropic's page: 10k fresh, 40k cached, 15k out is $0.348.
        let t = Tokens { fresh: 10_000, cached: 40_000, written: 0, output: 15_000 };
        assert_eq!(cost(A, "claude-opus-5-5", &t, 0), Some(348_000));
        assert_eq!(cost(A, "claude-haiku-4-5-20251001", &t, 0), Some(89_000));
        assert_eq!(cost(O, "gpt-5.2-pro", &t, 0), None, "a different model, not a dated one");
        assert_eq!(cost(O, "gpt-9", &t, 0), None);
        assert_eq!(cost(O, "claude-opus-5-5", &t, 0), None, "sold by someone else");
    }
    #[test]
    fn long_requests_and_announced_changes() {
        let t = |fresh| Tokens { fresh, ..Tokens::default() };
        assert_eq!(cost(O, "gpt-6-luna", &t(272_000), 0), Some(27_200));
        assert_eq!(cost(O, "gpt-6-luna", &t(272_001), 0), Some(54_401));
        assert_eq!(cost(G, "gemini-3.8-flash", &t(1_000_000), Y2027 - 1), Some(750_000));
        assert_eq!(cost(G, "gemini-3.8-flash", &t(1_000_000), Y2027), Some(1_500_000));
    }
}
