use chrono::{DateTime, TimeDelta, TimeZone, Utc};
use glimpse_dbus::weather::{
    Condition, CurrentWeather, GeoCoordinates, PlaceWeather, UnitSystem, WeatherStatus,
};

use super::*;

fn place(watched: WatchedPlace, city: &str, temperature: f64) -> PlaceWeather {
    PlaceWeather {
        place: watched,
        coordinates: GeoCoordinates {
            latitude: 0.0,
            longitude: 0.0,
        },
        city: Some(city.to_owned()),
        country_code: None,
        utc_offset_seconds: 0,
        current: Some(CurrentWeather {
            observed_at: Utc::now(),
            condition: Condition::PartlyCloudy,
            is_day: true,
            temperature,
            apparent_temperature: None,
            humidity: None,
            wind_speed: None,
            wind_direction: None,
            precipitation: None,
        }),
        hours: Vec::new(),
        days: Vec::new(),
        alerts: Vec::new(),
    }
}

fn weather(available: bool, places: Vec<PlaceWeather>) -> WeatherProviderState {
    WeatherProviderState {
        status: Some(WeatherStatus {
            units: UnitSystem::Metric,
            places,
            updated_at: None,
        }),
        available,
        stale: false,
        reason: None,
        owner: true,
    }
}

#[test]
fn weather_row_reads_the_here_place() {
    let paris = place(
        WatchedPlace::Coordinates {
            latitude: 48.8,
            longitude: 2.3,
        },
        "Paris",
        20.0,
    );
    let berlin = place(WatchedPlace::Here, "Berlin", 12.4);

    let row = weather_row(&weather(true, vec![paris.clone(), berlin.clone()])).unwrap();

    assert_eq!(row.key, "weather");
    assert_eq!(
        row.kind,
        Kind::Answer {
            value: "12°".to_owned(),
            copy: "12°".to_owned()
        }
    );
    assert_eq!(row.title, "Partly cloudy · Berlin");
    assert_eq!(row.relevance, 50.0);
    assert!(weather_row(&weather(false, vec![berlin])).is_none());
    let row = weather_row(&weather(true, vec![paris])).unwrap();
    assert_eq!(row.title, "Partly cloudy · Paris");
}

fn at(day: u32, hour: u32) -> DateTime<Utc> {
    Local
        .with_ymd_and_hms(2026, 6, day, hour, 0, 0)
        .unwrap()
        .with_timezone(&Utc)
}

fn event(summary: &str, start: DateTime<Utc>, end: DateTime<Utc>) -> CalendarEvent {
    CalendarEvent {
        source: String::new(),
        calendar: String::new(),
        summary: summary.to_owned(),
        location: String::new(),
        description: String::new(),
        meeting_url: None,
        event_url: None,
        organizer: None,
        guests: None,
        tentative: false,
        start,
        end,
        all_day: false,
        color: None,
    }
}

#[test]
fn agenda_rows_keep_today_in_start_order() {
    let url = "https://meet.example/x".to_owned();
    let events = [
        event("yesterday", at(14, 10), at(14, 11)),
        CalendarEvent {
            meeting_url: Some(url.clone()),
            ..event("standup", at(15, 9), at(15, 10))
        },
        CalendarEvent {
            all_day: true,
            ..event("holiday", at(15, 0), at(16, 0))
        },
        event("tomorrow", at(16, 9), at(16, 10)),
    ];
    let now = at(15, 8).with_timezone(&Local);

    let rows = agenda_rows(&events, now, "%H:%M");

    let accessories: Vec<_> = rows.iter().map(|row| row.accessory.as_deref()).collect();
    assert_eq!(accessories, [Some("All day"), Some("09:00–10:00")]);
    assert_eq!(
        rows[1].actions,
        [ActionSpec::new("join", "Join meeting", Effect::Open(url))]
    );
    assert_eq!(span(&events[2], "%H:%M"), "All day");
}

#[test]
fn agenda_rows_are_the_next_three_ongoing_or_later_today() {
    let time = |hour, minute| at(15, hour) + TimeDelta::minutes(minute);
    let events = [
        event("ended", time(9, 0), time(9, 30)),
        event("ongoing", time(10, 30), time(11, 30)),
        event("two", time(14, 0), time(15, 0)),
        event("three", time(15, 0), time(16, 0)),
        event("four", time(16, 0), time(17, 0)),
    ];

    let rows = agenda_rows(&events, time(11, 0).with_timezone(&Local), "%H:%M");

    let titles: Vec<&str> = rows.iter().map(|row| row.title.as_str()).collect();
    assert_eq!(titles, ["ongoing", "two", "three"]);
    assert!(rows.iter().all(|row| row.group == Some(Group::Today)));
    assert!(agenda_rows(&events, time(18, 0).with_timezone(&Local), "%H:%M").is_empty());
}
