use super::*;

#[test]
fn zone_search_finds_cities_with_spaces_and_caps_the_list() {
    assert!(matches("new york").contains(&Tz::America__New_York));
    assert_eq!(matches("").len(), SHOWN);
    assert!(matches("no such place").is_empty());
    assert_eq!(city(Tz::America__New_York), "New York");
}

#[test]
fn a_skipped_hour_has_no_instant_and_a_repeated_one_is_the_earlier() {
    let zone = Tz::Europe__London;
    let day = |month, day| NaiveDate::from_ymd_opt(2026, month, day).expect("a date");
    assert_eq!(instant(zone, day(3, 29), 1, 30), None);
    let first = Utc.with_ymd_and_hms(2026, 10, 25, 0, 30, 0).unwrap();
    assert_eq!(
        instant(zone, day(10, 25), 1, 30),
        Some(first.timestamp_micros())
    );
}
