use super::*;

fn page() -> Page {
    let card = |id: &str, kind: &str, title: &str, x, w| json!({"id": id, "kind": kind, "title": title, "layout": {"x": x, "y": 0, "w": w, "h": 3}});
    let mut oven = card("oven", "text", "Oven", 0, 6);
    oven["options"] = json!({"text": "Heat at six"});
    let mut sales = card("sales", "bar", "Sales", 6, 6);
    sales["query"] = json!({"type": "invoice", "where": [{"field": "name", "op": "eq", "value": "Asha"}]});
    serde_json::from_value(json!({"id": "plan", "title": "Plan", "widgets": [oven, sales]})).unwrap()
}
fn cards(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|s| s.to_string()).collect()
}
/// Share these cards and use this answer. Gives the page and how much was left out.
fn answer(ids: &[&str], notes: bool, changes: Value) -> (Page, u32) {
    let (page, ids) = (page(), cards(ids));
    let shown = context(&page, &ids, notes, "", (Some("oven"), "Say seven")).unwrap();
    apply(&page, &ids, &shown, &json!({ "changes": changes })).unwrap()
}
fn edit(card: u32, field: &str, value: &str) -> Value {
    json!({"card": card, "field": field, "value": value})
}

#[test]
fn only_what_was_chosen_is_shared() {
    let page = page();
    let shown = context(&page, &cards(&["sales"]), false, " Shorter ", (Some("oven"), "Say seven")).unwrap();
    assert_eq!(
        json!(shown),
        json!({
            "request": "Shorter",
            "cards": [{"card": 1, "title": "Sales", "kind": "bar", "width": 6, "height": 3, "change_chart": true}],
            "comments": [{"card": 0, "text": "Say seven"}]
        })
    );
    // The numbers follow the page, not the order of choosing. A note's text needs its own yes.
    let both = cards(&["sales", "oven"]);
    let shown = context(&page, &both, false, "", (Some("oven"), "Say seven")).unwrap();
    assert_eq!((shown.cards[0].title.as_str(), shown.cards[0].note.as_deref()), ("Oven", None));
    assert_eq!(shown.comments[0].card, 1);
    let shown = context(&page, &both, true, "", (None, "Say seven")).unwrap();
    assert_eq!((shown.cards[0].note.as_deref(), shown.comments[0].card), (Some("Heat at six"), 0));
    assert!(context(&page, &cards(&["van"]), false, "", (None, "x")).is_err());
}

#[test]
fn good_changes_are_kept_and_the_rest_counted() {
    let (page, left_out) = answer(
        &["oven", "sales"],
        true,
        json!([
            edit(1, "title", " Ovens "),
            edit(1, "note", "Heat at seven"),
            edit(2, "chart", "line"),
            edit(0, "add_note", "Order flour"),
            // None of these can be used.
            edit(1, "title", "Twice"),
            edit(3, "title", "No such card"),
            edit(1, "chart", "bar"),
            edit(2, "note", "Not a note"),
            edit(1, "width", "5"),
            edit(2, "height", "tall"),
            edit(1, "add_note", "On a card"),
            edit(2, "title", "See https://example.test"),
            edit(2, "query", "everything"),
            json!({"card": 2, "field": "title", "value": "Extra", "query": {}}),
        ]),
    );
    assert_eq!(left_out, 10);
    assert_eq!(page.widgets.len(), 3);
    assert_eq!(
        (page.widgets[0].title.as_str(), &page.widgets[0].options["text"]),
        ("Ovens", &json!("Heat at seven"))
    );
    assert_eq!((page.widgets[1].title.as_str(), page.widgets[1].kind.as_str()), ("Sales", "line"));
    assert_eq!(page.widgets[1].query, self::page().widgets[1].query);
    assert_eq!(page.widgets[2].options, json!({"text": "Order flour"}).as_object().unwrap().clone());
    assert_eq!(page.widgets[2].layout, Layout { x: 0, y: 3, w: 12, h: 3 });
}

#[test]
fn a_card_that_was_not_shared_cannot_be_reached() {
    let (page, left_out) =
        answer(&["sales"], false, json!([edit(1, "title", "Takings"), edit(2, "title", "No")]));
    assert_eq!((page.widgets[0].title.as_str(), page.widgets[1].title.as_str()), ("Oven", "Takings"));
    assert_eq!(left_out, 1);
    // The text was not shared, so it cannot be written over unseen.
    assert_eq!(answer(&["oven"], false, json!([edit(1, "note", "Blank")])).1, 1);
}

#[test]
fn a_new_size_places_the_cards_again() {
    let (page, _) = answer(&["oven"], false, json!([edit(1, "width", "8"), edit(0, "add_note", "Next")]));
    let places: Vec<_> = page.widgets.iter().map(|w| (w.layout.x, w.layout.y, w.layout.w)).collect();
    assert_eq!(places, [(0, 0, 8), (0, 3, 6), (0, 6, 12)]);
    let mut doc = crate::doc::Doc { title: "Week".into(), pages: vec![page] };
    crate::doc::normalise(&mut doc).unwrap();
}

#[test]
fn an_answer_in_another_form_or_too_long_is_not_guessed_at() {
    let page = page();
    let shown = context(&page, &cards(&["oven"]), false, "", (None, "x")).unwrap();
    for bad in [Value::Null, json!("Ovens"), json!({"pages": []}), json!([])] {
        assert!(apply(&page, &cards(&["oven"]), &shown, &bad).is_err(), "{bad}");
    }
    let many: Vec<Value> = (0..30).map(|_| edit(9, "title", "x")).collect();
    assert_eq!(answer(&["oven"], false, json!(many)), (page, 30));
}
