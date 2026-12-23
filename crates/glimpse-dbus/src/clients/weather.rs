use super::Properties;
use chrono::{DateTime, Utc};
use gettextrs::gettext;
use glimpse_utils::clean;
use zbus::proxy::CacheProperties;
use zbus::zvariant::{DeserializeDict, SerializeDict, Type, Value};

use super::follower::{
    Follow, PropertyProvider, Provider, ProviderError, ProviderHandle, REASON, call,
};
use super::{epoch, optional_clean};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GeoCoordinates {
    pub latitude: f64,
    pub longitude: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "at", rename_all = "snake_case")]
pub enum WatchedPlace {
    Here,
    Coordinates { latitude: f64, longitude: f64 },
    Location { name: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnitSystem {
    Metric,
    Imperial,
}

/// Internally tagged so that `#[serde(other)]` is available: a daemon that learns a new condition
/// must not make an older panel fail to decode the whole payload. Adding a field is already safe,
/// adding a variant is not, and serde offers `other` only on a tagged enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "condition", rename_all = "snake_case")]
pub enum Condition {
    ClearSky,
    MainlyClear,
    PartlyCloudy,
    Overcast,
    Fog,
    Drizzle,
    FreezingDrizzle,
    LightRain,
    Rain,
    HeavyRain,
    FreezingRain,
    LightSnow,
    Snow,
    HeavySnow,
    SnowGrains,
    /// Rain and snow together. WMO 4677 has no code for it and Open-Meteo never sends it; met.no
    /// does, and mapping it onto freezing rain would print the wrong word for wet snow.
    Sleet,
    RainShowers,
    SnowShowers,
    Thunderstorm,
    ThunderstormWithHail,
    #[serde(other)]
    Unknown,
}

pub const DEGREE: &str = "°";

impl Condition {
    pub fn icon_name(self, is_day: bool) -> &'static str {
        match (self, is_day) {
            (Condition::ClearSky, true) => "weather-clear-symbolic",
            (Condition::ClearSky, false) => "weather-clear-night-symbolic",
            (Condition::MainlyClear | Condition::PartlyCloudy, true) => {
                "weather-few-clouds-symbolic"
            }
            (Condition::MainlyClear | Condition::PartlyCloudy, false) => {
                "weather-few-clouds-night-symbolic"
            }
            (Condition::Overcast, _) => "weather-overcast-symbolic",
            (Condition::Fog, _) => "weather-fog-symbolic",
            (Condition::Drizzle | Condition::FreezingDrizzle | Condition::LightRain, _) => {
                "weather-showers-scattered-symbolic"
            }
            (
                Condition::Rain
                | Condition::HeavyRain
                | Condition::FreezingRain
                | Condition::RainShowers,
                _,
            ) => "weather-showers-symbolic",
            (
                Condition::LightSnow
                | Condition::Snow
                | Condition::HeavySnow
                | Condition::SnowGrains
                | Condition::SnowShowers
                | Condition::Sleet,
                _,
            ) => "weather-snow-symbolic",
            (Condition::Thunderstorm | Condition::ThunderstormWithHail, _) => {
                "weather-storm-symbolic"
            }
            (Condition::Unknown, _) => "weather-severe-alert-symbolic",
        }
    }
}

/// The one rounding site. The bar and the hero both read it, so they cannot disagree by a degree.
pub fn rounded(value: f64) -> String {
    format!("{}", value.round() as i64)
}

pub fn reading(value: f64) -> String {
    format!("{}{DEGREE}", rounded(value))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlaceWeather {
    pub place: WatchedPlace,
    pub coordinates: GeoCoordinates,
    pub city: Option<String>,
    pub country_code: Option<String>,
    pub utc_offset_seconds: i32,
    pub current: Option<CurrentWeather>,
    pub hours: Vec<HourForecast>,
    pub days: Vec<DayForecast>,
    #[serde(default)]
    pub alerts: Vec<WeatherAlert>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CurrentWeather {
    pub observed_at: DateTime<Utc>,
    pub condition: Condition,
    pub is_day: bool,
    pub temperature: f64,
    pub apparent_temperature: Option<f64>,
    pub humidity: Option<u8>,
    pub wind_speed: Option<f64>,
    pub wind_direction: Option<u16>,
    pub precipitation: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HourForecast {
    pub time: DateTime<Utc>,
    pub condition: Condition,
    pub is_day: bool,
    pub temperature: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DayForecast {
    pub start: DateTime<Utc>,
    pub condition: Condition,
    pub low: f64,
    pub high: f64,
    pub precipitation_chance: Option<u8>,
    pub sunrise: Option<DateTime<Utc>>,
    pub sunset: Option<DateTime<Utc>>,
}

/// CAP (Common Alerting Protocol) severity, which is what national meteorological services
/// publish, rather than one country's advisory/watch/warning ladder. Internally tagged for the
/// same reason `Condition` is: `#[serde(other)]` is offered only on a tagged enum, so a provider
/// that learns a new severity must not make an older panel fail to decode the whole payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "severity", rename_all = "snake_case")]
pub enum AlertSeverity {
    Minor,
    Moderate,
    Severe,
    Extreme,
    #[serde(other)]
    Unknown,
}

/// The only prose in this payload that glimpse did not format itself. Every field carrying text is
/// third-party, arrives over the network, and is sanitised by the service before it gets here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeatherAlert {
    pub severity: AlertSeverity,
    pub headline: String,
    pub description: Option<String>,
    pub source: Option<String>,
    pub starts_at: Option<DateTime<Utc>>,
    pub expires_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeatherStatus {
    pub units: UnitSystem,
    pub places: Vec<PlaceWeather>,
    #[serde(default)]
    pub updated_at: Option<DateTime<Utc>>,
}

pub const GLIMPSE_WEATHER_BUS_NAME: &str = "me.aresa.Glimpse.Weather";
pub const GLIMPSE_WEATHER_OBJECT_PATH: &str = "/me/aresa/Glimpse/Weather";

const MOST_PLACES: usize = 8;
const HOURS: usize = 24;
const DAYS: usize = 10;
const MOST_ALERTS: usize = 4;
const HEADLINE: usize = 120;
const DESCRIPTION: usize = 600;
const SOURCE: usize = 60;
const CITY: usize = 120;
const COUNTRY_CODE: usize = 2;

#[derive(Debug, Clone, PartialEq, SerializeDict, DeserializeDict, Type, Value)]
#[zvariant(
    signature = "a{sv}",
    rename_all = "PascalCase",
    crate = "zbus::zvariant"
)]
pub struct CurrentWeatherWire {
    pub observed_at_usec: i64,
    pub condition: u8,
    pub is_day: bool,
    pub temperature: f64,
    pub apparent_temperature: Option<f64>,
    pub humidity: Option<u8>,
    pub wind_speed: Option<f64>,
    pub wind_direction: Option<u16>,
    pub precipitation: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, SerializeDict, DeserializeDict, Type, Value)]
#[zvariant(
    signature = "a{sv}",
    rename_all = "PascalCase",
    crate = "zbus::zvariant"
)]
pub struct HourForecastWire {
    pub time_usec: i64,
    pub condition: u8,
    pub is_day: bool,
    pub temperature: f64,
}

