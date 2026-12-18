use super::Properties;
use chrono::{DateTime, TimeDelta, Utc};
use glimpse_utils::clean;
use serde::{Deserialize, Serialize};
use zbus::proxy::CacheProperties;
use zbus::zvariant::{DeserializeDict, SerializeDict, Type, Value};

use super::follower::{
    Follow, PropertyProvider, Provider, ProviderError, ProviderHandle, REASON, call,
};
use super::{epoch, optional_clean};

pub const GLIMPSE_CALENDAR_BUS_NAME: &str = "me.aresa.Glimpse.Calendar";
pub const GLIMPSE_CALENDAR_OBJECT_PATH: &str = "/me/aresa/Glimpse/Calendar";
pub const EVENT_CAP: usize = 512;
pub const SPAN: i64 = 400;
pub const SUMMARY: usize = 120;
pub const DETAIL: usize = 120;
pub const ORGANIZER: usize = 80;
pub const MEETING_URL: usize = 512;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarEvent {
    pub source: String,
    pub calendar: String,
    pub summary: String,
    pub location: String,
    pub description: String,
    pub meeting_url: Option<String>,
    pub event_url: Option<String>,
    pub organizer: Option<String>,
    pub guests: Option<GuestCounts>,
    pub tentative: bool,
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub all_day: bool,
    pub color: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuestCounts {
    pub total: u32,
    pub accepted: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CalendarEvents {
    pub events: Vec<CalendarEvent>,
    pub truncated_from: Option<DateTime<Utc>>,
    pub revision: u64,
}

#[derive(Debug, Clone, PartialEq, SerializeDict, DeserializeDict, Type, Value)]
#[zvariant(
    signature = "a{sv}",
    rename_all = "PascalCase",
    crate = "zbus::zvariant"
)]
pub struct GuestsWire {
    pub total: u32,
    pub accepted: u32,
}

#[derive(Debug, Clone, PartialEq, SerializeDict, DeserializeDict, Type, Value)]
#[zvariant(
    signature = "a{sv}",
    rename_all = "PascalCase",
    crate = "zbus::zvariant"
)]
pub struct CalendarEventWire {
    pub source: String,
    pub calendar: String,
    pub summary: String,
    pub location: String,
    pub description: String,
    pub meeting_url: Option<String>,
    pub event_url: Option<String>,
    pub organizer: Option<String>,
    pub guests: Option<GuestsWire>,
    pub tentative: bool,
    pub start_usec: i64,
    pub end_usec: i64,
    pub all_day: bool,
    pub color: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Value)]
#[zvariant(
    signature = "a{sv}",
    rename_all = "PascalCase",
    crate = "zbus::zvariant"
)]
pub struct CalendarSnapshot {
    pub reason: String,
    pub truncated: bool,
    pub truncated_from_usec: i64,
    pub entries: Vec<CalendarEventWire>,
    pub revision: u64,
}

pub type CalendarRange = (bool, i64, Vec<CalendarEventWire>);

#[zbus::proxy(
    interface = "me.aresa.Glimpse.Calendar1",
    default_service = "me.aresa.Glimpse.Calendar",
    default_path = "/me/aresa/Glimpse/Calendar"
)]
pub trait Calendar1 {
    fn events(&self, from_us: i64, to_us: i64) -> zbus::Result<CalendarRange>;
    fn refresh(&self) -> zbus::Result<()>;
}

impl Calendar1Proxy<'_> {
    pub async fn snapshot(&self) -> zbus::Result<CalendarProviderState> {
        CalendarProviderState::decode(super::get_all(self.inner()).await?)
            .map_err(zbus::Error::Failure)
    }
}

pub type CalendarProvider = Provider<CalendarProviderState>;
pub type CalendarProviderHandle = ProviderHandle<CalendarProviderState>;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CalendarProviderState {
    pub events: Vec<CalendarEvent>,
    pub truncated_from: Option<DateTime<Utc>>,
    pub available: bool,
    pub reason: Option<String>,
    pub revision: u64,
}

impl Follow for CalendarProviderState {
    type Proxy = Calendar1Proxy<'static>;
    type Error = CalendarProviderError;

    const NAME: &'static str = "calendar";

    fn lost(reason: String, previous: Option<&Self>) -> Self {
        Self {
            events: previous
                .map(|state| state.events.clone())
                .unwrap_or_default(),
            truncated_from: previous.and_then(|state| state.truncated_from),
            available: false,
            reason: Some(reason),
            revision: previous.map(|state| state.revision).unwrap_or_default(),
        }
    }

    fn reason(&self) -> Option<&str> {
        self.reason.as_deref()
    }
}

impl PropertyProvider for CalendarProviderState {
    const BUS_NAME: &'static str = GLIMPSE_CALENDAR_BUS_NAME;

    async fn build(
        connection: &zbus::Connection,
        owner: zbus::names::OwnedUniqueName,
    ) -> zbus::Result<Self::Proxy> {
        Calendar1Proxy::builder(connection)
            .destination(owner)?
            .cache_properties(CacheProperties::No)
            .build()
            .await
    }

