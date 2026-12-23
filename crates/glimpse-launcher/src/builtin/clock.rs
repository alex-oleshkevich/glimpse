use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gettextrs::gettext;
use glimpse_config::{AppletKind, ClockTimezone, Config};
use glimpse_widgets::{day_note, phase};
use tokio::task::JoinHandle;

use super::hashed_key;
use crate::host::{ActionSpec, Effect, Group, Kind, Manifest, Plugin, Query, RowSpec, Scope, Sink};

const CITY_MIN: usize = 3;

pub struct Clock {
    zones: Arc<[ClockTimezone]>,
    ticker: Mutex<Option<JoinHandle<()>>>,
}

impl Clock {
    pub fn new(config: &Config) -> Self {
        let zones = config
            .applets
            .values()
            .find_map(|applet| match &applet.kind {
                AppletKind::Clock(clock) => Some(clock.timezones.as_slice()),
                _ => None,
            })
            .unwrap_or_default();
        Self {
            zones: zones.into(),
            ticker: Mutex::default(),
        }
    }
}

pub fn zone_rows(zones: &[ClockTimezone], now: &glib::DateTime, twelve: bool) -> Vec<RowSpec> {
    zones
        .iter()
        .filter_map(|zone| {
            let row = row(
                hashed_key("zone", &(&zone.label, &zone.timezone)),
                &zone.label,
                &zone.timezone,
                zone.icon.as_deref().unwrap_or_default(),
                now,
                twelve,
            )?;
            Some(RowSpec {
                group: Some(Group::Clocks),
                ..row
            })
        })
        .collect()
}

pub fn city_rows(text: &str, now: &glib::DateTime, twelve: bool) -> Vec<RowSpec> {
    let query = text.trim().to_lowercase();
    if query.chars().count() < CITY_MIN {
        return Vec::new();
    }
    let mut seen = HashSet::new();
    chrono_tz::TZ_VARIANTS
        .iter()
        .filter_map(|zone| {
            let name = zone.name();
            let city = name.rsplit('/').next().unwrap_or(name).replace('_', " ");
            let lower = city.to_lowercase();
            let matched = lower.starts_with(&query)
                || lower
                    .match_indices([' ', '-'])
                    .any(|(at, _)| lower[at + 1..].starts_with(&query));
            if !matched || !seen.insert(lower) {
                return None;
            }
            row(hashed_key("city", &name), &city, name, "", now, twelve)
        })
        .collect()
}

pub fn offset(here: &glib::DateTime, there: &glib::DateTime) -> String {
    let minutes = (there.utc_offset().0 - here.utc_offset().0) / 60_000_000;
    let sign = match minutes.signum() {
        1 => "+",
        -1 => "-",
        _ => "",
    };
    let (hours, rest) = (minutes.abs() / 60, minutes.abs() % 60);
    match rest {
        0 => format!("{sign}{hours}h"),
        _ => format!("{sign}{hours}h{rest:02}"),
    }
}

fn row(
    key: String,
    label: &str,
    timezone: &str,
    icon: &str,
    now: &glib::DateTime,
    twelve: bool,
) -> Option<RowSpec> {
    let timezone = glib::TimeZone::from_identifier(Some(timezone))?;
    let there = now.to_timezone(&timezone).ok()?;
    let time = there
        .format(glimpse_config::clock(twelve))
        .ok()?
        .to_string();
    let mut accessory = format!("{time} · {}", offset(now, &there));
    if let Some(day) = day_note(now, &there) {
        accessory = format!("{accessory} · {day}");
    }
    Some(RowSpec {
        icon: phase(Some(&there), icon).map(str::to_owned),
        accessory: Some(accessory),
        actions: vec![ActionSpec::new("copy", gettext("Copy"), Effect::Copy(time))],
        ..RowSpec::new(key, Kind::Menu, label)
    })
}

impl Plugin for Clock {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: "clock",
            title: gettext("Time zones"),
            icon: "preferences-system-time-symbolic".to_owned(),
            prefix: None,
            priority: 72,
            global: true,
        }
    }

    async fn query(&self, query: Query, sink: Sink) {
        let rows = glib::DateTime::now_local().map_or_else(
            |_| Vec::new(),
            |now| {
                let twelve = glimpse_config::twelve_hour();
                match query.text.as_str() {
                    "" => zone_rows(&self.zones, &now, twelve),
                    text => city_rows(text, &now, twelve),
                }
            },
        );
        sink.answer(&query, rows);
    }

    fn visibility(&self, shown: bool, sink: Sink) {
        let Ok(mut ticker) = self.ticker.lock() else {
            return;
        };
        if let Some(task) = ticker.take() {
            task.abort();
        }
        if !shown || self.zones.is_empty() {
            return;
        }
        let zones = self.zones.clone();
        *ticker = Some(tokio::spawn(async move {
            loop {
                let seconds = glib::DateTime::now_local().map_or(0.0, |now| now.seconds());
                tokio::time::sleep(Duration::from_secs_f64((60.0 - seconds).max(0.1))).await;
                if let Ok(now) = glib::DateTime::now_local() {
                    let twelve = glimpse_config::twelve_hour();
                    sink.update(Scope::Root, zone_rows(&zones, &now, twelve));
                }
            }
        }));
    }
}

#[cfg(test)]
#[path = "../../tests/unit/builtin/clock.rs"]
pub(crate) mod tests;