#[derive(Debug, Clone, PartialEq, SerializeDict, DeserializeDict, Type, Value)]
#[zvariant(
    signature = "a{sv}",
    rename_all = "PascalCase",
    crate = "zbus::zvariant"
)]
pub struct DayForecastWire {
    pub start_usec: i64,
    pub condition: u8,
    pub low: f64,
    pub high: f64,
    pub precipitation_chance: Option<u8>,
    pub sunrise_usec: Option<i64>,
    pub sunset_usec: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, SerializeDict, DeserializeDict, Type, Value)]
#[zvariant(
    signature = "a{sv}",
    rename_all = "PascalCase",
    crate = "zbus::zvariant"
)]
pub struct WeatherAlertWire {
    pub severity: u8,
    pub headline: String,
    pub description: Option<String>,
    pub source: Option<String>,
    pub starts_at_usec: Option<i64>,
    pub expires_at_usec: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, SerializeDict, DeserializeDict, Type, Value)]
#[zvariant(
    signature = "a{sv}",
    rename_all = "PascalCase",
    crate = "zbus::zvariant"
)]
pub struct PlaceWeatherWire {
    pub kind: u8,
    pub requested_latitude: Option<f64>,
    pub requested_longitude: Option<f64>,
    pub requested_name: Option<String>,
    pub latitude: f64,
    pub longitude: f64,
    pub city: Option<String>,
    pub country_code: Option<String>,
    pub utc_offset_sec: i32,
    pub current: Option<CurrentWeatherWire>,
    pub hours: Vec<HourForecastWire>,
    pub days: Vec<DayForecastWire>,
    pub alerts: Vec<WeatherAlertWire>,
}

