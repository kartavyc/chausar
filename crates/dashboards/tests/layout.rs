//! All pages remain addressable even when a generator reuses a page id.
use chausar_dashboards::doc::{Doc, normalise};
use serde_json::json;

#[test]
fn a_duplicate_or_missing_id_cannot_steal_another_pages_existing_link() {
    let mut d: Doc = serde_json::from_value(json!({"title":"Monday","pages":[
        {"id":"sales","title":"Sales"},{"id":"sales","title":"New"},
        {"id":"new_2","title":"Later"},{"title":"New"}
    ]}))
    .unwrap();
    normalise(&mut d).unwrap();
    assert_eq!(d.pages[0].id, "sales");
    assert_eq!(d.pages[2].id, "new_2");
    let ids = d.pages.iter().map(|p| p.id.as_str()).collect::<std::collections::HashSet<_>>();
    assert_eq!(ids.len(), 4);
    let before = d.clone();
    normalise(&mut d).unwrap();
    assert_eq!(d, before);
}

#[test]
fn an_out_of_range_position_cannot_overflow_when_laying_out_other_cards() {
    let doc = |x: u32, y: u32| {
        serde_json::from_value::<Doc>(json!({"title":"Monday","pages":[{"title":"Sales","widgets":[
            {"kind":"text","title":"Next","layout":{"x":x,"y":y,"w":6,"h":2}},
            {"kind":"text","title":"More"}
        ]}]}))
        .unwrap()
    };
    for mut d in [doc(u32::MAX, 0), doc(0, u32::MAX)] {
        assert!(normalise(&mut d).is_err());
    }
    let mut d = doc(0, u32::MAX - 2);
    normalise(&mut d).unwrap();
    assert!(d.pages[0].widgets[1].layout.y < 1000);
}
