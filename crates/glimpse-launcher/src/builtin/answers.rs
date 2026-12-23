use chrono::{DateTime, Local, TimeDelta};
use gettextrs::gettext;
use glimpse_dbus::calendar::{CalendarEvent, CalendarProvider};
use glimpse_dbus::weather::{
    WatchedPlace, WeatherProvider, WeatherProviderState, reading, wording,
};

use super::{hashed_key, matching, strings};
use crate::host::{
    ActionSpec, Effect, Group, Kind, Manifest, Plugin, PluginId, Query, RowSpec, Sink,
};

pub const ID: PluginId = "answers";

pub fn weather_row(state: &WeatherProviderState) -> Option<RowSpec> {
    if !state.available {
        return None;
    }
    let places = &state.status.as_ref()?.places;
    let place = places
        .iter()
        .find(|place| place.place == WatchedPlace::Here)
        .or_else(|| places.first())?;
    let current = place.current.as_ref()?;
    let value = reading(current.temperature);
    let mut title = wording(current.condition).unwrap_or_else(|| gettext("Weather"));
    if let Some(city) = &place.city {
        title = format!("{title} · {city}");
    }
    Some(RowSpec {
        keywords: strings(&["weather", "forecast", "temperature"]),
        relevance: 50.0,
        ..RowSpec::new(
            "weather",
            Kind::Answer {
                copy: value.clone(),
                value,
            },
            title,
        )
    })
}

pub fn agenda_rows(events: &[CalendarEvent], now: DateTime<Local>, clock: &str) -> Vec<RowSpec> {
    let today = now.date_naive();
    let mut todays: Vec<&CalendarEvent> = events
        .iter()
        .filter(|event| {
            let last = if event.end > event.start {
                event.end - TimeDelta::seconds(1)
            } else {
                event.start
            };
            event.start.with_timezone(&Local).date_naive() <= today
                && today <= last.with_timezone(&Local).date_naive()
                && (event.end > now || event.start >= now)
        })
        .collect();
    todays.sort_by_key(|event| event.start);
    todays
        .into_iter()
        .take(3)
        .map(|event| agenda_row(event, clock))
        .collect()
}

fn web(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}

fn agenda_row(event: &CalendarEvent, clock: &str) -> RowSpec {
    let join = event
        .meeting_url
        .clone()
        .filter(|url| web(url))
        .map(|url| ActionSpec::new("join", gettext("Join meeting"), Effect::Open(url)));
    let open = event
        .event_url
        .clone()
        .filter(|url| web(url))
        .map(|url| ActionSpec::new("open", gettext("Open event"), Effect::Open(url)));
    RowSpec {
        icon: Some("x-office-calendar-symbolic".to_owned()),
        accessory: Some(span(event, clock)),
        group: Some(Group::Today),
        keywords: strings(&["today", "calendar", "agenda"]),
        actions: join.into_iter().chain(open).collect(),
        ..RowSpec::new(
            hashed_key("event", &(&event.summary, event.start)),
            Kind::Menu,
            event.summary.clone(),
        )
    }
}

pub fn span(event: &CalendarEvent, clock: &str) -> String {
    if event.all_day {
        return gettext("All day");
    }
    format!(
        "{}–{}",
        event.start.with_timezone(&Local).format(clock),
        event.end.with_timezone(&Local).format(clock)
    )
}

pub struct Answers {
    weather: WeatherProvider,
    calendar: CalendarProvider,
}

impl Answers {
    pub fn new(weather: WeatherProvider, calendar: CalendarProvider) -> Self {
        Self { weather, calendar }
    }

    fn rows(&self) -> Vec<RowSpec> {
        let weather = weather_row(&self.weather.handle().subscribe().borrow());
        let clock = glimpse_config::clock(glimpse_config::twelve_hour());
        let agenda = agenda_rows(
            &self.calendar.handle().subscribe().borrow().events,
            Local::now(),
            clock,
        );
        weather.into_iter().chain(agenda).collect()
    }
}

impl Plugin for Answers {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: ID,
            title: gettext("Answers"),
            icon: "dialog-information-symbolic".to_owned(),
            prefix: None,
            priority: 78,
            global: true,
        }
    }

    async fn query(&self, query: Query, sink: Sink) {
        let rows = self.rows();
        if query.text.is_empty() {
            return sink.answer(&query, rows);
        }
        sink.answer(&query, matching(&query.text, rows));
    }
}

#[cfg(test)]
#[path = "../../tests/unit/builtin/answers.rs"]
pub(crate) mod tests;