#[derive(Debug, Clone, PartialEq, Value)]
#[zvariant(
    signature = "a{sv}",
    rename_all = "PascalCase",
    crate = "zbus::zvariant"
)]
pub struct WeatherSnapshot {
    pub available: bool,
    pub stale: bool,
    pub reason: String,
    pub updated_at_usec: i64,
    pub units: u8,
    pub places: Vec<PlaceWeatherWire>,
}

#[zbus::proxy(
    interface = "me.aresa.Glimpse.Weather1",
    default_service = "me.aresa.Glimpse.Weather",
    default_path = "/me/aresa/Glimpse/Weather"
)]
pub trait Weather1 {
    fn watch_place(
        &self,
        kind: u8,
        latitude: f64,
        longitude: f64,
        location: &str,
    ) -> zbus::Result<()>;
    fn refresh(&self) -> zbus::Result<()>;
}

impl Weather1Proxy<'_> {
    pub async fn snapshot(&self) -> zbus::Result<WeatherProviderState> {
        WeatherProviderState::decode(super::get_all(self.inner()).await?)
            .map_err(zbus::Error::Failure)
    }
}

pub type WeatherProvider = Provider<WeatherProviderState>;
pub type WeatherProviderHandle = ProviderHandle<WeatherProviderState>;

#[derive(Debug, Clone, PartialEq)]
pub struct WeatherProviderState {
    pub status: Option<WeatherStatus>,
    pub available: bool,
    pub stale: bool,
    pub reason: Option<String>,
    pub owner: bool,
}

impl Follow for WeatherProviderState {
    type Proxy = Weather1Proxy<'static>;
    type Error = WeatherProviderError;

    const NAME: &'static str = "weather";

    fn lost(reason: String, previous: Option<&Self>) -> Self {
        let status = previous.and_then(|state| state.status.clone());
        Self {
            stale: status
                .as_ref()
                .is_some_and(|status| !status.places.is_empty()),
            status,
            available: false,
            reason: Some(reason),
            owner: false,
        }
    }

    fn reason(&self) -> Option<&str> {
        self.reason.as_deref()
    }
}

impl PropertyProvider for WeatherProviderState {
    const BUS_NAME: &'static str = GLIMPSE_WEATHER_BUS_NAME;

    async fn build(
        connection: &zbus::Connection,
        owner: zbus::names::OwnedUniqueName,
    ) -> zbus::Result<Self::Proxy> {
        Weather1Proxy::builder(connection)
            .destination(owner)?
            .cache_properties(CacheProperties::No)
            .build()
            .await
    }

    fn decode(snapshot: Properties) -> Result<Self, String> {
        let wire =
            WeatherSnapshot::try_from(Value::from(snapshot)).map_err(|error| error.to_string())?;
        decode_snapshot(wire)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum WeatherProviderError {
    #[error("weather place is invalid: {0}")]
    InvalidPlace(String),
    #[error("weather place limit exceeded: {0}")]
    LimitExceeded(String),
    #[error("weather provider unavailable: {0}")]
    Unavailable(String),
    #[error("weather provider call timed out")]
    TimedOut,
    #[error("weather provider call failed: {0}")]
    Call(String),
}

impl ProviderError for WeatherProviderError {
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
            "me.aresa.Glimpse.Weather1.Error.InvalidPlace" => Some(Self::InvalidPlace(reason)),
            "me.aresa.Glimpse.Weather1.Error.LimitExceeded" => Some(Self::LimitExceeded(reason)),
            "me.aresa.Glimpse.Weather1.Error.Unavailable" => Some(Self::Unavailable(reason)),
            _ => None,
        }
    }
}

impl WeatherProviderHandle {
    pub async fn watch(&self, place: WatchedPlace) -> Result<(), WeatherProviderError> {
        let (kind, latitude, longitude, location) = place_wire(&place)?;
        tracing::debug!(place_kind = place_kind(&place), "renewing weather watch");
        call(
            self.proxy()
                .await?
                .watch_place(kind, latitude, longitude, &location),
        )
        .await
    }

    pub async fn refresh(&self) -> Result<(), WeatherProviderError> {
        tracing::debug!("requesting weather refresh");
        call(self.proxy().await?.refresh()).await
    }
}

