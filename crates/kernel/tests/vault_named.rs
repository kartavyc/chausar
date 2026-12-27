use chausar_kernel::{Secret, Vault, testkit};

#[tokio::test]
async fn removing_a_scoped_name_never_removes_a_neighbor() {
    let k = testkit::kernel(vec![]).await;
    let here = "site:one:link";
    let neighbor = "site:one:link:other";
    let elsewhere = "site:two:link";
    k.db()
        .write(|tx| {
            for name in [here, neighbor, elsewhere] {
                k.vault().put(tx, name, &Secret::new("invented"))?;
            }
            assert!(Vault::remove_named(tx, here)?);
            assert!(!Vault::remove_named(tx, here)?);
            Ok(())
        })
        .unwrap();
    assert!(k.vault().get(here).unwrap().is_none());
    for name in [neighbor, elsewhere] {
        assert!(k.vault().get(name).unwrap().is_some());
    }
}
