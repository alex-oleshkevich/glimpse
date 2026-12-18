use super::*;
use chrono::TimeZone as _;

#[test]
fn the_bar_and_the_hero_round_the_same_way() {
    for value in [18.4, 18.5, -0.4, -3.6, 0.0] {
        assert_eq!(reading(value), format!("{}{DEGREE}", rounded(value)));
    }
    assert_eq!(rounded(18.5), "19");
    assert_eq!(rounded(-0.4), "0");
}

#[test]
fn wire_signatures_match_the_versioned_contract() {
    assert_eq!(CurrentWeatherWire::SIGNATURE, "a{sv}");
    assert_eq!(HourForecastWire::SIGNATURE, "a{sv}");
    assert_eq!(DayForecastWire::SIGNATURE, "a{sv}");
    assert_eq!(WeatherAlertWire::SIGNATURE, "a{sv}");
    assert_eq!(PlaceWeatherWire::SIGNATURE, "a{sv}");
}

#[test]
fn snapshots_round_trip_without_losing_domain_values() {
    let updated_at = Utc.with_ymd_and_hms(2026, 9, 14, 12, 0, 0).unwrap();
    let status = WeatherStatus {
        units: UnitSystem::Metric,
        places: vec![PlaceWeather {
            place: WatchedPlace::Location {
                name: "Vilnius, LT".to_owned(),
            },
            coordinates: GeoCoordinates {
                latitude: 54.7,
                longitude: 25.3,
            },
            city: Some("Vilnius".to_owned()),
            country_code: Some("LT".to_owned()),
            utc_offset_seconds: 7_200,
            current: Some(CurrentWeather {
                observed_at: updated_at,
                condition: Condition::Rain,
                is_day: true,
                temperature: 12.5,
                apparent_temperature: Some(11.0),
                humidity: Some(80),
                wind_speed: None,
                wind_direction: Some(270),
                precipitation: Some(0.4),
            }),
            hours: vec![HourForecast {
                time: updated_at,
                condition: Condition::Unknown,
                is_day: false,
                temperature: 3.2,
            }],
            days: vec![DayForecast {
                start: updated_at,
                condition: Condition::Rain,
                low: 0.1,
                high: 12.0,
                precipitation_chance: Some(0),
                sunrise: None,
                sunset: Some(updated_at),
            }],
            alerts: vec![WeatherAlert {
                severity: AlertSeverity::Unknown,
                headline: "Storm".into(),
                description: None,
                source: Some("Station".into()),
                starts_at: Some(updated_at),
                expires_at: None,
            }],
        }],
        updated_at: Some(updated_at),
    };

    let wire = encode_snapshot(&status, true, false, None);
    let place = Properties::try_from(Value::from(wire.places[0].clone())).unwrap();
    assert!(place.contains_key("Current"));
    assert!(!place.contains_key("RequestedLatitude"));
    let current = Properties::try_from(place["Current"].clone()).unwrap();
    assert!(current.contains_key("WindDirection"));
    assert!(!current.contains_key("WindSpeed"));
    let fields = Properties::try_from(Value::from(wire)).unwrap();
    let decoded = WeatherProviderState::decode(fields).unwrap();

    assert_eq!(decoded.status, Some(status));
    assert!(decoded.available);
    assert!(!decoded.stale);
    assert!(decoded.owner);
}

fn named_place(location: &str) -> PlaceWeatherWire {
    PlaceWeatherWire {
        kind: 2,
        requested_latitude: None,
        requested_longitude: None,
        requested_name: Some(location.to_owned()),
        latitude: 54.7,
        longitude: 25.3,
        city: None,
        country_code: None,
        utc_offset_sec: 0,
        current: None,
        hours: Vec::new(),
        days: Vec::new(),
        alerts: Vec::new(),
    }
}