pub fn encode_snapshot(
    status: &WeatherStatus,
    available: bool,
    stale: bool,
    reason: Option<&str>,
) -> WeatherSnapshot {
    WeatherSnapshot {
        available,
        stale,
        reason: reason.unwrap_or_default().to_owned(),
        updated_at_usec: status.updated_at.map_or(0, |time| time.timestamp_micros()),
        units: unit_code(status.units),
        places: status
            .places
            .iter()
            .take(MOST_PLACES)
            .map(encode_place)
            .collect(),
    }
}

fn decode_snapshot(snapshot: WeatherSnapshot) -> Result<WeatherProviderState, String> {
    let reason = clean(&snapshot.reason, REASON);
    Ok(WeatherProviderState {
        status: Some(WeatherStatus {
            units: decode_units(snapshot.units)?,
            places: snapshot
                .places
                .into_iter()
                .filter(|place| {
                    place.kind != 2 || place.requested_name.as_deref().is_none_or(is_location)
                })
                .take(MOST_PLACES)
                .map(decode_place)
                .collect::<Result<_, _>>()?,
            updated_at: optional_epoch(snapshot.updated_at_usec)?,
        }),
        available: snapshot.available,
        stale: snapshot.stale,
        reason: (!reason.is_empty()).then_some(reason),
        owner: true,
    })
}

fn encode_place(place: &PlaceWeather) -> PlaceWeatherWire {
    let (kind, requested_latitude, requested_longitude, requested_name) = match &place.place {
        WatchedPlace::Here => (0, None, None, None),
        WatchedPlace::Coordinates {
            latitude,
            longitude,
        } => (1, Some(*latitude), Some(*longitude), None),
        WatchedPlace::Location { name } => (2, None, None, Some(name.clone())),
    };
    PlaceWeatherWire {
        kind,
        requested_latitude,
        requested_longitude,
        requested_name,
        latitude: place.coordinates.latitude,
        longitude: place.coordinates.longitude,
        city: place.city.clone(),
        country_code: place.country_code.clone(),
        utc_offset_sec: place.utc_offset_seconds,
        current: place.current.as_ref().map(encode_current),
        hours: place.hours.iter().take(HOURS).map(encode_hour).collect(),
        days: place.days.iter().take(DAYS).map(encode_day).collect(),
        alerts: place
            .alerts
            .iter()
            .take(MOST_ALERTS)
            .map(encode_alert)
            .collect(),
    }
}

fn decode_place(place: PlaceWeatherWire) -> Result<PlaceWeather, String> {
    let watched = match place.kind {
        0 => WatchedPlace::Here,
        1 => {
            let latitude = place
                .requested_latitude
                .ok_or("missing requested latitude")?;
            let longitude = place
                .requested_longitude
                .ok_or("missing requested longitude")?;
            if !(-90.0..=90.0).contains(&latitude) || !(-180.0..=180.0).contains(&longitude) {
                return Err("weather snapshot contains invalid coordinates".to_owned());
            }
            WatchedPlace::Coordinates {
                latitude,
                longitude,
            }
        }
        2 => WatchedPlace::Location {
            name: place.requested_name.ok_or("missing requested name")?,
        },
        kind => {
            return Err(format!(
                "weather snapshot contains unknown place kind {kind}"
            ));
        }
    };
    Ok(PlaceWeather {
        place: watched,
        coordinates: GeoCoordinates {
            latitude: place.latitude,
            longitude: place.longitude,
        },
        city: place.city.and_then(|s| optional_clean(s, CITY)),
        country_code: place.country_code.and_then(optional_country_code),
        utc_offset_seconds: place.utc_offset_sec,
        current: place.current.map(decode_current).transpose()?,
        hours: place
            .hours
            .into_iter()
            .take(HOURS)
            .map(decode_hour)
            .collect::<Result<_, _>>()?,
        days: place
            .days
            .into_iter()
            .take(DAYS)
            .map(decode_day)
            .collect::<Result<_, _>>()?,
        alerts: place
            .alerts
            .into_iter()
            .take(MOST_ALERTS)
            .map(decode_alert)
            .collect::<Result<_, _>>()?,
    })
}

fn encode_current(current: &CurrentWeather) -> CurrentWeatherWire {
    CurrentWeatherWire {
        observed_at_usec: current.observed_at.timestamp_micros(),
        condition: condition_code(current.condition),
        is_day: current.is_day,
        temperature: current.temperature,
        apparent_temperature: current.apparent_temperature,
        humidity: current.humidity,
        wind_speed: current.wind_speed,
        wind_direction: current.wind_direction,
        precipitation: current.precipitation,
    }
}

