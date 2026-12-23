use super::*;

fn at(text: &str) -> glib::DateTime {
    glib::DateTime::from_iso8601(text, None).unwrap()
}

fn zone(label: &str, timezone: &str) -> ClockTimezone {
    ClockTimezone {
        label: label.to_owned(),
        timezone: timezone.to_owned(),
        note: None,
        icon: None,
    }
}

fn titles(rows: &[RowSpec]) -> Vec<&str> {
    rows.iter().map(|row| row.title.as_str()).collect()
}

#[test]
fn a_zone_row_shows_its_time_and_offset() {
    let zones = [zone("Tokyo", "Asia/Tokyo"), zone("Nowhere", "Not/AZone")];
    let rows = zone_rows(&zones, &at("2026-12-23T09:42:00Z"), false);
    assert_eq!(titles(&rows), ["Tokyo"]);
    assert_eq!(rows[0].accessory.as_deref(), Some("18:42 · +9h"));
    assert_eq!(rows[0].group, Some(Group::Clocks));
    assert_eq!(rows[0].actions[0].effect, Effect::Copy("18:42".to_owned()));
}

#[test]
fn another_day_is_named_and_half_hours_are_written() {
    let zones = [zone("Tokyo", "Asia/Tokyo")];
    let rows = zone_rows(&zones, &at("2026-12-23T20:00:00Z"), false);
    assert_eq!(rows[0].accessory.as_deref(), Some("05:00 · +9h · Tomorrow"));
    let here = at("2026-12-23T12:00:00Z");
    assert_eq!(offset(&here, &at("2026-12-23T08:30:00-03:30")), "-3h30");
    assert_eq!(offset(&here, &here), "0h");
}

#[test]
fn no_configured_clock_has_no_rows() {
    let clock = Clock::new(&Config::default());
    assert!(zone_rows(&clock.zones, &at("2026-12-23T09:42:00Z"), false).is_empty());
}

#[test]
fn a_city_matches_by_word_prefix_from_three_characters() {
    let now = at("2026-12-23T09:42:00Z");
    assert_eq!(titles(&city_rows("tokyo", &now, false)), ["Tokyo"]);
    assert_eq!(titles(&city_rows("new y", &now, false)), ["New York"]);
    assert!(city_rows("to", &now, false).is_empty());
    assert!(city_rows("okyo", &now, false).is_empty());
}
