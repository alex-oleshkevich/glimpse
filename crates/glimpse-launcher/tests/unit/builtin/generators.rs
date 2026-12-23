use super::*;

#[test]
fn only_the_two_words_ask_for_a_value() {
    assert_eq!(parse("uuid"), Some(Request::Uuid));
    assert_eq!(parse("password"), Some(Request::Password(20)));
    assert_eq!(parse("password 32"), Some(Request::Password(32)));
    assert_eq!(parse("password 2000"), Some(Request::Password(128)));
    assert_eq!(parse("password 0"), Some(Request::Password(1)));
    assert_eq!(parse("password reset"), None);
    assert_eq!(parse("uuid 4"), None);
    assert_eq!(parse(""), None);
}

#[test]
fn a_password_has_the_asked_length_from_the_character_set() {
    for length in [20, 32, 128] {
        let value = password(length);
        assert_eq!(value.len(), length);
        assert!(value.bytes().all(|byte| CHARACTERS.contains(&byte)));
    }
}

#[test]
fn a_password_is_copied_as_a_secret() {
    let row = rows(Request::Password(20)).remove(0);
    assert_eq!(row.actions[0].effect, Effect::Secret(row.title));
}

#[test]
fn uuid_gives_both_versions_anew_each_time() {
    let (first, second) = (rows(Request::Uuid), rows(Request::Uuid));
    let version = |row: &RowSpec| Uuid::parse_str(&row.title).unwrap().get_version_num();
    assert_eq!((version(&first[0]), version(&first[1])), (4, 7));
    assert_ne!(first[0].title, second[0].title);
    assert_ne!(first[1].title, second[1].title);
    assert_eq!(
        first[0].actions[0].effect,
        Effect::Copy(first[0].title.clone())
    );
}