fn decode_current(current: CurrentWeatherWire) -> Result<CurrentWeather, String> {
    Ok(CurrentWeather {
        observed_at: epoch(current.observed_at_usec)?,
        condition: decode_condition(current.condition),
        is_day: current.is_day,
        temperature: current.temperature,
        apparent_temperature: current.apparent_temperature,
        humidity: current.humidity,
        wind_speed: current.wind_speed,
        wind_direction: current.wind_direction,
        precipitation: current.precipitation,
    })
}

fn encode_hour(hour: &HourForecast) -> HourForecastWire {
    HourForecastWire {
        time_usec: hour.time.timestamp_micros(),
        condition: condition_code(hour.condition),
        is_day: hour.is_day,
        temperature: hour.temperature,
    }
}

fn decode_hour(hour: HourForecastWire) -> Result<HourForecast, String> {
    Ok(HourForecast {
        time: epoch(hour.time_usec)?,
        condition: decode_condition(hour.condition),
        is_day: hour.is_day,
        temperature: hour.temperature,
    })
}

fn encode_day(day: &DayForecast) -> DayForecastWire {
    DayForecastWire {
        start_usec: day.start.timestamp_micros(),
        condition: condition_code(day.condition),
        low: day.low,
        high: day.high,
        precipitation_chance: day.precipitation_chance,
        sunrise_usec: day.sunrise.map(|time| time.timestamp_micros()),
        sunset_usec: day.sunset.map(|time| time.timestamp_micros()),
    }
}

fn decode_day(day: DayForecastWire) -> Result<DayForecast, String> {
    Ok(DayForecast {
        start: epoch(day.start_usec)?,
        condition: decode_condition(day.condition),
        low: day.low,
        high: day.high,
        precipitation_chance: day.precipitation_chance,
        sunrise: day.sunrise_usec.map(epoch).transpose()?,
        sunset: day.sunset_usec.map(epoch).transpose()?,
    })
}

fn encode_alert(alert: &WeatherAlert) -> WeatherAlertWire {
    WeatherAlertWire {
        severity: severity_code(alert.severity),
        headline: alert.headline.clone(),
        description: alert.description.clone(),
        source: alert.source.clone(),
        starts_at_usec: alert.starts_at.map(|time| time.timestamp_micros()),
        expires_at_usec: alert.expires_at.map(|time| time.timestamp_micros()),
    }
}

fn decode_alert(alert: WeatherAlertWire) -> Result<WeatherAlert, String> {
    Ok(WeatherAlert {
        severity: decode_severity(alert.severity),
        headline: clean(&alert.headline, HEADLINE),
        description: alert.description.map(|s| clean(&s, DESCRIPTION)),
        source: alert.source.map(|s| clean(&s, SOURCE)),
        starts_at: alert.starts_at_usec.map(epoch).transpose()?,
        expires_at: alert.expires_at_usec.map(epoch).transpose()?,
    })
}

fn place_wire(place: &WatchedPlace) -> Result<(u8, f64, f64, String), WeatherProviderError> {
    match place {
        WatchedPlace::Here => Ok((0, 0.0, 0.0, String::new())),
        WatchedPlace::Coordinates {
            latitude,
            longitude,
        } if (-90.0..=90.0).contains(latitude) && (-180.0..=180.0).contains(longitude) => {
            Ok((1, *latitude, *longitude, String::new()))
        }
        WatchedPlace::Coordinates { .. } => Err(WeatherProviderError::InvalidPlace(
            "those coordinates are not on Earth".to_owned(),
        )),
        WatchedPlace::Location { name } if !name.trim().is_empty() => {
            Ok((2, 0.0, 0.0, name.clone()))
        }
        WatchedPlace::Location { .. } => Err(WeatherProviderError::InvalidPlace(
            "location must not be empty".to_owned(),
        )),
    }
}

fn is_location(name: &str) -> bool {
    !name.trim().is_empty() && name.chars().count() <= CITY
}

fn place_kind(place: &WatchedPlace) -> &'static str {
    match place {
        WatchedPlace::Here => "here",
        WatchedPlace::Coordinates { .. } => "coordinates",
        WatchedPlace::Location { .. } => "location",
    }
}

fn optional_country_code(value: String) -> Option<String> {
    let value = clean(&value, COUNTRY_CODE);
    (value.len() == COUNTRY_CODE && value.bytes().all(|byte| byte.is_ascii_uppercase()))
        .then_some(value)
}

