use super::{Properties, required};
use serde::{Deserialize, Serialize};
use zbus::proxy::CacheProperties;

use super::follower::{Follow, PropertyProvider, Provider, ProviderError, ProviderHandle, call};

pub const GLIMPSE_NIGHT_LIGHT_BUS_NAME: &str = "me.aresa.Glimpse.NightLight";
pub const GLIMPSE_NIGHT_LIGHT_OBJECT_PATH: &str = "/me/aresa/Glimpse/NightLight";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NightLightSnapshot {
    /// `off`, `automatic` or `schedule`, spelled as `[night-light] schedule` spells it. This is
    /// the mode in force, which is the document's only while `overridden` is false.
    pub schedule: String,
    /// Whether `schedule` came from `SetSchedule` rather than from the document. An override lasts
    /// until `[night-light]` is edited or the process restarts; it is never written back.
    pub overridden: bool,
    /// The color temperature applied now, in kelvin. 6500 means nothing is applied.
    pub temperature: u32,
    /// The configured night temperature, in kelvin.
    pub target: u32,
    /// Whether `temperature` differs from neutral daylight.
    pub active: bool,
    /// Whether the provider is applying the schedule rather than reporting why it cannot.
    pub serving: bool,
    /// Why it is not serving, empty when it is.
    pub reason: String,
    pub configured: String,
    pub manual: bool,
    pub paused_until: i64,
    pub pausable: bool,
}

impl TryFrom<&Properties> for NightLightSnapshot {
    type Error = String;

    fn try_from(properties: &Properties) -> Result<Self, String> {
        Ok(Self {
            schedule: glimpse_utils::clean(required(properties, "Schedule")?, 32),
            overridden: required(properties, "Overridden")?,
            temperature: required(properties, "Temperature")?,
            target: required(properties, "Target")?,
            active: required(properties, "Active")?,
            serving: required(properties, "Serving")?,
            reason: glimpse_utils::clean(required(properties, "Reason")?, 240),
            configured: glimpse_utils::clean(required(properties, "Configured")?, 32),
            manual: required(properties, "Manual")?,
            paused_until: required(properties, "PausedUntilSec")?,
            pausable: required(properties, "Pausable")?,
        })
    }
}

#[zbus::proxy(
    interface = "me.aresa.Glimpse.NightLight1",
    default_service = "me.aresa.Glimpse.NightLight",
    default_path = "/me/aresa/Glimpse/NightLight"
)]
pub trait NightLight1 {
    /// `off`, `automatic` or `schedule`. Runtime only: the document is untouched, and the next
    /// edit to `[night-light]` takes the mode back.
    fn set_schedule(&self, schedule: &str) -> zbus::Result<()>;

    fn set_temperature(&self, kelvin: u32) -> zbus::Result<()>;

    fn clear_temperature_override(&self) -> zbus::Result<()>;

    fn pause(&self) -> zbus::Result<()>;

    fn resume(&self) -> zbus::Result<()>;
}

impl NightLight1Proxy<'_> {
    pub async fn snapshot(&self) -> zbus::Result<NightLightSnapshot> {
        NightLightSnapshot::try_from(&super::get_all(self.inner()).await?)
            .map_err(zbus::Error::Failure)
    }
}

pub type NightLightProvider = Provider<NightLightProviderState>;
pub type NightLightProviderHandle = ProviderHandle<NightLightProviderState>;

#[derive(Debug, Clone, PartialEq)]
pub struct NightLightProviderState {
    pub current: Option<NightLightSnapshot>,
    pub unavailable: Option<String>,
}

impl NightLightProviderState {
    fn decoded(snapshot: NightLightSnapshot) -> Self {
        Self {
            current: Some(snapshot),
            unavailable: None,
        }
    }

    fn unavailable(reason: impl Into<String>) -> Self {
        Self {
            current: None,
            unavailable: Some(reason.into()),
        }
    }
}

impl Follow for NightLightProviderState {
    type Proxy = NightLight1Proxy<'static>;
    type Error = NightLightProviderError;

    const NAME: &'static str = "night light";

    fn lost(reason: String, _: Option<&Self>) -> Self {
        Self::unavailable(reason)
    }

    fn reason(&self) -> Option<&str> {
        self.unavailable.as_deref()
    }
}

impl PropertyProvider for NightLightProviderState {
    const BUS_NAME: &'static str = GLIMPSE_NIGHT_LIGHT_BUS_NAME;

    async fn build(
        connection: &zbus::Connection,
        owner: zbus::names::OwnedUniqueName,
    ) -> zbus::Result<Self::Proxy> {
        NightLight1Proxy::builder(connection)
            .destination(owner)?
            .cache_properties(CacheProperties::No)
            .build()
            .await
    }

    fn decode(snapshot: Properties) -> Result<Self, String> {
        NightLightSnapshot::try_from(&snapshot).map(Self::decoded)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum NightLightProviderError {
    #[error("night light schedule is invalid: {0}")]
    InvalidSchedule(String),
    #[error("night light temperature is invalid: {0}")]
    InvalidTemperature(String),
    #[error("night light is not active: {0}")]
    NotActive(String),
    #[error("night light provider unavailable: {0}")]
    Unavailable(String),
    #[error("night light provider call timed out")]
    TimedOut,
    #[error("night light provider call failed: {0}")]
    Call(String),
}

impl ProviderError for NightLightProviderError {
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
            "me.aresa.Glimpse.NightLight1.Error.InvalidSchedule" => {
                Some(Self::InvalidSchedule(reason))
            }
            "me.aresa.Glimpse.NightLight1.Error.InvalidTemperature" => {
                Some(Self::InvalidTemperature(reason))
            }
            "me.aresa.Glimpse.NightLight1.Error.NotActive" => Some(Self::NotActive(reason)),
            "me.aresa.Glimpse.NightLight1.Error.Unavailable" => Some(Self::Unavailable(reason)),
            _ => None,
        }
    }
}

impl NightLightProviderHandle {
    pub async fn pause(&self) -> Result<(), NightLightProviderError> {
        call(self.proxy().await?.pause()).await
    }

    pub async fn resume(&self) -> Result<(), NightLightProviderError> {
        call(self.proxy().await?.resume()).await
    }

    pub async fn set_schedule(&self, schedule: &str) -> Result<(), NightLightProviderError> {
        call(self.proxy().await?.set_schedule(schedule)).await
    }

    pub async fn set_temperature(&self, kelvin: u32) -> Result<(), NightLightProviderError> {
        call(self.proxy().await?.set_temperature(kelvin)).await
    }
}

pub fn switch_on(schedule: &str) -> bool {
    schedule != "off"
}

pub fn night_mode<'a>(schedule: &'a str, configured: &'a str) -> &'a str {
    [schedule, configured]
        .into_iter()
        .find(|mode| switch_on(mode))
        .unwrap_or("automatic")
}

#[cfg(test)]
#[path = "../../tests/unit/clients/night_light.rs"]
pub(crate) mod tests;