#[test]
fn required_place_fields_depend_on_kind() {
    let mut place = named_place("Warsaw");
    place.requested_name = None;
    assert!(decode_place(place.clone()).is_err());
    place.kind = 1;
    place.requested_latitude = Some(52.0);
    assert!(decode_place(place.clone()).is_err());
    place.requested_longitude = Some(21.0);
    assert!(decode_place(place.clone()).is_ok());
    place.kind = 255;
    assert!(decode_place(place).is_err());
}

#[test]
fn a_watched_location_round_trips_unchanged_and_an_identifier_out_of_bounds_drops_its_place() {
    let at_cap = "n".repeat(CITY);
    let spaced = "Rio  de Janeiro, BR";
    let decoded = decode_snapshot(WeatherSnapshot {
        available: true,
        stale: false,
        reason: String::new(),
        updated_at_usec: 0,
        units: 0,
        places: vec![
            named_place(&"n".repeat(CITY + 1)),
            named_place("   "),
            named_place(&at_cap),
            named_place(spaced),
        ],
    })
    .unwrap();

    let names: Vec<WatchedPlace> = decoded
        .status
        .unwrap()
        .places
        .into_iter()
        .map(|place| place.place)
        .collect();
    assert_eq!(
        names,
        [
            WatchedPlace::Location { name: at_cap },
            WatchedPlace::Location {
                name: spaced.to_owned()
            },
        ]
    );
}

#[test]
fn untrusted_snapshot_text_and_collections_are_bounded() {
    let timestamp = 1_789_382_400_000_000;
    let alert = WeatherAlertWire {
        severity: 2,
        headline: "Storm\u{202e}gpj.exe".to_owned(),
        description: Some("  line\tone\nline two  ".to_owned()),
        source: Some(format!("{}\u{202e}", "s".repeat(SOURCE + 10))),
        starts_at_usec: None,
        expires_at_usec: None,
    };
    let place = PlaceWeatherWire {
        city: Some(format!("{}\u{202e}", "c".repeat(CITY + 10))),
        country_code: Some(format!("{}\u{202e}", "p".repeat(COUNTRY_CODE + 10))),
        hours: vec![
            HourForecastWire {
                time_usec: timestamp,
                condition: 0,
                is_day: true,
                temperature: 12.0
            };
            HOURS + 1
        ],
        days: vec![
            DayForecastWire {
                start_usec: timestamp,
                condition: 0,
                low: 5.0,
                high: 12.0,
                precipitation_chance: None,
                sunrise_usec: None,
                sunset_usec: None
            };
            DAYS + 1
        ],
        alerts: vec![alert; MOST_ALERTS + 1],
        ..named_place("Vilnius")
    };
    let decoded = decode_snapshot(WeatherSnapshot {
        available: true,
        stale: false,
        reason: format!("{}\u{202e}", "r".repeat(REASON + 10)),
        updated_at_usec: timestamp,
        units: 0,
        places: vec![place; MOST_PLACES + 1],
    })
    .unwrap();

    assert_eq!(
        decoded.reason.as_deref(),
        Some(format!("{}…", "r".repeat(REASON)).as_str())
    );
    let status = decoded.status.unwrap();
    assert_eq!(status.places.len(), MOST_PLACES);
    let place = &status.places[0];
    assert_eq!(
        place.city.as_deref(),
        Some(format!("{}…", "c".repeat(CITY)).as_str())
    );
    assert_eq!(place.country_code, None);
    assert_eq!(place.hours.len(), HOURS);
    assert_eq!(place.days.len(), DAYS);
    assert_eq!(place.alerts.len(), MOST_ALERTS);
    assert_eq!(place.alerts[0].headline, "Storm gpj.exe");
    assert_eq!(
        place.alerts[0].description.as_deref(),
        Some("line one line two")
    );
    assert_eq!(
        place.alerts[0].source.as_deref(),
        Some(format!("{}…", "s".repeat(SOURCE)).as_str())
    );
}