fn optional_epoch(value: i64) -> Result<Option<DateTime<Utc>>, String> {
    match value {
        0 => Ok(None),
        value => epoch(value).map(Some),
    }
}

fn unit_code(units: UnitSystem) -> u8 {
    match units {
        UnitSystem::Metric => 0,
        UnitSystem::Imperial => 1,
    }
}

fn decode_units(units: u8) -> Result<UnitSystem, String> {
    match units {
        0 => Ok(UnitSystem::Metric),
        1 => Ok(UnitSystem::Imperial),
        _ => Err(format!(
            "weather snapshot contains unknown unit system {units}"
        )),
    }
}

fn condition_code(condition: Condition) -> u8 {
    match condition {
        Condition::ClearSky => 0,
        Condition::MainlyClear => 1,
        Condition::PartlyCloudy => 2,
        Condition::Overcast => 3,
        Condition::Fog => 4,
        Condition::Drizzle => 5,
        Condition::FreezingDrizzle => 6,
        Condition::LightRain => 7,
        Condition::Rain => 8,
        Condition::HeavyRain => 9,
        Condition::FreezingRain => 10,
        Condition::LightSnow => 11,
        Condition::Snow => 12,
        Condition::HeavySnow => 13,
        Condition::SnowGrains => 14,
        Condition::Sleet => 15,
        Condition::RainShowers => 16,
        Condition::SnowShowers => 17,
        Condition::Thunderstorm => 18,
        Condition::ThunderstormWithHail => 19,
        Condition::Unknown => 255,
    }
}

fn decode_condition(condition: u8) -> Condition {
    match condition {
        0 => Condition::ClearSky,
        1 => Condition::MainlyClear,
        2 => Condition::PartlyCloudy,
        3 => Condition::Overcast,
        4 => Condition::Fog,
        5 => Condition::Drizzle,
        6 => Condition::FreezingDrizzle,
        7 => Condition::LightRain,
        8 => Condition::Rain,
        9 => Condition::HeavyRain,
        10 => Condition::FreezingRain,
        11 => Condition::LightSnow,
        12 => Condition::Snow,
        13 => Condition::HeavySnow,
        14 => Condition::SnowGrains,
        15 => Condition::Sleet,
        16 => Condition::RainShowers,
        17 => Condition::SnowShowers,
        18 => Condition::Thunderstorm,
        19 => Condition::ThunderstormWithHail,
        _ => Condition::Unknown,
    }
}

fn severity_code(severity: AlertSeverity) -> u8 {
    match severity {
        AlertSeverity::Minor => 0,
        AlertSeverity::Moderate => 1,
        AlertSeverity::Severe => 2,
        AlertSeverity::Extreme => 3,
        AlertSeverity::Unknown => 255,
    }
}

fn decode_severity(severity: u8) -> AlertSeverity {
    match severity {
        0 => AlertSeverity::Minor,
        1 => AlertSeverity::Moderate,
        2 => AlertSeverity::Severe,
        3 => AlertSeverity::Extreme,
        _ => AlertSeverity::Unknown,
    }
}

pub fn wording(condition: Condition) -> Option<String> {
    Some(match condition {
        Condition::ClearSky => gettext("Clear"),
        Condition::MainlyClear => gettext("Mainly clear"),
        Condition::PartlyCloudy => gettext("Partly cloudy"),
        Condition::Overcast => gettext("Overcast"),
        Condition::Fog => gettext("Fog"),
        Condition::Drizzle => gettext("Drizzle"),
        Condition::FreezingDrizzle => gettext("Freezing drizzle"),
        Condition::LightRain => gettext("Light rain"),
        Condition::Rain => gettext("Rain"),
        Condition::HeavyRain => gettext("Heavy rain"),
        Condition::FreezingRain => gettext("Freezing rain"),
        Condition::LightSnow => gettext("Light snow"),
        Condition::Snow => gettext("Snow"),
        Condition::HeavySnow => gettext("Heavy snow"),
        Condition::SnowGrains => gettext("Snow grains"),
        Condition::Sleet => gettext("Sleet"),
        Condition::RainShowers => gettext("Rain showers"),
        Condition::SnowShowers => gettext("Snow showers"),
        Condition::Thunderstorm => gettext("Thunderstorm"),
        Condition::ThunderstormWithHail => gettext("Thunderstorm with hail"),
        Condition::Unknown => return None,
    })
}

#[cfg(test)]
#[path = "../../tests/unit/clients/weather.rs"]
pub(crate) mod tests;
