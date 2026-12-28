use super::{FILE, Why, now_mark, put_back, read_file, sql_json, write};
use crate::{Clock, Home, Secret, testkit};
use rusqlite::types::ValueRef;
use serde_json::json;

#[test]
fn rollback_marks_cannot_preserve_or_restore_browser_signins() {
    let dir = tempfile::tempdir().unwrap();
    let k = testkit::open(Home::new(dir.path()), Clock::manual(testkit::START), vec![]);
    let name = "browser-saved-signin:776f726b:70726f66696c65:fixture";
    let normal = "provider:fixture:key";
    let fixture = Secret::new("synthetic-rollback-fixture");
    k.db()
        .write(|tx| {
            k.vault().put(tx, name, &fixture)?;
            k.vault().put(tx, normal, &fixture)
        })
        .unwrap();

    write(&k).unwrap();
    let current = read_file(&k, &k.home().root().join(FILE)).unwrap();
    assert_eq!(current.carried["secrets"].len(), 1);
    assert_eq!(current.carried["secrets"][0][0].1, json!({"t": normal}));
    let mut legacy = k.db().read(|c| now_mark(c, k.now())).unwrap();
    legacy.carried.get_mut("secrets").unwrap().push(vec![
        ("name".into(), json!({"t": name})),
        ("sealed".into(), sql_json(ValueRef::Blob(b"synthetic"))),
        ("updated_at".into(), json!({"i": k.now()})),
    ]);
    put_back(&k, Why::Behind, Some(&legacy), Some(&legacy), &[], &[], false).unwrap();
    assert!(k.vault().get(name).unwrap().is_none());
    assert!(k.vault().get(normal).unwrap().is_some());
}
