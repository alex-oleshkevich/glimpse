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
