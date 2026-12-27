use super::*;

fn piece(text: &str, seen: bool, block: u32) -> Piece {
    Piece { text: text.into(), seen, why: String::new(), block }
}

#[test]
fn a_site_is_one_site_across_its_subdomains() {
    assert_eq!(site_of("https://pay.shop.example:8443/x?y"), "shop.example");
    assert_eq!(site_of("https://www.shop.co.in/a"), "shop.co.in");
    assert_eq!(site_of("http://127.0.0.1:5000/cart"), "127.0.0.1");
    assert_eq!(site_of("http://localhost:3000/"), "localhost");
}

#[test]
fn a_change_is_named_from_what_to_what() {
    let a = vec![Shown::new("Total", "INR 500.00"), Shown::new("Page text", "1 chair")];
    let b = vec![Shown::new("Total", "INR 20,000.00"), Shown::new("Page text", "1 chair")];
    assert_eq!(first_change(&a, &a), None);
    let c = first_change(&a, &b).unwrap();
    assert!(c.contains("500") && c.contains("20,000"), "{c}");
}

/// Finding 81: a payment's question states no price. It holds every line of the page with a number
/// or a word about money, whole and in the page's order, and says what could not be read.
#[test]
fn a_payment_states_no_price_and_holds_every_line_the_page_says() {
    let lines = [
        "Total Rs.20000",
        "Delivery Rs. 40",
        "rupees twenty thousand only",
        "₹450 each, quantity 40",
        "calculating…",
        "Subtotal",
    ];
    let r = Reading {
        pieces: vec![piece("Total Rs.20000", true, 1)],
        page: lines.iter().enumerate().map(|(i, l)| piece(l, true, i as u32)).collect(),
        fields: vec![Field {
            name: "amount".into(),
            kind: "hidden".into(),
            value: "20000".into(),
            seen: false,
            near: String::new(),
        }],
        risks: vec!["a picture lies over the total".into()],
        cut: true,
        hosts: vec!["pay.other.example".into()],
        ..Default::default()
    };
    let out = shown("Pay", true, "\"Pay\"", "shop.example", &r, 0);
    let says = out.iter().find(|s| s.label == "The page says").expect("the page's lines");
    assert_eq!(says.text, lines.join("\n"));
    assert!(out.iter().all(|s| s.label != "Total" && s.label != "Amounts on the page"));
    let unread = out.iter().find(|s| s.label == "What could not be read").expect("said").text.clone();
    for w in ["a picture", "too long", "pay.other.example"] {
        assert!(unread.contains(w), "{unread}");
    }
    // Any line that changes is another question.
    let mut r2 = r.clone();
    r2.page[1] = piece("Delivery Rs. 41", true, 1);
    let now = shown("Pay", true, "\"Pay\"", "shop.example", &r2, 0);
    assert!(first_change(&out, &now).is_some());
}
