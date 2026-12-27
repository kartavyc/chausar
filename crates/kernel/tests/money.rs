use chausar_kernel::Money;
use proptest::prelude::*;

fn inr(m: i64) -> Money {
    Money::new(m, "INR").unwrap()
}

#[test]
fn golden() {
    // GST vectors carried over from the old engine: 2,499.00 at 18% is 449.82.
    assert_eq!(inr(249_900).bps(1800).unwrap(), inr(44_982));
    assert_eq!(inr(-249_900).bps(1800).unwrap(), inr(-44_982));
    assert_eq!(inr(1).bps(5000).unwrap(), inr(1), "half rounds away from zero");
    assert_eq!(Money::parse("₹1,00,000.50", "INR").unwrap(), inr(10_000_050));
    assert_eq!(inr(10_000_050).display(), "₹1,00,000.50");
    assert_eq!(Money::new(123_456_789, "USD").unwrap().display(), "$1,234,567.89");
    assert_eq!(Money::new(1500, "JPY").unwrap().display(), "JPY 1,500");
    assert!(Money::parse("10.505", "INR").is_err(), "never rounds what someone typed");
    assert!(Money::parse("-", "INR").is_err());
    assert!(inr(1).add(&Money::new(1, "USD").unwrap()).is_err());
    assert!(inr(1).times(i64::MAX).is_err());
}

#[test]
fn an_amount_is_read_for_certain_or_refused() {
    let read = |t: &str| Money::parse(t, "INR").map(|m| m.minor).ok();
    for t in [
        "500",
        "500.00",
        " ₹500 ",
        "₹ 500",
        "Rs. 500",
        "Rs.500",
        "rs 500",
        "INR 500",
        "500 INR",
        "500/-",
        "Rs. 500/-",
        "+500",
        "500 rupees",
    ] {
        assert_eq!(read(t), Some(50_000), "{t}");
    }
    for t in
        ["-500", "−500", "- 500", "(500)", "( 500.00 )", "-₹500", "₹-500", "₹ −500", "(₹500)", "-Rs. 500.00"]
    {
        assert_eq!(read(t), Some(-50_000), "money out stays money out: {t}");
    }
    assert_eq!(read("Rs. 50"), Some(5_000), "the point of Rs. is not a decimal point");
    assert_eq!(read("12.5"), Some(1_250));
    assert_eq!(read(".50"), Some(50));
    assert_eq!(read("1 00 000.50"), Some(10_000_050));
    assert_eq!(read("1,000,000"), Some(100_000_000));
    for t in [
        "",
        "-",
        "()",
        "₹",
        ".",
        "12 to 15",
        "3 of 40",
        "1e5",
        "500 DR",
        "500 CR",
        "$500",
        "USD 500",
        "₹₹500",
        "--500",
        "(-500)",
        "500-",
        "12,50",
        "1.234,56",
        "1,2,3",
        ",500",
        "500,",
        "1,,000",
        "1.2 crore",
        "5 lakh",
        "2026-12-16",
        "1.2.3",
        "five hundred",
        "५००",
    ] {
        assert_eq!(read(t), None, "refused, not guessed: {t}");
    }
    assert_eq!(Money::parse("$1,234.50", "USD").unwrap().minor, 123_450);
    assert!(Money::parse("₹500", "USD").is_err(), "another currency is not this one");
    assert_eq!(Money::parse("JPY 1,500.00", "JPY").unwrap().minor, 1_500);
    assert_eq!(Money::parse("1.234", "KWD").unwrap().minor, 1_234);
}

proptest! {
    #[test]
    fn splitting_never_loses_a_paisa(minor in -1_000_000_000_i64..1_000_000_000, parts in 1_usize..200) {
        let shares = inr(minor).split(parts).unwrap();
        prop_assert_eq!(shares.iter().map(|s| s.minor).sum::<i64>(), minor);
        let (lo, hi) = (shares.iter().map(|s| s.minor).min().unwrap(), shares.iter().map(|s| s.minor).max().unwrap());
        prop_assert!(hi - lo <= 1);
    }
    #[test]
    fn display_parses_back(minor in -9_000_000_000_000_i64..9_000_000_000_000) {
        prop_assert_eq!(Money::parse(&inr(minor).display(), "INR").unwrap(), inr(minor));
    }
}
