use super::*;

#[test]
fn zone_search_finds_cities_with_spaces_and_caps_the_list() {
    assert!(matches("new york").contains(&Tz::America__New_York));
    assert_eq!(matches("").len(), SHOWN);
    assert!(matches("no such place").is_empty());
    assert_eq!(city(Tz::America__New_York), "New York");
}