    fn decode(snapshot: Properties) -> Result<Self, String> {
        let wire =
            CalendarSnapshot::try_from(Value::from(snapshot)).map_err(|error| error.to_string())?;
        decode_snapshot(wire)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum CalendarProviderError {
    #[error("calendar range is invalid: {0}")]
    InvalidRange(String),
    #[error("calendar provider unavailable: {0}")]
    Unavailable(String),
    #[error("calendar provider call timed out")]
    TimedOut,
    #[error("calendar provider call failed: {0}")]
    Call(String),
}

impl ProviderError for CalendarProviderError {
    fn unavailable(reason: String) -> Self {
        Self::Unavailable(reason)
    }
    fn timed_out() -> Self {
        Self::TimedOut
    }
    fn call(reason: String) -> Self {
        Self::Call(reason)
    }

    fn named(name: &str, reason: String) -> Option<Self> {
        match name {
            "me.aresa.Glimpse.Calendar1.Error.InvalidRange" => Some(Self::InvalidRange(reason)),
            "me.aresa.Glimpse.Calendar1.Error.Unavailable" => Some(Self::Unavailable(reason)),
            _ => None,
        }
    }
}

impl CalendarProviderHandle {
    pub async fn events(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<CalendarEvents, CalendarProviderError> {
        let range = call(
            self.proxy()
                .await?
                .events(from.timestamp_micros(), to.timestamp_micros()),
        )
        .await?;
        decode_range(range).map_err(CalendarProviderError::Call)
    }

    pub async fn refresh(&self) -> Result<(), CalendarProviderError> {
        call(self.proxy().await?.refresh()).await
    }
}

pub fn encode_snapshot(events: &CalendarEvents, reason: Option<&str>) -> CalendarSnapshot {
    let (truncated, truncated_from_usec, entries) = encode_range(events);
    CalendarSnapshot {
        reason: reason.unwrap_or_default().to_owned(),
        truncated,
        truncated_from_usec,
        entries,
        revision: events.revision,
    }
}

fn decode_snapshot(snapshot: CalendarSnapshot) -> Result<CalendarProviderState, String> {
    let events = decode_range((
        snapshot.truncated,
        snapshot.truncated_from_usec,
        snapshot.entries,
    ))?;
    Ok(CalendarProviderState {
        events: events.events,
        truncated_from: events.truncated_from,
        available: true,
        reason: optional_clean(snapshot.reason, REASON),
        revision: snapshot.revision,
    })
}

pub fn encode_range(events: &CalendarEvents) -> CalendarRange {
    (
        events.truncated_from.is_some(),
        events
            .truncated_from
            .map_or(0, |time| time.timestamp_micros()),
        events
            .events
            .iter()
            .take(EVENT_CAP)
            .map(encode_event)
            .collect(),
    )
}

pub fn decode_range(
    (truncated, truncated_from, entries): CalendarRange,
) -> Result<CalendarEvents, String> {
    Ok(CalendarEvents {
        events: entries
            .into_iter()
            .take(EVENT_CAP)
            .map(decode_event)
            .collect::<Result<_, _>>()?,
        truncated_from: truncated.then(|| epoch(truncated_from)).transpose()?,
        revision: 0,
    })
}

fn encode_event(event: &CalendarEvent) -> CalendarEventWire {
    CalendarEventWire {
        source: event.source.clone(),
        calendar: event.calendar.clone(),
        summary: event.summary.clone(),
        location: event.location.clone(),
        description: event.description.clone(),
        meeting_url: event.meeting_url.clone(),
        event_url: event.event_url.clone(),
        organizer: event.organizer.clone(),
        guests: event.guests.map(|g| GuestsWire {
            total: g.total,
            accepted: g.accepted,
        }),
        tentative: event.tentative,
        start_usec: event.start.timestamp_micros(),
        end_usec: event.end.timestamp_micros(),
        all_day: event.all_day,
        color: event.color.clone(),
    }
}

fn decode_event(event: CalendarEventWire) -> Result<CalendarEvent, String> {
    let start = epoch(event.start_usec)?;
    let end = bounded(start, epoch(event.end_usec)?);
    Ok(CalendarEvent {
        source: clean(&event.source, DETAIL),
        calendar: clean(&event.calendar, DETAIL),
        summary: clean(&event.summary, SUMMARY),
        location: clean(&event.location, DETAIL),
        description: clean(&event.description, DETAIL),
        meeting_url: event
            .meeting_url
            .and_then(|s| optional_clean(s, MEETING_URL)),
        event_url: event.event_url.and_then(|s| optional_clean(s, MEETING_URL)),
        organizer: event.organizer.and_then(|s| optional_clean(s, ORGANIZER)),
        guests: event.guests.map(|g| GuestCounts {
            total: g.total,
            accepted: g.accepted,
        }),
        tentative: event.tentative,
        start,
        end,
        all_day: event.all_day,
        color: event.color.and_then(|s| optional_clean(s, DETAIL)),
    })
}

fn bounded(start: DateTime<Utc>, end: DateTime<Utc>) -> DateTime<Utc> {
    let span = end
        .signed_duration_since(start)
        .max(TimeDelta::zero())
        .min(TimeDelta::days(SPAN));
    start.checked_add_signed(span).unwrap_or(start)
}

#[cfg(test)]
#[path = "../../tests/unit/clients/calendar.rs"]
pub(crate) mod tests;
