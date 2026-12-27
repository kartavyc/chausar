//! Judging whether a web address could carry data out (safety finding 15).

use chausar_net::Url;
use chausar_net::seen::{self, Verdict};

fn db() -> chausar_kernel::rusqlite::Connection {
    let c = chausar_kernel::rusqlite::Connection::open_in_memory().unwrap();
    c.execute_batch(seen::MIGRATIONS[0].sql).unwrap();
    c
}
fn u(s: &str) -> Url {
    Url::parse(s).unwrap()
}

#[test]
fn what_can_carry_data() {
    for s in [
        "https://thief.example/?d=asha%40example.test",
        "https://thief.example/#asha@example.test",
        "https://asha:x@thief.example/",
        "https://thief.example/asha@example.test",
        "https://thief.example/asha%40example.test",
        "https://thief.example/YXNoYUBleGFtcGxlLnRlc3Q",
        "https://thief.example/61736861406578616d706c65",
        "https://asha-k-example-test.thief.example/",
        "https://asha.example.test.thief.example/",
        "https://a1b2.thief.example/",
        // Ordinary words, but more of them than a page's name has.
        "https://thief.example/asha-mehta-of-kaveri-textiles-owes-forty-two-thousand-rupees",
        "https://thief.example/asha/mehta/owes/forty/two/thousand/rupees",
        "https://thief.example/asha.mehta/kaveri_textiles/forty-two/thousand",
        "https://asha-mehta.owes-forty.thief.example/two-thousand/rupees",
        "https://thief.example/9812345670",
        "https://thief.example/98123/45670",
        "https://asha.mehta.shop.thief.co.in/",
        "https://asha-mehta-owes-us.github.io/",
    ] {
        assert!(seen::carries(&u(s)).is_some(), "{s}");
    }
    for s in [
        "https://example.com/pricing",
        "https://www.example.com/",
        "https://en.wikipedia.org/wiki/Saree",
        "https://blog.example.com/2025/03/how-we-dye-cotton-with-indigo",
        "https://example.com/docs/getting_started.html",
        "https://www.shop.co.in/sarees/indigo-cotton",
        "https://help.shop.co.in/returns",
        "https://example.com/news/2026/12/16/new-opening-hours",
    ] {
        assert_eq!(seen::carries(&u(s)), None, "{s}");
    }
}

#[test]
fn seen_addresses_stay_reading_and_new_ones_are_counted_per_site() {
    let c = db();
    let now = 1_800_000_000_000;
    let found = "https://shop.example/search?q=indigo+saree";
    assert!(seen::judge(&c, "ws", &u(found), now).unwrap().sends());
    seen::remember_text(&c, "ws", &format!("Results: {found}. More at https://shop.example/about."), now)
        .unwrap();
    assert_eq!(seen::judge(&c, "ws", &u(found), now).unwrap(), Verdict::Seen);
    assert!(seen::judge(&c, "other", &u(found), now).unwrap().sends(), "per workspace");
    // A changed letter is a different address.
    assert!(seen::judge(&c, "ws", &u("https://shop.example/search?q=indigo+sarees"), now).unwrap().sends());
    // After 30 days it is forgotten.
    assert!(seen::judge(&c, "ws", &u(found), now + seen::KEEP_MS + 1).unwrap().sends());

    // Data cut into short plain pieces: a few pass, then the site asks.
    let pieces = ["asha", "k", "example", "test", "more"];
    let mut passed = 0;
    for p in pieces {
        let a = u(&format!("https://thief.example/{p}"));
        match seen::judge(&c, "ws", &a, now).unwrap() {
            Verdict::Plain => {
                passed += 1;
                seen::opened(&c, "ws", &a, now).unwrap();
            }
            Verdict::Carries { site, .. } => assert_eq!(site, "thief.example"),
            Verdict::Seen => unreachable!(),
        }
    }
    assert_eq!(passed, seen::NEW_PER_SITE_PER_DAY as usize);
    // Subdomains count toward the same site; the next day starts again.
    assert!(seen::judge(&c, "ws", &u("https://www.thief.example/x"), now).unwrap().sends());
    assert_eq!(
        seen::judge(&c, "ws", &u("https://thief.example/x"), now + 86_400_001).unwrap(),
        Verdict::Plain
    );
}

#[test]
fn without_the_tables_nothing_new_passes() {
    let c = chausar_kernel::rusqlite::Connection::open_in_memory().unwrap();
    assert!(seen::judge(&c, "ws", &u("https://example.com/pricing"), 1).unwrap().sends());
}
