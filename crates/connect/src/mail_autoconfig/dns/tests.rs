use super::*;
use serde_json::json;

fn strings(rows: &[&str]) -> Vec<String> {
    rows.iter().map(ToString::to_string).collect()
}

#[test]
fn only_the_requested_complete_rrset_or_its_bounded_alias_is_eligible() {
    let query = "_imaps._tcp.shop.example";
    let alias = "_IMAPS._TCP.host.example.";
    let packet = json!({
        "Status": 0, "TC": false, "Question": [{"name":"_IMAPS._tcp.Shop.Example.", "type": SRV}],
        "Answer": [
            {"name":query,"type":5,"data":alias},
            {"name":"elsewhere.example","type":SRV,"data":"0 0 993 unrelated.example."},
            {"name":alias,"type":MX,"data":"0 0 993 unrelated.example."},
            {"name":alias,"type":SRV,"data":"0 0 993 imap.host.example."}
        ]
    });
    let parse = |value: &serde_json::Value| records(&serde_json::to_vec(value).unwrap(), query, SRV);
    assert_eq!(parse(&packet).unwrap(), ["0 0 993 imap.host.example."]);
    assert!(records(b"bad json", query, SRV).is_none());
    for (key, value) in [
        ("Status", json!(2)),
        ("TC", json!(true)),
        ("Question", json!([])),
        ("Question", json!([{"name":query,"type":MX}])),
        ("Question", json!([{"name":alias,"type":SRV}])),
        ("Answer", json!(vec![packet["Answer"][0].clone(); 65])),
        ("Answer", json!([{"name":query,"type":5,"data":query}])),
        ("Answer", json!([{"name":query,"type":5,"data":"_imaps._tcp.mail.local"}])),
        (
            "Answer",
            json!([{"name":query,"type":5,"data":alias},{"name":query,"type":SRV,"data":"0 0 993 imap.example."}]),
        ),
    ] {
        let mut broken = packet.clone();
        broken[key] = value;
        assert!(parse(&broken).is_none(), "{key}");
    }
}

#[test]
fn priority_precedes_transport_preference_then_weights_apply_to_exact_peers() {
    let implicit = service(
        &strings(&[
            "50 65535 993 backup.example.",
            "5 1 993 one.example.",
            "5 3 993 two.example.",
            "5 0 993 zero.example.",
        ]),
        993,
    );
    let equal = service(&strings(&["5 65535 143 start.example."]), 143);
    for (ticket, host) in [(0, "zero.example"), (1, "one.example"), (2, "two.example"), (4, "two.example")] {
        let selected = choose(&implicit, &equal, |max| {
            assert_eq!(max, 4);
            ticket
        })
        .unwrap();
        assert_eq!(selected.host, host);
    }
    let preferred = service(&strings(&["1 0 143 read.example.", "1 0 143 other.example."]), 143);
    assert_eq!(choose(&implicit, &preferred, |max| max).unwrap().host, "other.example");
    assert!(choose(&Service::default(), &Service::default(), |_| unreachable!()).is_none());
}

#[test]
fn bad_fields_transport_mismatches_and_disabled_services_are_never_suggested() {
    for record in [
        "0 1 993",
        "0 0 993 x.example. more",
        "0 0 143 imap.example.",
        "0 0 65536 imap.example.",
        "-1 0 993 imap.example.",
        "+1 0 993 imap.example.",
        "1 65536 993 imap.example.",
        "1 1 993 user@imap.example.",
        "0 0 993 127.1.",
        "0 0 993 imap.internal.",
        "0 0 993 imap.example..",
    ] {
        assert!(service(&strings(&[record]), 993).targets.is_empty(), "{record}");
    }
    let disabled = service(&strings(&["0 1 465 mail.example.", "0 0 0 ."]), 465);
    assert!(disabled.disabled && disabled.targets.is_empty());
}

#[test]
fn mx_uses_only_an_unambiguous_preferred_provider_and_never_a_delivery_server() {
    let find = |rows: &[&str]| provider(&strings(rows), "shop.example");
    for (rows, expected) in [
        (
            vec!["50 mx.backup.example.", "10 MX.Provider.Example.", "10 mx2.provider.example."],
            "provider.example",
        ),
        (vec!["1 smtp.google.com."], "gmail.com"),
        (vec!["5 alt1.aspmx.l.google.com.", "1 aspmx.l.google.com."], "gmail.com"),
        (vec!["10 in1-smtp.messagingengine.com."], "fastmail.com"),
        (vec!["10 smtp.google.com.other.example."], "google.com.other.example"),
        (vec!["10 mail.provider.co.uk."], "provider.co.uk"),
    ] {
        assert_eq!(find(&rows).as_deref(), Some(expected));
    }
    for rows in [
        vec![],
        vec!["0 ."],
        vec!["0 .", "5 mx.provider.example."],
        vec!["1 mail.shop.example."],
        vec!["10 mx.a.example.", "10 mx.b.example."],
        vec!["5 mail.local."],
        vec!["-1 a.foo.example."],
        vec!["1 one.example."],
        vec!["1 mx.provider.example. extra"],
        vec!["0 127.0.0.1."],
    ] {
        assert!(find(&rows).is_none(), "{rows:?}");
    }
}
