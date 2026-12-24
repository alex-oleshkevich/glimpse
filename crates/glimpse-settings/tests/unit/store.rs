use super::*;

#[test]
fn every_default_survives_the_trip_through_a_document() {
    let config = Config::default();
    assert_eq!(parse(&document(&config)).expect("parses"), config);
}

#[test]
fn a_refused_edit_leaves_the_store_as_it_was() {
    let store = Store::sample();
    let duration: Key = &["osd", "duration"];
    store
        .set(vec![(duration, Some(toml_edit::value(250)))])
        .expect_err("below the range");
    assert_eq!(*store.config(), Config::default());
    assert!(store.set_keys([duration]).is_empty());
}

#[test]
fn a_change_already_on_disk_is_not_written_again_when_the_window_closes() {
    let store = Store::sample();
    let steps: Key = &["idle", "profiles", "battery", "listeners"];
    let add: Edit = Arc::new(move |document| {
        seed(document, steps, &[] as &[u8])?;
        let mut table = toml_edit::Table::new();
        table.insert("timeout", toml_edit::value(60));
        table.insert("on-idle", toml_edit::value("true"));
        if let Some(list) =
            document["idle"]["profiles"]["battery"]["listeners"].as_array_of_tables_mut()
        {
            list.push(table);
        }
        Ok(())
    });
    store.state.borrow_mut().writing = vec![Arc::clone(&add)];
    store.disk.write(&[add]).expect("writes");
    store.gate().saved = true;
    let count = |document: DocumentMut| {
        item(&document, steps)
            .and_then(Item::as_array_of_tables)
            .map_or(0, toml_edit::ArrayOfTables::len)
    };
    assert_eq!(count(store.user()), 1);
    store.flush();
    assert_eq!(count(store.disk.user()), 1);
}
